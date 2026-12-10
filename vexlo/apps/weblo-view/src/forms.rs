//! Form controls and keyboard shortcuts for an interactive [`WebView`](crate::WebView): what a tap
//! on a text box, check box, radio or drop-down does, and the `[1]` / `[Shift + 2]` hotkeys that
//! pages can print on their links.

use ratatui::crossterm::event::KeyModifiers;
use weblo::{Document, NodeId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Control {
    Text(String),
    Toggle { checked: bool, radio: bool },
    Select,
}

/// The form control at or above `node`, if any (a tap lands on the deepest element).
pub fn control_at(doc: &Document, mut node: NodeId) -> Option<(NodeId, Control)> {
    loop {
        if let Some(e) = doc.element(node) {
            match e.name.as_str() {
                "input" => {
                    let c = match e.attr("type").unwrap_or("text").to_ascii_lowercase().as_str() {
                        "checkbox" => Control::Toggle { checked: e.attr("checked").is_some(), radio: false },
                        "radio" => Control::Toggle { checked: e.attr("checked").is_some(), radio: true },
                        "button" | "submit" | "reset" | "hidden" | "image" | "file" => return None,
                        _ => Control::Text(e.attr("value").unwrap_or("").to_string()),
                    };
                    return Some((node, c));
                }
                "textarea" => return Some((node, Control::Text(doc.text_content(node)))),
                "select" => return Some((node, Control::Select)),
                _ => {}
            }
        }
        node = doc.parent(node)?;
    }
}

fn shifted(k: char) -> char {
    match k {
        '1' => '!', '2' => '@', '3' => '#', '4' => '$', '5' => '%', '6' => '^', '7' => '&', '8' => '*', '9' => '(', '0' => ')',
        c => c.to_ascii_uppercase(),
    }
}

/// The link whose text starts with the hotkey label for this key: `[d]`, `[Shift + d]`, `[Ctrl + d]`.
pub fn hotkey_target(doc: &Document, c: char, mods: KeyModifiers) -> Option<NodeId> {
    for n in doc.descendant_elements(doc.root()) {
        let Some(e) = doc.element(n) else { continue };
        if !(matches!(e.name.as_str(), "a" | "button") || e.classes().any(|k| k.starts_with("link-") || k == "macro-link")) {
            continue;
        }
        let t = doc.text_content(n);
        let Some(rest) = t.trim_start().strip_prefix('[') else { continue };
        let Some((label, _)) = rest.split_once(']') else { continue };
        let (shift, ctrl, alt, ch) = match label.rsplit_once(" + ") {
            None => (false, false, false, label),
            Some((m, k)) => (m.contains("Shift"), m.contains("Ctrl"), m.contains("Alt"), k),
        };
        let mut it = ch.chars();
        let (Some(k), None) = (it.next(), it.next()) else { continue };
        let want = if shift { shifted(k) } else { k.to_ascii_lowercase() };
        if want == c && ctrl == mods.contains(KeyModifiers::CONTROL) && alt == mods.contains(KeyModifiers::ALT) {
            return Some(n);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_and_hotkeys() {
        let d = weblo::html::parse("<p><a id=a>[1] Go</a> <a id=b>[Shift + 2] Back</a> <input id=t value=x><input id=c type=checkbox checked></p>");
        let by = |id: &str| d.descendant_elements(d.root()).find(|&n| d.element(n).unwrap().attr("id") == Some(id)).unwrap();
        assert_eq!(hotkey_target(&d, '1', KeyModifiers::NONE), Some(by("a")));
        assert_eq!(hotkey_target(&d, '@', KeyModifiers::NONE), Some(by("b")));
        assert_eq!(hotkey_target(&d, '2', KeyModifiers::NONE), None);
        assert_eq!(control_at(&d, by("t")).unwrap().1, Control::Text("x".into()));
        assert_eq!(control_at(&d, by("c")).unwrap().1, Control::Toggle { checked: true, radio: false });
        assert!(control_at(&d, by("a")).is_none());
    }
}
