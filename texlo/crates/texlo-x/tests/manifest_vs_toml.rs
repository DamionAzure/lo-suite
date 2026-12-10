//! The hand-written manifest parser against the real `toml` crate.
//! 1. Thousands of generated, valid manifests: both must read them identically.
//! 2. The same documents mutated at random: whenever OUR parser accepts, the real one must accept too and
//!    read the same data (rejecting more than TOML does is fine; reading something differently is not).
use std::collections::BTreeMap;
use texlo_x::manifest::{parse_doc, Plain, Value};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn chance(&mut self, pct: u64) -> bool {
        self.next() % 100 < pct
    }
    fn pick<'a, T>(&mut self, xs: &'a [T]) -> &'a T {
        &xs[self.below(xs.len())]
    }
}

const TABLES: [&str; 3] = ["env", "t1", "t2"];
const PLAIN_CHARS: [char; 24] = ['a', 'Z', '7', ' ', '#', '=', '[', ']', ',', '.', '-', '_', '/', ':', '\t', '{', '}', 'é', '中', '😀', '\'', '<', '~', '$'];

fn ws(r: &mut Rng) -> &'static str {
    *r.pick(&["", " ", "  ", "\t", " \t "])
}

fn string_lit(r: &mut Rng) -> String {
    if r.chance(35) {
        // literal string: no quote, no escapes
        let n = r.below(8);
        let body: String = (0..n).map(|_| *r.pick(&PLAIN_CHARS)).filter(|c| *c != '\'').collect();
        format!("'{body}'")
    } else {
        let n = r.below(8);
        let mut body = String::new();
        for _ in 0..n {
            match r.below(12) {
                0 => body.push_str("\\\""),
                1 => body.push_str("\\\\"),
                2 => body.push_str("\\t"),
                3 => body.push_str("\\n"),
                4 => body.push_str("\\u00e9"),
                5 => body.push_str("\\U0001F600"),
                6 => body.push_str("\\r"),
                _ => {
                    let c = *r.pick(&PLAIN_CHARS);
                    if c == '\'' || c != '"' {
                        body.push(c);
                    }
                }
            }
        }
        format!("\"{body}\"")
    }
}

fn int_lit(r: &mut Rng) -> String {
    let n = (r.next() % 1_000_000) as i64;
    let sign = *r.pick(&["", "", "+", "-"]);
    let digits = if r.chance(25) && n >= 1000 {
        // underscore grouping: 1_234
        let s = n.to_string();
        let (a, b) = s.split_at(s.len() - 3);
        format!("{a}_{b}")
    } else {
        n.to_string()
    };
    format!("{sign}{digits}")
}

fn scalar(r: &mut Rng) -> String {
    match r.below(3) {
        0 => string_lit(r),
        1 => int_lit(r),
        _ => (if r.chance(50) { "true" } else { "false" }).to_string(),
    }
}

fn value(r: &mut Rng) -> String {
    if r.chance(30) {
        let n = r.below(4);
        let mut out = String::from("[");
        for i in 0..n {
            if r.chance(40) {
                out.push_str("\n  ");
            }
            out.push_str(&scalar(r));
            if r.chance(25) {
                out.push_str(" # a comment, with ] and \"quotes\"");
                out.push('\n');
            }
            if i + 1 < n || r.chance(40) {
                out.push(',');
            }
            out.push_str(ws(r));
        }
        if r.chance(40) {
            out.push('\n');
        }
        out.push(']');
        out
    } else {
        scalar(r)
    }
}

fn key(r: &mut Rng, used: &mut Vec<String>) -> Option<String> {
    let (text, decoded) = *r.pick(&[
        ("a", "a"), ("b", "b"), ("name", "name"), ("x-y", "x-y"), ("z_1", "z_1"), ("K1", "K1"), ("kind", "kind"),
        ("\"has space\"", "has space"), ("'lit key'", "lit key"), ("\"q\\\"t\"", "q\"t"), ("\"\"", ""), ("123", "123"),
    ]);
    if used.iter().any(|u| u == decoded) {
        return None;
    }
    used.push(decoded.to_string());
    Some(text.to_string())
}

fn gen_doc(r: &mut Rng) -> String {
    let mut out = String::new();
    let mut scopes: Vec<Option<&str>> = vec![None];
    for t in TABLES {
        if r.chance(45) {
            scopes.push(Some(t));
        }
    }
    for scope in scopes {
        if let Some(t) = scope {
            out.push_str(&format!("{}[{}{}{}]{}\n", ws(r), ws(r), t, ws(r), if r.chance(30) { " # table comment" } else { "" }));
        }
        let mut used = vec![];
        for _ in 0..r.below(6) {
            if r.chance(20) {
                out.push_str(*r.pick(&["\n", "# full line comment\n", "   # indented comment\n", "\t\n"]));
            }
            let Some(k) = key(r, &mut used) else { continue };
            out.push_str(&format!("{}{}{}={}{}", ws(r), k, ws(r), ws(r), value(r)));
            if r.chance(30) {
                out.push_str(&format!("{}# trailing", ws(r)));
            }
            out.push('\n');
        }
    }
    if r.chance(50) {
        out = out.replace('\n', "\r\n"); // Windows line endings, for the whole file
    }
    out
}

fn conv(v: &toml::Value) -> Option<Value> {
    Some(match v {
        toml::Value::String(s) => Value::Str(s.clone()),
        toml::Value::Integer(i) => Value::Int(*i),
        toml::Value::Boolean(b) => Value::Bool(*b),
        toml::Value::Array(a) => Value::Array(a.iter().map(conv).collect::<Option<_>>()?),
        _ => return None,
    })
}

fn theirs(text: &str) -> Result<Plain, String> {
    let table: toml::Table = text.parse().map_err(|e: toml::de::Error| e.to_string())?;
    let (mut root, mut tables) = (BTreeMap::new(), BTreeMap::new());
    for (k, v) in &table {
        match v {
            toml::Value::Table(t) => {
                let m: Option<BTreeMap<_, _>> = t.iter().map(|(k, v)| conv(v).map(|v| (k.clone(), v))).collect();
                tables.insert(k.clone(), m.ok_or("unsupported value in table")?);
            }
            other => {
                root.insert(k.clone(), conv(other).ok_or("unsupported value")?);
            }
        }
    }
    Ok((root, tables))
}

#[test]
fn generated_manifests_read_identically_to_the_real_toml_parser() {
    let seed = std::env::var("FUZZ_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(0x9E37_79B9_7F4A_7C15u64);
    let mut r = Rng(seed | 1);
    let mut checked = 0;
    for i in 0..4000 {
        let text = gen_doc(&mut r);
        let mine = parse_doc(&text, &TABLES).unwrap_or_else(|e| panic!("doc {i} rejected: {e}\n{text:?}"));
        let real = theirs(&text).unwrap_or_else(|e| panic!("generator produced invalid TOML (doc {i}): {e}\n{text:?}"));
        assert_eq!(mine.plain(), real, "doc {i} differs\n{text:?}");
        checked += 1;
    }
    assert_eq!(checked, 4000);
}

#[test]
fn whenever_we_accept_a_mutated_document_the_real_parser_agrees() {
    let seed = std::env::var("FUZZ_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(0xD1B5_4A32_D192_ED03u64);
    let mut r = Rng(seed | 1);
    const NOISE: [char; 22] = ['"', '\'', '[', ']', '{', '}', '=', ',', '#', '\\', '.', '\n', '\r', ' ', '\t', 'a', '0', '-', '+', '_', '\u{1}', '\u{7f}'];
    let (mut accepted, mut rejected_by_both, mut we_reject_valid) = (0, 0, 0);
    for i in 0..12000 {
        let base = gen_doc(&mut r);
        let mut chars: Vec<char> = base.chars().collect();
        for _ in 0..1 + r.below(3) {
            if chars.is_empty() {
                break;
            }
            let at = r.below(chars.len());
            match r.below(3) {
                0 => {
                    chars.remove(at);
                }
                1 => chars.insert(at, *r.pick(&NOISE)),
                _ => chars[at] = *r.pick(&NOISE),
            }
        }
        let text: String = chars.into_iter().collect();
        match (parse_doc(&text, &TABLES), theirs(&text)) {
            (Ok(mine), Ok(real)) => {
                assert_eq!(mine.plain(), real, "mutation {i} read differently\n{text:?}");
                accepted += 1;
            }
            (Ok(_), Err(why)) => panic!("mutation {i}: we accepted what TOML rejects ({why})\n{text:?}"),
            (Err(_), Err(_)) => rejected_by_both += 1,
            (Err(_), Ok(_)) => we_reject_valid += 1, // stricter than TOML: allowed
        }
    }
    println!("accepted by both: {accepted}, rejected by both: {rejected_by_both}, stricter than TOML: {we_reject_valid}");
    assert!(accepted > 1000 && rejected_by_both > 1000, "the fuzzer should exercise both outcomes");
}

#[test]
fn every_manifest_in_this_repo_reads_the_same_as_with_the_real_parser() {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            if p.is_dir() && name != "target" && name != ".git" {
                walk(&p, out);
            } else if name == "plugin.toml" || name == "plugin.toml.tpl" {
                out.push(p);
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = vec![];
    walk(&root, &mut files);
    assert!(files.len() >= 3, "expected the networkspace and the two template manifests, found {files:?}");
    for f in files {
        let text = std::fs::read_to_string(&f)
            .unwrap()
            .replace("@@NAME@@", "demo")
            .replace("@@PROTOCOL@@", "1")
            .replace("@@IDENT@@", "demo");
        let mine = parse_doc(&text, &["env"]).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        assert_eq!(mine.plain(), theirs(&text).unwrap(), "{}", f.display());
        // and it is a complete, valid manifest
        texlo_x::Manifest::parse(&text).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
    }
}
