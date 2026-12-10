//! What the front end draws on top of the picture: windows, text, gauges. Positions are in the game's
//! own 480x272 view units.

pub type Col = [f32; 4];
pub const WHITE: Col = [1.0, 1.0, 1.0, 1.0];
pub const GREY: Col = [0.62, 0.64, 0.74, 1.0];
pub const GOLD: Col = [1.0, 0.86, 0.4, 1.0];
pub const RED: Col = [1.0, 0.45, 0.4, 1.0];
pub const GREEN: Col = [0.55, 1.0, 0.6, 1.0];
pub const BLUE: Col = [0.55, 0.78, 1.0, 1.0];

#[derive(Clone, Debug, PartialEq)]
pub enum UiItem {
    Window { x: f32, y: f32, w: f32, h: f32 },
    Text { x: f32, y: f32, s: String, px: f32, col: Col },
    Bar { x: f32, y: f32, w: f32, h: f32, frac: f32, col: Col },
    /// The pointing hand next to the chosen entry.
    Cursor { x: f32, y: f32 },
    /// Full-screen darkening (0 clear .. 1 black).
    Fade(f32),
}

pub fn text(v: &mut Vec<UiItem>, x: f32, y: f32, s: impl Into<String>, px: f32, col: Col) {
    v.push(UiItem::Text { x, y, s: s.into(), px, col });
}

/// Text of the whole list, for tests and accessibility.
pub fn plain(items: &[UiItem]) -> String {
    items.iter().filter_map(|i| if let UiItem::Text { s, .. } = i { Some(s.as_str()) } else { None }).collect::<Vec<_>>().join("\n")
}

/// Break text into lines of at most `n` characters at spaces; `\n` forces a break.
pub fn wrap(s: &str, n: usize) -> Vec<String> {
    let mut out = vec![];
    for para in s.split('\n') {
        let mut line = String::new();
        for word in para.split_whitespace() {
            if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > n {
                out.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        out.push(line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_breaks_at_spaces() {
        assert_eq!(wrap("one two three four", 9), vec!["one two", "three", "four"]);
        assert_eq!(wrap("a\nb", 10), vec!["a", "b"]);
        assert!(wrap("", 5) == vec![String::new()]);
    }
}
