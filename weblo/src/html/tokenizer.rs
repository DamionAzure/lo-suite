//! HTML tokenizer: turns text into `Token`s (start tag, end tag, text, comment, doctype).
//!
//! The WHATWG spec describes this as ~80 states. Here it is a hand-written scanner that
//! follows the same rules but reads like normal code. Everything it does is on byte
//! offsets; that is safe because every delimiter we stop at (`<`, `>`, `/`, `=`, quotes,
//! whitespace) is ASCII, so we can never land in the middle of a UTF-8 character.

use std::borrow::Cow;

use super::entities::ENTITIES;
use crate::dom::Attr;

#[derive(Clone, Debug, PartialEq)]
pub enum Token {
    Doctype { name: Option<String>, public_id: Option<String>, system_id: Option<String> },
    StartTag { name: String, attrs: Vec<Attr>, self_closing: bool },
    EndTag { name: String },
    Comment(String),
    /// A run of text with character references already decoded (`&amp;` -> `&`).
    Text(String),
    Eof,
}

/// How the tokenizer reads the text *inside* an element. The tree builder switches this on
/// after it opens `<script>`, `<style>`, `<textarea>`, `<title>`, ...
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RawKind {
    /// `<title>`, `<textarea>`: no tags inside, but `&amp;` is still decoded.
    Rcdata,
    /// `<script>`, `<style>`, `<xmp>`, `<iframe>`, ...: no tags, no entities.
    RawText,
    /// `<plaintext>`: everything until the end of the file is text.
    Plaintext,
}

/// A recoverable problem. HTML never fails to parse; browsers just keep going, and so do we.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    /// Byte offset into the (newline-normalized) input.
    pub pos: usize,
    pub message: &'static str,
}

pub struct Tokenizer<'a> {
    src: &'a str,
    pos: usize,
    raw: Option<(RawKind, String)>,
    pub errors: Vec<ParseError>,
}

fn is_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | 0x0C | b'\r')
}

impl<'a> Tokenizer<'a> {
    pub fn new(src: &'a str) -> Self {
        Tokenizer { src, pos: 0, raw: None, errors: Vec::new() }
    }

    /// Called by the tree builder right after it opens an element with special text rules.
    pub fn set_raw(&mut self, kind: RawKind, end_tag: &str) {
        self.raw = Some((kind, end_tag.to_string()));
    }

    fn err(&mut self, message: &'static str) {
        self.errors.push(ParseError { pos: self.pos, message });
    }

    fn cur(&self) -> Option<u8> {
        self.src.as_bytes().get(self.pos).copied()
    }

    fn at(&self, offset: usize) -> Option<u8> {
        self.src.as_bytes().get(self.pos + offset).copied()
    }

    fn skip_ws(&mut self) {
        while self.cur().is_some_and(is_ws) {
            self.pos += 1;
        }
    }

    fn starts_with_ci(&self, i: usize, needle: &str) -> bool {
        self.src.as_bytes().get(i..i + needle.len()).is_some_and(|s| s.eq_ignore_ascii_case(needle.as_bytes()))
    }

    pub fn next_token(&mut self) -> Token {
        if let Some((kind, name)) = self.raw.take() {
            if let Some(t) = self.read_raw(kind, &name) {
                return t;
            }
        }
        if self.pos >= self.src.len() {
            return Token::Eof;
        }
        if self.cur() == Some(b'<') && self.markup_starts_here() {
            return self.read_markup();
        }
        self.read_text()
    }

    // ---- text -------------------------------------------------------------------------

    /// Does the `<` at `pos` begin a tag/comment/doctype? (A lone `<` in `a < b` does not.)
    fn markup_starts_here(&self) -> bool {
        match self.at(1) {
            Some(b) if b.is_ascii_alphabetic() => true,
            Some(b'!') | Some(b'?') => true,
            Some(b'/') => self.at(2).is_some(), // `</` + EOF is just text
            _ => false,
        }
    }

    fn read_text(&mut self) -> Token {
        let mut out = String::new();
        while self.pos < self.src.len() {
            if self.cur() == Some(b'<') {
                if self.markup_starts_here() {
                    break;
                }
                out.push('<');
                self.pos += 1;
                continue;
            }
            let rest = &self.src[self.pos..];
            let n = rest.find('<').unwrap_or(rest.len());
            out.push_str(&decode_entities(&rest[..n], false));
            self.pos += n;
        }
        Token::Text(out)
    }

    fn read_raw(&mut self, kind: RawKind, end_tag: &str) -> Option<Token> {
        let start = self.pos;
        let end = match kind {
            RawKind::Plaintext => self.src.len(),
            _ => find_raw_end(&self.src[start..], end_tag).map_or(self.src.len(), |i| start + i),
        };
        if end == start {
            return None;
        }
        self.pos = end;
        let text = &self.src[start..end];
        Some(Token::Text(if kind == RawKind::Rcdata { decode_entities(text, false).into_owned() } else { text.to_string() }))
    }

    // ---- markup -----------------------------------------------------------------------

    fn read_markup(&mut self) -> Token {
        match self.at(1) {
            Some(b'!') => self.read_declaration(),
            Some(b'?') => self.read_bogus_comment(self.pos + 1),
            Some(b'/') => self.read_end_tag(),
            _ => self.read_start_tag(),
        }
    }

    fn read_bogus_comment(&mut self, content_start: usize) -> Token {
        let rest = &self.src[content_start..];
        match rest.find('>') {
            Some(n) => {
                self.pos = content_start + n + 1;
                Token::Comment(rest[..n].to_string())
            }
            None => {
                self.pos = self.src.len();
                Token::Comment(rest.to_string())
            }
        }
    }

    fn read_declaration(&mut self) -> Token {
        if self.src[self.pos..].starts_with("<!--") {
            return self.read_comment();
        }
        if self.starts_with_ci(self.pos, "<!doctype") {
            return self.read_doctype();
        }
        // `<![CDATA[ ... ]]>` is only real inside SVG/MathML; in HTML it is a bogus comment.
        self.err("incorrectly-opened-comment");
        self.read_bogus_comment(self.pos + 2)
    }

    fn read_comment(&mut self) -> Token {
        let start = self.pos + 4;
        let rest = &self.src[start..];
        if rest.starts_with('>') {
            self.err("abrupt-closing-of-empty-comment");
            self.pos = start + 1;
            return Token::Comment(String::new());
        }
        if rest.starts_with("->") {
            self.err("abrupt-closing-of-empty-comment");
            self.pos = start + 2;
            return Token::Comment(String::new());
        }
        // A comment ends at `-->` or (as an error) `--!>`.
        let a = rest.find("-->").map(|i| (i, 3));
        let b = rest.find("--!>").map(|i| (i, 4));
        let end = match (a, b) {
            (Some(x), Some(y)) => Some(if x.0 <= y.0 { x } else { y }),
            (x, y) => x.or(y),
        };
        match end {
            Some((i, len)) => {
                self.pos = start + i + len;
                Token::Comment(rest[..i].to_string())
            }
            None => {
                self.pos = self.src.len();
                self.err("eof-in-comment");
                Token::Comment(rest.to_string())
            }
        }
    }

    fn read_doctype(&mut self) -> Token {
        let src = self.src;
        let b = src.as_bytes();
        let mut i = self.pos + "<!doctype".len();
        let skip_ws = |i: &mut usize| {
            while *i < b.len() && is_ws(b[*i]) {
                *i += 1;
            }
        };
        let quoted = |i: &mut usize| -> Option<String> {
            let q = *b.get(*i)?;
            if q != b'"' && q != b'\'' {
                return None;
            }
            let s = *i + 1;
            let n = src[s..].find(q as char)?;
            *i = s + n + 1;
            Some(src[s..s + n].to_string())
        };
        skip_ws(&mut i);
        let name_start = i;
        while i < b.len() && !is_ws(b[i]) && b[i] != b'>' {
            i += 1;
        }
        let name = (i > name_start).then(|| src[name_start..i].to_ascii_lowercase());
        skip_ws(&mut i);
        let (mut public_id, mut system_id) = (None, None);
        let ci = |i: usize, s: &str| b.get(i..i + s.len()).is_some_and(|x| x.eq_ignore_ascii_case(s.as_bytes()));
        if ci(i, "public") {
            i += 6;
            skip_ws(&mut i);
            public_id = quoted(&mut i);
            skip_ws(&mut i);
            system_id = quoted(&mut i);
        } else if ci(i, "system") {
            i += 6;
            skip_ws(&mut i);
            system_id = quoted(&mut i);
        }
        // Anything else up to the `>` is ignored (a "bogus doctype").
        match src[i..].find('>') {
            Some(n) => self.pos = i + n + 1,
            None => {
                self.pos = src.len();
                self.err("eof-in-doctype");
            }
        }
        Token::Doctype { name, public_id, system_id }
    }

    fn read_name(&mut self) -> String {
        let start = self.pos;
        while self.cur().is_some_and(|c| !is_ws(c) && c != b'/' && c != b'>') {
            self.pos += 1;
        }
        self.src[start..self.pos].to_ascii_lowercase()
    }

    fn read_start_tag(&mut self) -> Token {
        self.pos += 1; // '<'
        let name = self.read_name();
        match self.read_attrs() {
            Some((attrs, self_closing)) => Token::StartTag { name, attrs, self_closing },
            None => Token::Eof, // EOF inside a tag: the tag is dropped
        }
    }

    fn read_end_tag(&mut self) -> Token {
        match self.at(2) {
            Some(b) if b.is_ascii_alphabetic() => {
                self.pos += 2;
                let name = self.read_name();
                match self.read_attrs() {
                    Some(_) => Token::EndTag { name }, // attributes on end tags are ignored
                    None => Token::Eof,
                }
            }
            Some(b'>') => {
                self.err("missing-end-tag-name"); // `</>` is dropped entirely
                self.pos += 3;
                self.next_token()
            }
            _ => {
                self.err("invalid-first-character-of-tag-name");
                self.read_bogus_comment(self.pos + 2)
            }
        }
    }

    /// Reads attributes up to and including the closing `>`. Returns `None` at EOF.
    fn read_attrs(&mut self) -> Option<(Vec<Attr>, bool)> {
        let mut attrs: Vec<Attr> = Vec::new();
        loop {
            self.skip_ws();
            let Some(b) = self.cur() else {
                self.err("eof-in-tag");
                return None;
            };
            match b {
                b'>' => {
                    self.pos += 1;
                    return Some((attrs, false));
                }
                b'/' => {
                    self.pos += 1;
                    if self.cur() == Some(b'>') {
                        self.pos += 1;
                        return Some((attrs, true));
                    }
                    self.err("unexpected-solidus-in-tag");
                    continue;
                }
                _ => {}
            }
            // attribute name (a leading `=` is an error but becomes part of the name)
            let start = self.pos;
            if b == b'=' {
                self.err("unexpected-equals-sign-before-attribute-name");
                self.pos += 1;
            }
            while self.cur().is_some_and(|c| !is_ws(c) && c != b'/' && c != b'>' && c != b'=') {
                self.pos += 1;
            }
            let name = self.src[start..self.pos].to_ascii_lowercase();

            self.skip_ws();
            let mut value = String::new();
            if self.cur() == Some(b'=') {
                self.pos += 1;
                self.skip_ws();
                match self.cur() {
                    Some(q @ (b'"' | b'\'')) => {
                        self.pos += 1;
                        let s = self.pos;
                        let Some(n) = self.src[s..].find(q as char) else {
                            self.pos = self.src.len();
                            self.err("eof-in-tag");
                            return None;
                        };
                        value = decode_entities(&self.src[s..s + n], true).into_owned();
                        self.pos = s + n + 1;
                    }
                    Some(b'>') => self.err("missing-attribute-value"),
                    Some(_) => {
                        let s = self.pos;
                        while self.cur().is_some_and(|c| !is_ws(c) && c != b'>') {
                            self.pos += 1;
                        }
                        value = decode_entities(&self.src[s..self.pos], true).into_owned();
                    }
                    None => {
                        self.err("eof-in-tag");
                        return None;
                    }
                }
            }
            if attrs.iter().any(|a| a.name == name) {
                self.err("duplicate-attribute"); // the first one wins
            } else {
                attrs.push(Attr { name, value });
            }
        }
    }
}

/// Finds `</name` followed by whitespace, `/` or `>` (case-insensitive) in raw-text content.
fn find_raw_end(s: &str, name: &str) -> Option<usize> {
    let b = s.as_bytes();
    for (i, _) in s.match_indices("</") {
        let n = i + 2;
        if b.get(n..n + name.len()).is_some_and(|x| x.eq_ignore_ascii_case(name.as_bytes())) {
            if let Some(&c) = b.get(n + name.len()) {
                if is_ws(c) || c == b'/' || c == b'>' {
                    return Some(i);
                }
            }
        }
    }
    None
}

// ---- character references ------------------------------------------------------------

/// Windows-1252 fixups: HTML says `&#150;` means an en dash, not the C1 control U+0096.
const C1_MAP: [u32; 32] = [
    0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x8D, 0x017D,
    0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D,
    0x017E, 0x0178,
];

/// Replaces `&amp;`, `&#65;`, `&#x41;` ... in `s`. `in_attr` turns on the extra rule that an
/// unterminated name followed by `=` or a letter is left alone (`?a=1&copy=2` stays as is).
pub fn decode_entities(s: &str, in_attr: bool) -> Cow<'_, str> {
    if !s.contains('&') {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        let Some(off) = s[i..].find('&') else {
            out.push_str(&s[i..]);
            break;
        };
        out.push_str(&s[i..i + off]);
        i += off;
        match decode_one(&s[i..], in_attr) {
            Some((text, used)) => {
                out.push_str(&text);
                i += used;
            }
            None => {
                out.push('&');
                i += 1;
            }
        }
    }
    Cow::Owned(out)
}

/// `rest` starts with `&`. Returns the replacement and how many bytes it covered.
fn decode_one(rest: &str, in_attr: bool) -> Option<(String, usize)> {
    let b = rest.as_bytes();
    if b.get(1) == Some(&b'#') {
        let (radix, digits_start) = if matches!(b.get(2), Some(b'x' | b'X')) { (16, 3) } else { (10, 2) };
        let mut j = digits_start;
        let mut value: u32 = 0;
        while let Some(d) = b.get(j).and_then(|&c| (c as char).to_digit(radix)) {
            value = value.saturating_mul(radix).saturating_add(d).min(0x11_0000);
            j += 1;
        }
        if j == digits_start {
            return None; // `&#` with no digits stays literal
        }
        if b.get(j) == Some(&b';') {
            j += 1;
        }
        let code = match value {
            0 => 0xFFFD,
            0x80..=0x9F => C1_MAP[(value - 0x80) as usize],
            v => v,
        };
        let ch = char::from_u32(code).unwrap_or('\u{FFFD}'); // surrogates and > 10FFFF
        return Some((ch.to_string(), j));
    }

    let after = &rest[1..];
    let alnum = after.bytes().take_while(u8::is_ascii_alphanumeric).count();
    let cand = if after.as_bytes().get(alnum) == Some(&b';') { alnum + 1 } else { alnum };
    // The spec wants the longest table entry that is a prefix of what follows.
    for len in (1..=cand.min(32)).rev() {
        let name = &after[..len];
        if let Ok(idx) = ENTITIES.binary_search_by(|(k, _)| (*k).cmp(name)) {
            if !name.ends_with(';') && in_attr {
                if let Some(&next) = after.as_bytes().get(len) {
                    if next == b'=' || next.is_ascii_alphanumeric() {
                        return None;
                    }
                }
            }
            return Some((ENTITIES[idx].1.to_string(), 1 + len));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(s: &str) -> Vec<Token> {
        let mut t = Tokenizer::new(s);
        let mut v = Vec::new();
        loop {
            match t.next_token() {
                Token::Eof => return v,
                x => v.push(x),
            }
        }
    }

    #[test]
    fn entities() {
        assert_eq!(decode_entities("a &amp; b &lt;c&gt; &copy; &#65;&#x42;&#150;", false), "a & b <c> © AB–");
        assert_eq!(decode_entities("&notit; &not", false), "¬it; ¬");
        assert_eq!(decode_entities("?a=1&copy=2", true), "?a=1&copy=2");
        assert_eq!(decode_entities("?a=1&copy;", true), "?a=1©");
        assert_eq!(decode_entities("&#; &bogus; &", false), "&#; &bogus; &");
        assert_eq!(decode_entities("&NotEqualTilde;", false), "\u{2242}\u{338}");
    }

    #[test]
    fn tags_and_attrs() {
        let t = toks("<DIV Class=a id='b' hidden data-x=\"1&amp;2\" class=dup />text");
        assert_eq!(
            t[0],
            Token::StartTag {
                name: "div".into(),
                attrs: vec![
                    Attr { name: "class".into(), value: "a".into() },
                    Attr { name: "id".into(), value: "b".into() },
                    Attr { name: "hidden".into(), value: "".into() },
                    Attr { name: "data-x".into(), value: "1&2".into() },
                ],
                self_closing: true
            }
        );
        assert_eq!(t[1], Token::Text("text".into()));
    }

    #[test]
    fn comments_doctype_and_stray_lt() {
        let t = toks("<!DOCTYPE html><!-- hi --><!--><?php x ?>a < b</>c");
        assert_eq!(t[0], Token::Doctype { name: Some("html".into()), public_id: None, system_id: None });
        assert_eq!(t[1], Token::Comment(" hi ".into()));
        assert_eq!(t[2], Token::Comment("".into()));
        assert_eq!(t[3], Token::Comment("?php x ?".into()));
        assert_eq!(t[4], Token::Text("a < b".into()));
        assert_eq!(t[5], Token::Text("c".into()));
    }

    #[test]
    fn raw_text() {
        let mut t = Tokenizer::new("var a = '</p>'; if (a<b) {}</SCRIPT >after");
        t.set_raw(RawKind::RawText, "script");
        assert_eq!(t.next_token(), Token::Text("var a = '</p>'; if (a<b) {}".into()));
        assert_eq!(t.next_token(), Token::EndTag { name: "script".into() });
        assert_eq!(t.next_token(), Token::Text("after".into()));
    }

    #[test]
    fn eof_in_tag_drops_it() {
        assert_eq!(toks("ok<div class=\"x"), vec![Token::Text("ok".into())]);
    }
}
