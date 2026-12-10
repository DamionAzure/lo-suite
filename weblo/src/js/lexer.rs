//! The JavaScript lexer (ECMAScript tokens, no AST).
//!
//! The one genuinely hard part of lexing JS is `/`: it is division in `a / b` and the start of a
//! regular expression in `x = /b/g`. The answer depends on what came *before*, so the lexer
//! remembers the previous token, whether a `)` closed an `if (...)`/`while (...)` head, and whether
//! a `}` closed a block or an object literal. That is the standard approach and is right for real code;
//! only pathological programs can fool it.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TemplatePart {
    /// `` `text` ``
    NoSubstitution,
    /// `` `text${ ``
    Head,
    /// `` }text${ ``
    Middle,
    /// `` }text` ``
    Tail,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    /// `foo`, `$x`, `_a`, `abc`; also contextual words like `let`, `async`, `of`, `get`.
    Identifier,
    /// Reserved words: `if`, `function`, `this`, `null`, `true`, ...
    Keyword,
    /// `#field`
    PrivateName,
    /// Operators and punctuation, including `{ } ( ) [ ]`.
    Punct(&'static str),
    Number,
    /// `123n`
    BigInt,
    /// `'...'` or `"..."`, quotes included in the span.
    String,
    Template(TemplatePart),
    /// `/pattern/flags`
    Regex,
    /// A character that starts no token (`@`, a lone `\`, ...). Also reported in `errors`.
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    /// Byte offsets into the source.
    pub start: usize,
    pub end: usize,
    /// 1-based.
    pub line: u32,
    /// 1-based, in characters.
    pub col: u32,
    /// A line break (or a multi-line comment) sits between the previous token and this one:
    /// what automatic semicolon insertion needs.
    pub newline_before: bool,
}

impl Token {
    pub fn text<'a>(&self, src: &'a str) -> &'a str {
        &src[self.start..self.end]
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LexError {
    pub pos: usize,
    pub message: &'static str,
}

#[derive(Clone, Debug)]
pub struct Lexed {
    pub tokens: Vec<Token>,
    pub errors: Vec<LexError>,
}

const KEYWORDS: &[&str] = &[
    "break", "case", "catch", "class", "const", "continue", "debugger", "default", "delete", "do", "else", "enum",
    "export", "extends", "false", "finally", "for", "function", "if", "import", "in", "instanceof", "new", "null",
    "return", "super", "switch", "this", "throw", "true", "try", "typeof", "var", "void", "while", "with",
];

/// Longest first, so `>>>=` is tried before `>>>`, `>>` and `>`.
const PUNCTS: &[&str] = &[
    ">>>=", "...", "===", "!==", "**=", "<<=", ">>=", ">>>", "&&=", "||=", "??=", "=>", "==", "!=", "<=", ">=", "&&",
    "||", "??", "?.", "++", "--", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<", ">>", "**", "{", "}", "(", ")",
    "[", "]", ";", ",", "<", ">", "+", "-", "*", "/", "%", "&", "|", "^", "!", "~", "?", ":", "=", ".", "@",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Brace {
    Block,
    Expr,
    Template,
}

fn is_line_term(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

fn is_space(c: char) -> bool {
    c == '\u{FEFF}' || (c.is_whitespace() && !is_line_term(c))
}

fn is_id_start(c: char) -> bool {
    c == '$' || c == '_' || c.is_alphabetic()
}

fn is_id_part(c: char) -> bool {
    is_id_start(c) || c.is_alphanumeric() || c == '\u{200C}' || c == '\u{200D}'
}

pub fn tokenize(src: &str) -> Lexed {
    let mut lx = Lexer {
        src,
        pos: 0,
        tokens: Vec::new(),
        errors: Vec::new(),
        parens: Vec::new(),
        braces: Vec::new(),
        close_paren_allows_regex: false,
        close_brace_allows_regex: true,
        line_starts: {
            let mut v = vec![0];
            let mut it = src.char_indices().peekable();
            while let Some((i, c)) = it.next() {
                if c == '\r' && it.peek().is_some_and(|&(_, n)| n == '\n') {
                    continue; // \r\n counts once, at the \n
                }
                if is_line_term(c) {
                    v.push(i + c.len_utf8());
                }
            }
            v
        },
    };
    lx.run();
    Lexed { tokens: lx.tokens, errors: lx.errors }
}

struct Lexer<'a> {
    src: &'a str,
    pos: usize,
    tokens: Vec<Token>,
    errors: Vec<LexError>,
    /// For each open `(`: did it follow `if`/`while`/`for`/`with`?
    parens: Vec<bool>,
    braces: Vec<Brace>,
    close_paren_allows_regex: bool,
    close_brace_allows_regex: bool,
    line_starts: Vec<usize>,
}

impl<'a> Lexer<'a> {
    fn peek(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn peek_at(&self, n: usize) -> Option<char> {
        self.src[self.pos..].chars().nth(n)
    }

    fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += c.len_utf8();
        Some(c)
    }

    fn err(&mut self, pos: usize, message: &'static str) {
        self.errors.push(LexError { pos, message });
    }

    fn run(&mut self) {
        if self.rest().starts_with("#!") {
            while self.peek().is_some_and(|c| !is_line_term(c)) {
                self.bump();
            }
        }
        loop {
            let newline = self.skip_trivia();
            let Some(c) = self.peek() else { return };
            let start = self.pos;
            let kind = self.token(c);
            let kind = match kind {
                Some(k) => k,
                None => continue,
            };
            let line_idx = self.line_starts.partition_point(|&s| s <= start) - 1;
            let col = self.src[self.line_starts[line_idx]..start].chars().count() as u32 + 1;
            self.tokens.push(Token { kind, start, end: self.pos, line: line_idx as u32 + 1, col, newline_before: newline });
        }
    }

    /// Skips whitespace and comments; returns whether a line break was crossed.
    fn skip_trivia(&mut self) -> bool {
        let mut newline = false;
        loop {
            match self.peek() {
                Some(c) if is_line_term(c) => {
                    newline = true;
                    self.bump();
                }
                Some(c) if is_space(c) => {
                    self.bump();
                }
                Some('/') if self.rest().starts_with("//") => {
                    while self.peek().is_some_and(|c| !is_line_term(c)) {
                        self.bump();
                    }
                }
                Some('/') if self.rest().starts_with("/*") => {
                    let start = self.pos;
                    self.pos += 2;
                    match self.rest().find("*/") {
                        Some(n) => {
                            newline |= self.rest()[..n].chars().any(is_line_term);
                            self.pos += n + 2;
                        }
                        None => {
                            self.err(start, "unterminated comment");
                            self.pos = self.src.len();
                        }
                    }
                }
                _ => return newline,
            }
        }
    }

    fn regex_allowed(&self) -> bool {
        let Some(prev) = self.tokens.last() else { return true };
        match prev.kind {
            TokenKind::Punct(p) => match p {
                ")" => self.close_paren_allows_regex,
                "]" | "++" | "--" => false,
                "}" => self.close_brace_allows_regex,
                _ => true,
            },
            TokenKind::Keyword => !matches!(prev.text(self.src), "this" | "super" | "null" | "true" | "false"),
            TokenKind::Template(TemplatePart::Head | TemplatePart::Middle) => true,
            _ => false,
        }
    }

    /// Lexes one token starting at `c` (`None` means "skipped something, look again").
    fn token(&mut self, c: char) -> Option<TokenKind> {
        let start = self.pos;
        Some(match c {
            '"' | '\'' => self.string(c),
            '`' => {
                self.pos += 1;
                self.template(true)
            }
            '0'..='9' => self.number(),
            '.' if self.peek_at(1).is_some_and(|d| d.is_ascii_digit()) => self.number(),
            '#' => {
                self.pos += 1;
                if self.peek().is_some_and(|c| is_id_start(c) || c == '\\') {
                    self.ident_tail();
                    TokenKind::PrivateName
                } else {
                    self.err(start, "unexpected `#`");
                    TokenKind::Unknown
                }
            }
            c if is_id_start(c) || c == '\\' => {
                if c == '\\' && !self.rest().starts_with("\\u") {
                    self.pos += 1;
                    self.err(start, "unexpected `\\`");
                    return Some(TokenKind::Unknown);
                }
                self.ident_tail();
                let text = &self.src[start..self.pos];
                if !text.contains('\\') && KEYWORDS.contains(&text) { TokenKind::Keyword } else { TokenKind::Identifier }
            }
            '/' if self.regex_allowed() => self.regex(),
            '}' if self.braces.last() == Some(&Brace::Template) => {
                self.braces.pop();
                self.pos += 1;
                self.template(false)
            }
            _ => return self.punct(),
        })
    }

    fn punct(&mut self) -> Option<TokenKind> {
        let rest = self.rest();
        let mut p = PUNCTS.iter().copied().find(|p| rest.starts_with(p));
        if p == Some("?.") && rest[2..].starts_with(|c: char| c.is_ascii_digit()) {
            p = Some("?"); // `a?.5:1` is a conditional, not optional chaining
        }
        let Some(p) = p else {
            let start = self.pos;
            self.bump();
            self.err(start, "unexpected character");
            return Some(TokenKind::Unknown);
        };
        self.pos += p.len();
        let prev_kw = self.tokens.last().filter(|t| t.kind == TokenKind::Keyword).map(|t| t.text(self.src));
        match p {
            "(" => self.parens.push(matches!(prev_kw, Some("if" | "while" | "for" | "with"))),
            ")" => self.close_paren_allows_regex = self.parens.pop().unwrap_or(false),
            "{" => {
                let expr = match self.tokens.last().map(|t| t.kind) {
                    Some(TokenKind::Punct(q)) => matches!(
                        q,
                        "(" | "," | "=" | ":" | "[" | "?" | "!" | "~" | "+" | "-" | "*" | "%" | "&" | "|" | "^" | "<" | ">"
                            | "&&" | "||" | "??" | "==" | "===" | "!=" | "!==" | "+=" | "-=" | "..." | "=>"
                    ) && q != "=>",
                    Some(TokenKind::Keyword) => matches!(prev_kw, Some("return" | "typeof" | "in" | "instanceof" | "new" | "delete" | "void" | "case")),
                    _ => false,
                };
                self.braces.push(if expr { Brace::Expr } else { Brace::Block });
            }
            "}" => self.close_brace_allows_regex = self.braces.pop().is_none_or(|b| b == Brace::Block),
            _ => {}
        }
        Some(TokenKind::Punct(p))
    }

    fn ident_tail(&mut self) {
        loop {
            match self.peek() {
                Some(c) if is_id_part(c) => {
                    self.bump();
                }
                Some('\\') if self.rest().starts_with("\\u") => {
                    self.pos += 2;
                    if self.peek() == Some('{') {
                        while self.peek().is_some_and(|c| c != '}') {
                            self.bump();
                        }
                        self.bump();
                    } else {
                        for _ in 0..4 {
                            if self.peek().is_some_and(|c| c.is_ascii_hexdigit()) {
                                self.bump();
                            }
                        }
                    }
                }
                _ => return,
            }
        }
    }

    fn string(&mut self, quote: char) -> TokenKind {
        let start = self.pos;
        self.pos += 1;
        loop {
            match self.peek() {
                None => {
                    self.err(start, "unterminated string");
                    break;
                }
                Some(c) if c == quote => {
                    self.pos += 1;
                    break;
                }
                Some('\n' | '\r') => {
                    self.err(start, "unterminated string");
                    break;
                }
                Some('\\') => {
                    self.pos += 1;
                    if self.peek() == Some('\r') && self.peek_at(1) == Some('\n') {
                        self.pos += 1;
                    }
                    self.bump();
                }
                Some(_) => {
                    self.bump();
                }
            }
        }
        TokenKind::String
    }

    /// Scans template text after `` ` `` (head) or `}` (continuation).
    fn template(&mut self, head: bool) -> TokenKind {
        let start = self.pos;
        loop {
            match self.peek() {
                None => {
                    self.err(start, "unterminated template literal");
                    return TokenKind::Template(if head { TemplatePart::NoSubstitution } else { TemplatePart::Tail });
                }
                Some('`') => {
                    self.pos += 1;
                    return TokenKind::Template(if head { TemplatePart::NoSubstitution } else { TemplatePart::Tail });
                }
                Some('$') if self.peek_at(1) == Some('{') => {
                    self.pos += 2;
                    self.braces.push(Brace::Template);
                    return TokenKind::Template(if head { TemplatePart::Head } else { TemplatePart::Middle });
                }
                Some('\\') => {
                    self.bump();
                    self.bump();
                }
                Some(_) => {
                    self.bump();
                }
            }
        }
    }

    fn number(&mut self) -> TokenKind {
        let start = self.pos;
        let digits = |lx: &mut Lexer, f: fn(char) -> bool| {
            while lx.peek().is_some_and(|c| f(c) || c == '_') {
                lx.bump();
            }
        };
        let mut big_ok = true;
        let r = self.rest();
        if r.len() > 1 && r.starts_with('0') && matches!(r.as_bytes()[1], b'x' | b'X' | b'o' | b'O' | b'b' | b'B') {
            self.pos += 2;
            digits(self, |c| c.is_ascii_hexdigit());
        } else {
            digits(self, |c| c.is_ascii_digit());
            if self.peek() == Some('.') {
                big_ok = false;
                self.bump();
                digits(self, |c| c.is_ascii_digit());
            }
            if matches!(self.peek(), Some('e' | 'E')) {
                let sign = matches!(self.peek_at(1), Some('+' | '-'));
                if self.peek_at(if sign { 2 } else { 1 }).is_some_and(|c| c.is_ascii_digit()) {
                    big_ok = false;
                    self.pos += if sign { 2 } else { 1 };
                    digits(self, |c| c.is_ascii_digit());
                }
            }
        }
        let mut kind = TokenKind::Number;
        if self.peek() == Some('n') && big_ok {
            self.bump();
            kind = TokenKind::BigInt;
        }
        if self.peek().is_some_and(|c| is_id_start(c) || c.is_ascii_digit()) {
            self.err(start, "an identifier or digit directly after a number");
        }
        kind
    }

    fn regex(&mut self) -> TokenKind {
        let start = self.pos;
        self.pos += 1;
        let mut in_class = false;
        loop {
            match self.peek() {
                None => {
                    self.err(start, "unterminated regular expression");
                    return TokenKind::Regex;
                }
                Some(c) if is_line_term(c) => {
                    self.err(start, "unterminated regular expression");
                    return TokenKind::Regex;
                }
                Some('\\') => {
                    self.bump();
                    if self.peek().is_some_and(|c| !is_line_term(c)) {
                        self.bump();
                    }
                }
                Some('[') => {
                    in_class = true;
                    self.bump();
                }
                Some(']') => {
                    in_class = false;
                    self.bump();
                }
                Some('/') if !in_class => {
                    self.bump();
                    break;
                }
                Some(_) => {
                    self.bump();
                }
            }
        }
        while self.peek().is_some_and(is_id_part) {
            self.bump();
        }
        TokenKind::Regex
    }
}

/// The value of a string literal's *contents* (pass the text between the quotes): resolves
/// `\n`, `\x41`, `A`, `\u{1F600}`, line continuations, and so on.
pub fn unescape_string(inner: &str) -> String {
    let mut out = String::with_capacity(inner.len());
    let mut it = inner.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let Some(e) = it.next() else { break };
        match e {
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            'b' => out.push('\u{8}'),
            'f' => out.push('\u{C}'),
            'v' => out.push('\u{B}'),
            '0' if !it.peek().is_some_and(char::is_ascii_digit) => out.push('\0'),
            '\r' => {
                if it.peek() == Some(&'\n') {
                    it.next();
                }
            }
            '\n' | '\u{2028}' | '\u{2029}' => {}
            'x' => {
                let h: String = (0..2).filter_map(|_| it.next_if(char::is_ascii_hexdigit)).collect();
                out.push(u32::from_str_radix(&h, 16).ok().and_then(char::from_u32).unwrap_or('\u{FFFD}'));
            }
            'u' => {
                let code = if it.peek() == Some(&'{') {
                    it.next();
                    let mut h = String::new();
                    while let Some(d) = it.next_if(|&d| d != '}') {
                        h.push(d);
                    }
                    it.next();
                    u32::from_str_radix(&h, 16).ok()
                } else {
                    let h: String = (0..4).filter_map(|_| it.next_if(char::is_ascii_hexdigit)).collect();
                    u32::from_str_radix(&h, 16).ok()
                };
                out.push(code.and_then(char::from_u32).unwrap_or('\u{FFFD}')); // lone surrogates cannot be a Rust char
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use TokenKind::*;

    fn kinds(src: &str) -> Vec<(TokenKind, &str)> {
        let l = tokenize(src);
        assert!(l.errors.is_empty(), "{:?}", l.errors);
        l.tokens.iter().map(|t| (t.kind, t.text(src))).collect()
    }

    #[test]
    fn basics() {
        assert_eq!(
            kinds("const x = a?.b ?? 0x1F_FFn + 1.5e-3;"),
            vec![
                (Keyword, "const"), (Identifier, "x"), (Punct("="), "="), (Identifier, "a"), (Punct("?."), "?."),
                (Identifier, "b"), (Punct("??"), "??"), (BigInt, "0x1F_FFn"), (Punct("+"), "+"), (Number, "1.5e-3"),
                (Punct(";"), ";"),
            ]
        );
        assert_eq!(kinds("a >>>= 1")[1].0, Punct(">>>="));
        assert_eq!(kinds("x ? .5 : 1")[2], (Number, ".5"));
        assert_eq!(kinds("a?.5:1")[1].0, Punct("?")); // not optional chaining
        assert_eq!(kinds("1..toString()")[0], (Number, "1."));
        assert_eq!(kinds("class A { #p = 1; get x() {} }")[3], (PrivateName, "#p"));
    }

    #[test]
    fn regex_vs_division() {
        let k = |s: &str| kinds(s).into_iter().map(|(k, _)| k).collect::<Vec<_>>();
        assert_eq!(k("a / b / c"), [Identifier, Punct("/"), Identifier, Punct("/"), Identifier]);
        assert_eq!(k("x = /ab+c/gi.test(s)")[2], Regex);
        assert_eq!(k("return /a/")[1], Regex);
        assert_eq!(k("(a) / 2 / 3")[3], Punct("/"));
        assert_eq!(k("if (a) /re/.test(b)")[4], Regex); // `)` ends an if-head: regex
        assert_eq!(k("f(a) / 2")[4], Punct("/")); // `)` ends a call: division
        assert_eq!(k("x = {} / 2")[4], Punct("/")); // `}` of an object literal: division
        assert_eq!(k("{ } /re/.exec(s)")[2], Regex); // `}` of a block: regex
        assert_eq!(k("a++ / 2")[2], Punct("/"));
        assert_eq!(kinds("x = /[/]\\//g")[2], (Regex, "/[/]\\//g")); // slash inside a class and an escaped one
        assert_eq!(k("this / 2")[1], Punct("/"));
    }

    #[test]
    fn templates() {
        let src = "`a${ b + `x${c}y` }c${ {d:1}.d }e`";
        let t = kinds(src);
        use TemplatePart::*;
        let parts: Vec<_> = t.iter().filter_map(|(k, s)| if let Template(p) = k { Some((*p, *s)) } else { None }).collect();
        assert_eq!(
            parts,
            vec![(Head, "`a${"), (Head, "`x${"), (Tail, "}y`"), (Middle, "}c${"), (Tail, "}e`")]
        );
        assert_eq!(kinds("`plain \\` text`"), vec![(Template(NoSubstitution), "`plain \\` text`")]);
    }

    #[test]
    fn strings_comments_newlines_positions() {
        let src = "// hi\nlet s = 'it\\'s'; /* a\nb */ x\n  y";
        let l = tokenize(src);
        assert!(l.errors.is_empty());
        let t: Vec<_> = l.tokens.iter().map(|t| (t.text(src), t.line, t.col, t.newline_before)).collect();
        assert_eq!(t[0], ("let", 2, 1, true));
        assert_eq!(t[3], ("'it\\'s'", 2, 9, false));
        assert_eq!(t[5], ("x", 3, 6, true)); // a multi-line comment counts as a line break
        assert_eq!(t[6], ("y", 4, 3, true));
        assert_eq!(unescape_string(r"a\n\x41B\u{1F600}\
c\q"), "a\nAB😀cq");
    }

    #[test]
    fn errors_do_not_stop_lexing() {
        let l = tokenize("let s = 'oops\nlet t = 3x; @ /* open");
        let msgs: Vec<_> = l.errors.iter().map(|e| e.message).collect();
        assert!(msgs.contains(&"unterminated string"));
        assert!(msgs.contains(&"an identifier or digit directly after a number"));
        assert!(msgs.contains(&"unterminated comment"));
        assert!(l.tokens.iter().any(|t| t.text("let s = 'oops\nlet t = 3x; @ /* open") == "t"));
    }

    #[test]
    fn hashbang_unicode_identifiers() {
        let src = "#!/usr/bin/env node\nconst ünï = \\u0061b;";
        let k = kinds(src);
        assert_eq!(k[1], (Identifier, "ünï"));
        assert_eq!(k[3], (Identifier, "\\u0061b"));
    }
}
