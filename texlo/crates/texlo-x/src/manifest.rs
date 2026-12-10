//! `plugin.toml` without a TOML library.
//!
//! A plugin manifest only ever uses a small corner of TOML, so this is a small purpose-built parser
//! instead of a general one (which would be about 10 extra crates in every build). It understands:
//! comments, `key = value` lines, basic `"..."` and literal `'...'` strings, decimal integers, `true`/`false`,
//! arrays of those (they may span lines and end with a comma), and the single `[env]` table. It handles
//! Windows line endings and a leading byte-order mark. Everything else (multi-line strings, floats, dates,
//! inline tables, dotted keys, other tables) is rejected with a line number and a clear message, never
//! guessed at. A test compares it with the real `toml` crate on thousands of generated manifests.
use crate::launcher::{PluginKind, RestartPolicy};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Str(String),
    Int(i64),
    Bool(bool),
    Array(Vec<Value>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Spanned {
    pub value: Value,
    pub line: usize,
}

#[derive(Debug, Default, PartialEq)]
pub struct Doc {
    pub root: BTreeMap<String, Spanned>,
    pub tables: BTreeMap<String, BTreeMap<String, Spanned>>,
}

/// The same data without line numbers (for comparisons).
pub type Plain = (BTreeMap<String, Value>, BTreeMap<String, BTreeMap<String, Value>>);

impl Doc {
    pub fn plain(&self) -> Plain {
        let strip = |m: &BTreeMap<String, Spanned>| m.iter().map(|(k, v)| (k.clone(), v.value.clone())).collect();
        (strip(&self.root), self.tables.iter().map(|(k, m)| (k.clone(), strip(m))).collect())
    }
}

struct P {
    s: Vec<char>,
    i: usize,
    line: usize,
}

type R<T> = Result<T, String>;

impl P {
    fn peek(&self) -> Option<char> {
        self.s.get(self.i).copied()
    }
    fn peek_at(&self, n: usize) -> Option<char> {
        self.s.get(self.i + n).copied()
    }
    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.i += 1;
        if c == '\n' {
            self.line += 1;
        }
        Some(c)
    }
    fn err<T>(&self, msg: impl Into<String>) -> R<T> {
        Err(format!("line {}: {}", self.line, msg.into()))
    }
    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t')) {
            self.i += 1;
        }
    }
    fn skip_comment(&mut self) -> R<()> {
        if self.peek() == Some('#') {
            while let Some(c) = self.peek() {
                if c == '\n' {
                    break;
                }
                if (c < ' ' && c != '\t') || c == '\u{7f}' {
                    return self.err("control character in a comment");
                }
                self.i += 1;
            }
        }
        Ok(())
    }
    /// Whitespace, comments and newlines: allowed between the items of an array.
    fn skip_blank(&mut self) -> R<()> {
        loop {
            match self.peek() {
                Some(' ' | '\t' | '\n') => {
                    self.bump();
                }
                Some('#') => self.skip_comment()?,
                _ => return Ok(()),
            }
        }
    }
    fn end_of_statement(&mut self) -> R<()> {
        self.skip_ws();
        self.skip_comment()?;
        match self.peek() {
            None => Ok(()),
            Some('\n') => {
                self.bump();
                Ok(())
            }
            Some(c) => self.err(format!("unexpected {c:?} after the value; one `key = value` per line")),
        }
    }

    fn key(&mut self) -> R<String> {
        match self.peek() {
            Some('"') => {
                self.bump();
                self.basic_string()
            }
            Some('\'') => {
                self.bump();
                self.literal_string()
            }
            _ => {
                let start = self.i;
                while matches!(self.peek(), Some(c) if c.is_ascii_alphanumeric() || c == '_' || c == '-') {
                    self.i += 1;
                }
                if self.i == start {
                    return match self.peek() {
                        Some(c) => self.err(format!("expected a key, found {c:?}")),
                        None => self.err("expected a key"),
                    };
                }
                Ok(self.s[start..self.i].iter().collect())
            }
        }
    }

    /// After the opening quote.
    fn basic_string(&mut self) -> R<String> {
        if self.peek() == Some('"') && self.peek_at(1) == Some('"') {
            return self.err("multi-line strings (\"\"\") are not supported; use one line");
        }
        let start = self.line;
        let mut out = String::new();
        loop {
            match self.bump() {
                None | Some('\n') => return Err(format!("line {start}: unterminated string (missing closing quote)")),
                Some('"') => return Ok(out),
                Some('\\') => {
                    let c = self.bump();
                    out.push(match c {
                        Some('b') => '\u{8}',
                        Some('t') => '\t',
                        Some('n') => '\n',
                        Some('f') => '\u{c}',
                        Some('r') => '\r',
                        Some('"') => '"',
                        Some('\\') => '\\',
                        Some('u') => self.unicode(4)?,
                        Some('U') => self.unicode(8)?,
                        Some(other) => return self.err(format!("unknown escape \\{other}")),
                        None => return Err(format!("line {start}: unterminated string (missing closing quote)")),
                    });
                }
                Some(c) if (c < ' ' && c != '\t') || c == '\u{7f}' => {
                    return self.err("control character in a string (write it as \\uXXXX)")
                }
                Some(c) => out.push(c),
            }
        }
    }

    fn unicode(&mut self, digits: usize) -> R<char> {
        let mut n: u32 = 0;
        for _ in 0..digits {
            match self.bump().and_then(|c| c.to_digit(16)) {
                Some(d) => n = n * 16 + d,
                None => return self.err("bad \\u escape (expected hexadecimal digits)"),
            }
        }
        match char::from_u32(n) {
            Some(c) => Ok(c),
            None => self.err("\\u escape is not a valid character"),
        }
    }

    /// After the opening quote.
    fn literal_string(&mut self) -> R<String> {
        if self.peek() == Some('\'') && self.peek_at(1) == Some('\'') {
            return self.err("multi-line strings (''') are not supported; use one line");
        }
        let start = self.line;
        let mut out = String::new();
        loop {
            match self.bump() {
                None | Some('\n') => return Err(format!("line {start}: unterminated string (missing closing quote)")),
                Some('\'') => return Ok(out),
                Some(c) if (c < ' ' && c != '\t') || c == '\u{7f}' => {
                    return self.err("control character in a string")
                }
                Some(c) => out.push(c),
            }
        }
    }

    fn value(&mut self) -> R<Value> {
        match self.peek() {
            Some('"') => {
                self.bump();
                Ok(Value::Str(self.basic_string()?))
            }
            Some('\'') => {
                self.bump();
                Ok(Value::Str(self.literal_string()?))
            }
            Some('[') => {
                self.bump();
                let mut items = Vec::new();
                loop {
                    self.skip_blank()?;
                    if self.peek() == Some(']') {
                        self.bump();
                        return Ok(Value::Array(items));
                    }
                    items.push(self.value()?);
                    self.skip_blank()?;
                    match self.peek() {
                        Some(',') => {
                            self.bump();
                        }
                        Some(']') => {}
                        Some(c) => return self.err(format!("expected `,` or `]` in the array, found {c:?}")),
                        None => return self.err("unterminated array (missing `]`)"),
                    }
                }
            }
            Some('{') => self.err("inline tables are not supported; use a `[env]` section or separate keys"),
            Some(c) if c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.' => {
                let start = self.i;
                while matches!(self.peek(), Some(c) if c.is_ascii_alphanumeric() || "_+-.:".contains(c)) {
                    self.i += 1;
                }
                let tok: String = self.s[start..self.i].iter().collect();
                match tok.as_str() {
                    "true" => Ok(Value::Bool(true)),
                    "false" => Ok(Value::Bool(false)),
                    _ => self.integer(&tok),
                }
            }
            Some(c) => self.err(format!("expected a value, found {c:?}")),
            None => self.err("expected a value after `=`"),
        }
    }

    fn integer(&self, tok: &str) -> R<Value> {
        let (neg, digits) = match tok.strip_prefix('-') {
            Some(r) => (true, r),
            None => (false, tok.strip_prefix('+').unwrap_or(tok)),
        };
        let valid = !digits.is_empty()
            && digits.chars().all(|c| c.is_ascii_digit() || c == '_')
            && !digits.starts_with('_')
            && !digits.ends_with('_')
            && !digits.contains("__")
            && (digits == "0" || !digits.starts_with('0'));
        if !valid {
            let looks_numeric = tok.chars().next().is_some_and(|c| c.is_ascii_digit() || "+-.".contains(c));
            return if looks_numeric {
                self.err(format!("{tok:?} is not a supported value (only plain decimal integers; no floats, dates or hex)"))
            } else {
                self.err(format!("{tok:?} is not a value: put text in quotes"))
            };
        }
        let clean: String = digits.chars().filter(|c| *c != '_').collect();
        match clean.parse::<i64>() {
            Ok(n) => Ok(Value::Int(if neg { -n } else { n })),
            Err(_) => self.err(format!("{tok} is out of range")),
        }
    }
}

/// Parse `text`. Only the tables named in `allowed_tables` are accepted (everything else is an error).
pub fn parse_doc(text: &str, allowed_tables: &[&str]) -> Result<Doc, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text).replace("\r\n", "\n");
    if let Some(pos) = text.find('\r') {
        let line = text[..pos].matches('\n').count() + 1;
        return Err(format!("line {line}: stray carriage return (line endings must be \\n or \\r\\n)"));
    }
    let mut p = P { s: text.chars().collect(), i: 0, line: 1 };
    let mut doc = Doc::default();
    let mut current: Option<String> = None;
    loop {
        p.skip_ws();
        match p.peek() {
            None => break,
            Some('\n') => {
                p.bump();
            }
            Some('#') => p.skip_comment()?,
            Some('[') => {
                p.bump();
                if p.peek() == Some('[') {
                    return p.err("arrays of tables ([[...]]) are not supported");
                }
                p.skip_ws();
                let name = p.key()?;
                p.skip_ws();
                if p.peek() == Some('.') {
                    return p.err("dotted table names are not supported");
                }
                if p.peek() != Some(']') {
                    return p.err("expected `]` to close the table name");
                }
                p.bump();
                if !allowed_tables.contains(&name.as_str()) {
                    let allowed = allowed_tables.iter().map(|t| format!("[{t}]")).collect::<Vec<_>>().join(", ");
                    return p.err(format!("unsupported table [{name}] (this file may only have: {allowed})"));
                }
                if doc.tables.contains_key(&name) {
                    return p.err(format!("table [{name}] appears twice"));
                }
                doc.tables.insert(name.clone(), BTreeMap::new());
                current = Some(name);
                p.end_of_statement()?;
            }
            Some(_) => {
                let line = p.line;
                let key = p.key()?;
                p.skip_ws();
                if p.peek() == Some('.') {
                    return p.err(format!("dotted keys ({key}.…) are not supported"));
                }
                if p.peek() != Some('=') {
                    return p.err(format!("expected `=` after the key {key:?}"));
                }
                p.bump();
                p.skip_ws();
                let value = p.value()?;
                let map = match &current {
                    Some(t) => doc.tables.get_mut(t).unwrap(),
                    None => &mut doc.root,
                };
                if map.insert(key.clone(), Spanned { value, line }).is_some() {
                    return Err(format!("line {line}: duplicate key {key:?}"));
                }
                p.end_of_statement()?;
            }
        }
    }
    Ok(doc)
}

/// A parsed, type-checked `plugin.toml` (nothing about the file system is checked here).
#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    pub name: String,
    pub version: Option<String>,
    pub protocol: u8,
    pub exec: String,
    pub kind: PluginKind,
    /// Cargo package to build (used by `cargo xtask install-plugins`).
    pub package: Option<String>,
    /// One line shown by the `plugins` command.
    pub description: Option<String>,
    pub args: Vec<String>,
    pub restart: RestartPolicy,
    pub autostart: bool,
    pub env: BTreeMap<String, String>,
}

const KNOWN: [&str; 10] =
    ["name", "version", "protocol", "exec", "kind", "package", "description", "args", "restart", "autostart"];

impl Manifest {
    pub fn parse(text: &str) -> Result<Manifest, String> {
        let doc = parse_doc(text, &["env"])?;
        let root = &doc.root;
        for (k, v) in root {
            if !KNOWN.contains(&k.as_str()) {
                return Err(format!("line {}: unknown key {k:?} (known keys: {})", v.line, KNOWN.join(", ")));
            }
        }
        let string = |key: &str| -> Result<Option<String>, String> {
            match root.get(key) {
                None => Ok(None),
                Some(Spanned { value: Value::Str(s), .. }) => Ok(Some(s.clone())),
                Some(s) => Err(format!("line {}: `{key}` must be a string, like {key} = \"...\"", s.line)),
            }
        };
        let required = |key: &str| string(key)?.ok_or_else(|| format!("missing required key `{key}`"));

        let protocol = match root.get("protocol") {
            None => return Err("missing required key `protocol`".into()),
            Some(Spanned { value: Value::Int(n), line }) => {
                u8::try_from(*n).map_err(|_| format!("line {line}: `protocol` must be a small whole number (got {n})"))?
            }
            Some(s) => return Err(format!("line {}: `protocol` must be a whole number, like protocol = 1", s.line)),
        };
        let kind = match string("kind")?.as_deref() {
            None | Some("service") => PluginKind::Service,
            Some("screen") => PluginKind::Screen,
            Some(other) => {
                return Err(format!("line {}: `kind` must be \"service\" or \"screen\" (got {other:?})", root["kind"].line))
            }
        };
        let restart = match string("restart")?.as_deref() {
            None | Some("on-failure") => RestartPolicy::OnFailure,
            Some("never") => RestartPolicy::Never,
            Some("always") => RestartPolicy::Always,
            Some(other) => {
                return Err(format!(
                    "line {}: `restart` must be \"never\", \"on-failure\" or \"always\" (got {other:?})",
                    root["restart"].line
                ))
            }
        };
        let autostart = match root.get("autostart") {
            None => true,
            Some(Spanned { value: Value::Bool(b), .. }) => *b,
            Some(s) => return Err(format!("line {}: `autostart` must be true or false", s.line)),
        };
        let args = match root.get("args") {
            None => vec![],
            Some(Spanned { value: Value::Array(items), line }) => items
                .iter()
                .map(|v| match v {
                    Value::Str(s) => Ok(s.clone()),
                    _ => Err(format!("line {line}: `args` must be a list of strings, like args = [\"--flag\"]")),
                })
                .collect::<Result<Vec<_>, _>>()?,
            Some(s) => return Err(format!("line {}: `args` must be a list of strings, like args = [\"--flag\"]", s.line)),
        };
        let mut env = BTreeMap::new();
        for (k, v) in doc.tables.get("env").into_iter().flatten() {
            match &v.value {
                Value::Str(s) => {
                    env.insert(k.clone(), s.clone());
                }
                _ => return Err(format!("line {}: [env] values must be strings, like {k} = \"...\"", v.line)),
            }
        }
        Ok(Manifest {
            name: required("name")?,
            version: string("version")?,
            protocol,
            exec: required("exec")?,
            kind,
            package: string("package")?,
            description: string("description")?,
            args,
            restart,
            autostart,
            env,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(text: &str) -> Manifest {
        Manifest::parse(text).unwrap_or_else(|e| panic!("{e}\n---\n{text}"))
    }
    fn err(text: &str) -> String {
        Manifest::parse(text).expect_err(text)
    }
    const MIN: &str = "name = \"p\"\nprotocol = 1\nexec = \"p\"\n";

    #[test]
    fn a_full_manifest_with_comments_and_every_field() {
        let m = ok(r#"
# the networkspace plugin
name        = "networkspace"   # trailing comment
version     = '0.1.0'
protocol    = 1
kind        = "screen"
exec        = "networkspace"
package     = "texlo-networkspace"
description = "ping # not a comment"
args        = [
    "--sync=texlo",   # comment inside the array
    "b",
]
restart     = "never"
autostart   = false

[env]
SOME_VAR = "value"
"quoted key" = 'lit'   # comment
"#);
        assert_eq!((m.name.as_str(), m.version.as_deref(), m.protocol), ("networkspace", Some("0.1.0"), 1));
        assert_eq!((m.kind, m.restart, m.autostart), (PluginKind::Screen, RestartPolicy::Never, false));
        assert_eq!(m.description.as_deref(), Some("ping # not a comment"));
        assert_eq!(m.args, vec!["--sync=texlo", "b"]);
        assert_eq!(m.env["SOME_VAR"], "value");
        assert_eq!(m.env["quoted key"], "lit");
    }

    #[test]
    fn defaults_when_optional_keys_are_missing() {
        let m = ok(MIN);
        assert_eq!((m.kind, m.restart, m.autostart), (PluginKind::Service, RestartPolicy::OnFailure, true));
        assert!(m.args.is_empty() && m.env.is_empty() && m.version.is_none() && m.package.is_none());
    }

    #[test]
    fn windows_files_parse_crlf_and_a_byte_order_mark() {
        let m = ok(&format!("\u{feff}{}", MIN.replace('\n', "\r\n")));
        assert_eq!(m.name, "p");
        let multi = "name = \"p\"\r\nprotocol = 1\r\nexec = \"p\"\r\nargs = [\r\n  \"a\",\r\n  \"b\"\r\n]\r\n";
        assert_eq!(ok(multi).args, vec!["a", "b"]);
        assert!(err("name = \"p\"\rprotocol = 1\n").contains("stray carriage return"));
    }

    #[test]
    fn string_escapes_and_unicode() {
        let m = ok(&format!("{MIN}description = \"tab\\there \\\"q\\\" \\\\ \\u00e9 \\U0001F600 é 😀\"\n"));
        assert_eq!(m.description.unwrap(), "tab\there \"q\" \\ é 😀 é 😀");
        let m = ok(&format!("{MIN}description = 'C:\\path\\no escapes'\n"));
        assert_eq!(m.description.unwrap(), "C:\\path\\no escapes");
    }

    #[test]
    fn errors_name_the_line_and_say_what_is_wrong() {
        let cases: &[(&str, &str)] = &[
            ("name = \"p\"\nprotocol = 1\nexec\n", "line 3: expected `=`"),
            ("name = \"unterminated\nprotocol = 1\nexec = \"p\"\n", "line 1: unterminated string"),
            ("name = \"p\"\nprotocol = 1\nexec = \"p\"\nautostrat = false\n", "line 4: unknown key \"autostrat\""),
            ("name = \"p\"\nname = \"q\"\nprotocol = 1\nexec = \"p\"\n", "line 2: duplicate key \"name\""),
            ("name = \"p\"\nprotocol = \"1\"\nexec = \"p\"\n", "line 2: `protocol` must be a whole number"),
            ("name = \"p\"\nprotocol = 300\nexec = \"p\"\n", "line 2: `protocol` must be a small whole number"),
            ("name = \"p\"\nexec = \"p\"\n", "missing required key `protocol`"),
            ("protocol = 1\nexec = \"p\"\n", "missing required key `name`"),
            ("name = 5\nprotocol = 1\nexec = \"p\"\n", "line 1: `name` must be a string"),
            ("name = \"p\"\nprotocol = 1\nexec = \"p\"\nkind = \"daemon\"\n", "`kind` must be \"service\" or \"screen\""),
            ("name = \"p\"\nprotocol = 1\nexec = \"p\"\nrestart = \"sometimes\"\n", "`restart` must be"),
            ("name = \"p\"\nprotocol = 1\nexec = \"p\"\nautostart = \"yes\"\n", "line 4: `autostart` must be true or false"),
            ("name = \"p\"\nprotocol = 1\nexec = \"p\"\nargs = [1, 2]\n", "`args` must be a list of strings"),
            ("name = \"p\"\nprotocol = 1\nexec = \"p\"\nargs = \"x\"\n", "`args` must be a list of strings"),
            ("name = \"p\" protocol = 1\n", "line 1: unexpected 'p' after the value"),
            ("name = \"p\"\nprotocol = 1\nexec = \"p\"\n[env]\nA = 1\n", "line 5: [env] values must be strings"),
            ("name = \"p\"\nprotocol = 1\nexec = \"p\"\n[other]\n", "unsupported table [other]"),
            ("name = \"p\"\nprotocol = 1\nexec = \"p\"\n[[env]]\n", "arrays of tables"),
            ("name = \"p\"\nprotocol = 1\nexec = \"p\"\n[env]\n[env]\n", "table [env] appears twice"),
            ("name = \"p\"\nprotocol = 1\nexec = \"p\"\nargs = [\"a\"\n", "unterminated array"),
            ("name = \"\"\"multi\nline\"\"\"\nprotocol = 1\n", "multi-line strings"),
            ("name = \"p\"\nprotocol = 1.5\nexec = \"p\"\n", "not a supported value"),
            ("name = \"p\"\nprotocol = 0x1\nexec = \"p\"\n", "not a supported value"),
            ("name = \"p\"\nprotocol = 1\nexec = p\n", "put text in quotes"),
            ("name = \"p\"\nprotocol = 1\nexec = {a = 1}\n", "inline tables are not supported"),
            ("name.first = \"p\"\n", "dotted keys"),
            ("name = \"\\q\"\n", "unknown escape"),
            ("name = \"\\ud800\"\n", "not a valid character"),
            ("name = \"a\u{1}b\"\n", "control character"),
            ("name = \"p\" # bad\u{1}comment\nprotocol = 1\nexec = \"p\"\n", "control character in a comment"),
            ("name = \"p\"\nprotocol = 1\nexec = \"p\"\nargs = [\"a\", # x\u{7f}\n]\n", "control character in a comment"),
        ];
        for (text, want) in cases {
            let e = err(text);
            assert!(e.contains(want), "for {text:?}\n  wanted: {want}\n  got:    {e}");
        }
    }

    #[test]
    fn integers_follow_toml_rules() {
        let m = |s: &str| Manifest::parse(&format!("name=\"p\"\nexec=\"p\"\nprotocol = {s}\n"));
        assert_eq!(m("1").unwrap().protocol, 1);
        assert_eq!(m("+7").unwrap().protocol, 7);
        assert_eq!(m("1_0").unwrap().protocol, 10);
        for bad in ["01", "1__0", "_1", "1_", "-1", "256", "1e3", "0b1", "nan", "inf"] {
            assert!(m(bad).is_err(), "{bad} must be rejected");
        }
    }
}
