//! CSS tokenizer, following CSS Syntax Module Level 3 ("§4 Tokenization").
//!
//! Comments are dropped here. Everything else, including whitespace, becomes a `Token`;
//! the parser decides where whitespace matters (selectors) and where it doesn't (values).

use std::fmt::Write;

#[derive(Clone, Debug, PartialEq)]
pub struct Num {
    pub value: f64,
    /// Written without `.` or exponent (`12`, not `1.5` or `1e3`).
    pub is_integer: bool,
    /// Written with an explicit `+` or `-` (`+3`, `-3`). Needed to re-read `2n+1` correctly.
    pub has_sign: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Token {
    Ident(String),
    /// `name(`, the open paren is part of the token.
    Function(String),
    /// `@media` -> `AtKeyword("media")`
    AtKeyword(String),
    /// `#fff` / `#main`. `is_id` is true if the name is a valid identifier (so `#123` is not an id).
    Hash { value: String, is_id: bool },
    String(String),
    BadString,
    /// `url(foo.png)` without quotes. (`url("foo.png")` is a `Function` token plus a `String`.)
    Url(String),
    BadUrl,
    Delim(char),
    Number(Num),
    Percentage(Num),
    Dimension(Num, String),
    Whitespace,
    /// `<!--` and `-->`: legacy tokens that are ignored at the top level of a stylesheet.
    Cdo,
    Cdc,
    Colon,
    Semicolon,
    Comma,
    LBracket,
    RBracket,
    LParen,
    RParen,
    LBrace,
    RBrace,
}

pub fn tokenize(input: &str) -> Vec<Token> {
    // Spec preprocessing.
    let chars: Vec<char> = input
        .replace("\r\n", "\n")
        .chars()
        .map(|c| match c {
            '\r' | '\x0C' => '\n',
            '\0' => '\u{FFFD}',
            c => c,
        })
        .collect();
    let mut lx = Lexer { c: chars, pos: 0 };
    let mut out = Vec::new();
    while let Some(t) = lx.next_token() {
        out.push(t);
    }
    out
}

fn is_name_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || !c.is_ascii()
}

fn is_name(c: char) -> bool {
    is_name_start(c) || c.is_ascii_digit() || c == '-'
}

fn is_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n')
}

fn is_non_printable(c: char) -> bool {
    matches!(c, '\0'..='\u{8}' | '\u{B}' | '\u{E}'..='\u{1F}' | '\u{7F}')
}

fn valid_escape(a: Option<char>, b: Option<char>) -> bool {
    a == Some('\\') && b != Some('\n')
}

fn would_start_ident(a: Option<char>, b: Option<char>, c: Option<char>) -> bool {
    match a {
        Some('-') => b.is_some_and(|b| is_name_start(b) || b == '-') || valid_escape(b, c),
        Some(a) if is_name_start(a) => true,
        Some('\\') => valid_escape(a, b),
        _ => false,
    }
}

fn would_start_number(a: Option<char>, b: Option<char>, c: Option<char>) -> bool {
    let digit = |x: Option<char>| x.is_some_and(|x| x.is_ascii_digit());
    match a {
        Some('+' | '-') => digit(b) || (b == Some('.') && digit(c)),
        Some('.') => digit(b),
        a => digit(a),
    }
}

struct Lexer {
    c: Vec<char>,
    pos: usize,
}

impl Lexer {
    fn peek(&self, n: usize) -> Option<char> {
        self.c.get(self.pos + n).copied()
    }

    fn skip_comments(&mut self) {
        while self.peek(0) == Some('/') && self.peek(1) == Some('*') {
            self.pos += 2;
            while self.pos < self.c.len() && !(self.peek(0) == Some('*') && self.peek(1) == Some('/')) {
                self.pos += 1;
            }
            self.pos = (self.pos + 2).min(self.c.len()); // unterminated comment runs to EOF
        }
    }

    fn next_token(&mut self) -> Option<Token> {
        self.skip_comments();
        let ch = self.peek(0)?;
        let (p1, p2) = (self.peek(1), self.peek(2));
        Some(match ch {
            c if is_ws(c) => {
                while self.peek(0).is_some_and(is_ws) {
                    self.pos += 1;
                }
                Token::Whitespace
            }
            '"' | '\'' => self.string(ch),
            '#' => {
                self.pos += 1;
                if self.peek(0).is_some_and(is_name) || valid_escape(self.peek(0), self.peek(1)) {
                    let is_id = would_start_ident(self.peek(0), self.peek(1), self.peek(2));
                    Token::Hash { value: self.name(), is_id }
                } else {
                    Token::Delim('#')
                }
            }
            '(' => self.single(Token::LParen),
            ')' => self.single(Token::RParen),
            '[' => self.single(Token::LBracket),
            ']' => self.single(Token::RBracket),
            '{' => self.single(Token::LBrace),
            '}' => self.single(Token::RBrace),
            ',' => self.single(Token::Comma),
            ':' => self.single(Token::Colon),
            ';' => self.single(Token::Semicolon),
            '+' | '.' if would_start_number(Some(ch), p1, p2) => self.numeric(),
            '-' if would_start_number(Some(ch), p1, p2) => self.numeric(),
            '-' if p1 == Some('-') && p2 == Some('>') => {
                self.pos += 3;
                Token::Cdc
            }
            '-' if would_start_ident(Some(ch), p1, p2) => self.ident_like(),
            '<' if p1 == Some('!') && p2 == Some('-') && self.peek(3) == Some('-') => {
                self.pos += 4;
                Token::Cdo
            }
            '@' => {
                self.pos += 1;
                if would_start_ident(self.peek(0), self.peek(1), self.peek(2)) {
                    Token::AtKeyword(self.name())
                } else {
                    Token::Delim('@')
                }
            }
            '\\' if valid_escape(Some(ch), p1) => self.ident_like(),
            c if c.is_ascii_digit() => self.numeric(),
            c if is_name_start(c) => self.ident_like(),
            c => {
                self.pos += 1;
                Token::Delim(c)
            }
        })
    }

    fn single(&mut self, t: Token) -> Token {
        self.pos += 1;
        t
    }

    fn string(&mut self, ending: char) -> Token {
        self.pos += 1;
        let mut s = String::new();
        loop {
            match self.peek(0) {
                None => return Token::String(s), // EOF: parse error, but the string is kept
                Some(c) if c == ending => {
                    self.pos += 1;
                    return Token::String(s);
                }
                Some('\n') => return Token::BadString, // unescaped newline
                Some('\\') => match self.peek(1) {
                    None => self.pos += 1,
                    Some('\n') => self.pos += 2, // line continuation
                    Some(_) => {
                        self.pos += 1;
                        s.push(self.escape());
                    }
                },
                Some(c) => {
                    s.push(c);
                    self.pos += 1;
                }
            }
        }
    }

    /// Called just after a `\`. Reads 1-6 hex digits (plus one trailing space) or one literal char.
    fn escape(&mut self) -> char {
        let Some(c) = self.peek(0) else { return '\u{FFFD}' };
        if c.is_ascii_hexdigit() {
            let mut v: u32 = 0;
            let mut n = 0;
            while n < 6 && self.peek(0).is_some_and(|c| c.is_ascii_hexdigit()) {
                v = v * 16 + self.peek(0).unwrap().to_digit(16).unwrap();
                self.pos += 1;
                n += 1;
            }
            if self.peek(0).is_some_and(is_ws) {
                self.pos += 1;
            }
            if v == 0 { '\u{FFFD}' } else { char::from_u32(v).unwrap_or('\u{FFFD}') }
        } else {
            self.pos += 1;
            c
        }
    }

    fn name(&mut self) -> String {
        let mut s = String::new();
        loop {
            match self.peek(0) {
                Some(c) if is_name(c) => {
                    s.push(c);
                    self.pos += 1;
                }
                Some('\\') if valid_escape(self.peek(0), self.peek(1)) => {
                    self.pos += 1;
                    s.push(self.escape());
                }
                _ => return s,
            }
        }
    }

    fn number(&mut self) -> Num {
        let mut repr = String::new();
        let mut is_integer = true;
        if matches!(self.peek(0), Some('+' | '-')) {
            repr.push(self.peek(0).unwrap());
            self.pos += 1;
        }
        let digits = |lx: &mut Lexer, repr: &mut String| {
            while let Some(d) = lx.peek(0).filter(char::is_ascii_digit) {
                repr.push(d);
                lx.pos += 1;
            }
        };
        digits(self, &mut repr);
        if self.peek(0) == Some('.') && self.peek(1).is_some_and(|c| c.is_ascii_digit()) {
            repr.push('.');
            self.pos += 1;
            is_integer = false;
            digits(self, &mut repr);
        }
        if matches!(self.peek(0), Some('e' | 'E')) {
            let (a, b) = (self.peek(1), self.peek(2));
            let digit = |x: Option<char>| x.is_some_and(|c| c.is_ascii_digit());
            if digit(a) || (matches!(a, Some('+' | '-')) && digit(b)) {
                repr.push('e');
                self.pos += 1;
                if matches!(self.peek(0), Some('+' | '-')) {
                    repr.push(self.peek(0).unwrap());
                    self.pos += 1;
                }
                is_integer = false;
                digits(self, &mut repr);
            }
        }
        let value = repr.parse::<f64>().unwrap_or(0.0);
        Num { value, is_integer, has_sign: repr.starts_with(['+', '-']) }
    }

    fn numeric(&mut self) -> Token {
        let num = self.number();
        if would_start_ident(self.peek(0), self.peek(1), self.peek(2)) {
            Token::Dimension(num, self.name())
        } else if self.peek(0) == Some('%') {
            self.pos += 1;
            Token::Percentage(num)
        } else {
            Token::Number(num)
        }
    }

    fn ident_like(&mut self) -> Token {
        let name = self.name();
        if self.peek(0) != Some('(') {
            return Token::Ident(name);
        }
        self.pos += 1;
        if name.eq_ignore_ascii_case("url") {
            // `url("x")` is an ordinary function (its argument is a string token);
            // `url(x)` is one special token.
            let mut look = 0;
            while self.peek(look).is_some_and(is_ws) {
                look += 1;
            }
            if matches!(self.peek(look), Some('"' | '\'')) {
                return Token::Function(name);
            }
            return self.url();
        }
        Token::Function(name)
    }

    fn url(&mut self) -> Token {
        while self.peek(0).is_some_and(is_ws) {
            self.pos += 1;
        }
        let mut s = String::new();
        loop {
            match self.peek(0) {
                None => return Token::Url(s),
                Some(')') => {
                    self.pos += 1;
                    return Token::Url(s);
                }
                Some(c) if is_ws(c) => {
                    while self.peek(0).is_some_and(is_ws) {
                        self.pos += 1;
                    }
                    return match self.peek(0) {
                        None => Token::Url(s),
                        Some(')') => {
                            self.pos += 1;
                            Token::Url(s)
                        }
                        _ => self.bad_url_remnants(),
                    };
                }
                Some('"' | '\'' | '(') => return self.bad_url_remnants(),
                Some(c) if is_non_printable(c) => return self.bad_url_remnants(),
                Some('\\') => {
                    if valid_escape(self.peek(0), self.peek(1)) {
                        self.pos += 1;
                        s.push(self.escape());
                    } else {
                        return self.bad_url_remnants();
                    }
                }
                Some(c) => {
                    s.push(c);
                    self.pos += 1;
                }
            }
        }
    }

    fn bad_url_remnants(&mut self) -> Token {
        loop {
            match self.peek(0) {
                None => return Token::BadUrl,
                Some(')') => {
                    self.pos += 1;
                    return Token::BadUrl;
                }
                Some('\\') if valid_escape(self.peek(0), self.peek(1)) => {
                    self.pos += 1;
                    self.escape();
                }
                Some(_) => self.pos += 1,
            }
        }
    }
}

// ---- serialization ------------------------------------------------------------------

/// Writes `s` as a CSS identifier, escaping anything that would not survive a re-parse.
pub fn serialize_ident(s: &str, out: &mut String) {
    let mut chars = s.chars().peekable();
    let mut first = true;
    while let Some(c) = chars.next() {
        let needs_escape = if first {
            // a leading digit, or `-` followed by a digit, must be escaped; a lone `-` too
            c.is_ascii_digit()
                || (c == '-' && (chars.peek().is_none() || chars.peek().is_some_and(char::is_ascii_digit)))
                || !(is_name_start(c) || c == '-')
        } else {
            !is_name(c)
        };
        if needs_escape {
            if c.is_ascii_graphic() && !c.is_ascii_digit() {
                out.push('\\');
                out.push(c);
            } else {
                let _ = write!(out, "\\{:x} ", c as u32);
            }
        } else {
            out.push(c);
        }
        first = false;
    }
}

fn serialize_string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\a "),
            c => out.push(c),
        }
    }
    out.push('"');
}

pub fn serialize_number(n: &Num, out: &mut String) {
    if n.has_sign && n.value >= 0.0 {
        out.push('+');
    }
    if n.value.fract() == 0.0 && n.value.abs() < 1e15 {
        let _ = write!(out, "{}", n.value as i64);
    } else {
        let _ = write!(out, "{}", n.value);
    }
}

impl Token {
    pub fn write_css(&self, out: &mut String) {
        match self {
            Token::Ident(s) => serialize_ident(s, out),
            Token::Function(s) => {
                serialize_ident(s, out);
                out.push('(');
            }
            Token::AtKeyword(s) => {
                out.push('@');
                serialize_ident(s, out);
            }
            Token::Hash { value, .. } => {
                out.push('#');
                for c in value.chars() {
                    if is_name(c) {
                        out.push(c);
                    } else {
                        out.push('\\');
                        out.push(c);
                    }
                }
            }
            Token::String(s) => serialize_string(s, out),
            Token::BadString => out.push_str("\"\n"),
            Token::Url(s) => {
                out.push_str("url(");
                for c in s.chars() {
                    if matches!(c, '(' | ')' | '"' | '\'' | '\\') || c.is_whitespace() {
                        out.push('\\');
                    }
                    out.push(c);
                }
                out.push(')');
            }
            Token::BadUrl => out.push_str("url(()"),
            Token::Delim(c) => out.push(*c),
            Token::Number(n) => serialize_number(n, out),
            Token::Percentage(n) => {
                serialize_number(n, out);
                out.push('%');
            }
            Token::Dimension(n, u) => {
                serialize_number(n, out);
                serialize_ident(u, out);
            }
            Token::Whitespace => out.push(' '),
            Token::Cdo => out.push_str("<!--"),
            Token::Cdc => out.push_str("-->"),
            Token::Colon => out.push(':'),
            Token::Semicolon => out.push(';'),
            Token::Comma => out.push(','),
            Token::LBracket => out.push('['),
            Token::RBracket => out.push(']'),
            Token::LParen => out.push('('),
            Token::RParen => out.push(')'),
            Token::LBrace => out.push('{'),
            Token::RBrace => out.push('}'),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Token::*;

    fn n(v: f64, i: bool) -> Num {
        Num { value: v, is_integer: i, has_sign: false }
    }

    fn s(v: f64, i: bool) -> Num {
        Num { value: v, is_integer: i, has_sign: true }
    }

    #[test]
    fn basics() {
        assert_eq!(
            tokenize("a.b#c { color: red; }"),
            vec![
                Ident("a".into()),
                Delim('.'),
                Ident("b".into()),
                Hash { value: "c".into(), is_id: true },
                Whitespace,
                LBrace,
                Whitespace,
                Ident("color".into()),
                Colon,
                Whitespace,
                Ident("red".into()),
                Semicolon,
                Whitespace,
                RBrace
            ]
        );
    }

    #[test]
    fn numbers_and_units() {
        assert_eq!(tokenize("12 -3.5 +.5 1e3 10px 50% 2n-1 1.5E-2em"), vec![
            Number(n(12.0, true)), Whitespace, Number(s(-3.5, false)), Whitespace, Number(s(0.5, false)), Whitespace,
            Number(n(1000.0, false)), Whitespace, Dimension(n(10.0, true), "px".into()), Whitespace,
            Percentage(n(50.0, true)), Whitespace, Dimension(n(2.0, true), "n-1".into()), Whitespace,
            Dimension(n(0.015, false), "em".into()),
        ]);
    }

    #[test]
    fn strings_urls_escapes() {
        assert_eq!(tokenize(r#""a\"b\41 c""#), vec![String("a\"bAc".into())]);
        assert_eq!(tokenize("'a\nb'"), vec![BadString, Whitespace, Ident("b".into()), String("".into())]);
        assert_eq!(tokenize("url( a.png )"), vec![Url("a.png".into())]);
        assert_eq!(tokenize("url(\"a.png\")"), vec![Function("url".into()), String("a.png".into()), RParen]);
        assert_eq!(tokenize("url(a b)"), vec![BadUrl]);
        assert_eq!(tokenize(r"\31 23"), vec![Ident("123".into())]);
        assert_eq!(tokenize(r"a\:b"), vec![Ident("a:b".into())]);
    }

    #[test]
    fn at_hash_cdo_comments() {
        assert_eq!(tokenize("@media/*x*/<!-- --> #123 #a1"), vec![
            AtKeyword("media".into()), Cdo, Whitespace, Cdc, Whitespace,
            Hash { value: "123".into(), is_id: false }, Whitespace, Hash { value: "a1".into(), is_id: true },
        ]);
        assert_eq!(tokenize("a/* unterminated"), vec![Ident("a".into())]);
    }

    #[test]
    fn minus_cases() {
        assert_eq!(tokenize("--x -y - -5 a-b"), vec![
            Ident("--x".into()), Whitespace, Ident("-y".into()), Whitespace, Delim('-'), Whitespace,
            Number(s(-5.0, true)), Whitespace, Ident("a-b".into()),
        ]);
    }

    #[test]
    fn serialize_roundtrip() {
        let src = "a:not(.b)>c{margin:-1.5px 10% url(x.png);content:\"hi\\\"\";--x:2n+1}";
        let toks = tokenize(src);
        let mut out = std::string::String::new();
        for t in &toks {
            t.write_css(&mut out);
        }
        assert_eq!(tokenize(&out), toks);
    }
}
