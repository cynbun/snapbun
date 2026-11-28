//! Parses key bindings like "Ctrl+Shift+S" and matches them against winit key events.

use winit::keyboard::{Key, ModifiersState, NamedKey};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    /// Lowercased key name: "s", "escape", "enter", "f5", "delete"...
    pub key: String,
}

impl Binding {
    pub fn parse(s: &str) -> Option<Binding> {
        let mut b = Binding {
            ctrl: false,
            shift: false,
            alt: false,
            key: String::new(),
        };
        for part in s.split('+').map(str::trim).filter(|p| !p.is_empty()) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" | "cmd" | "super" => b.ctrl = true,
                "shift" => b.shift = true,
                "alt" | "option" => b.alt = true,
                k => b.key = normalize(k),
            }
        }
        (!b.key.is_empty()).then_some(b)
    }

    pub fn matches(&self, key: &str, mods: ModifiersState) -> bool {
        self.key == key
            && self.ctrl == (mods.control_key() || mods.super_key())
            && self.alt == mods.alt_key()
            && self.shift == mods.shift_key()
    }

    pub fn label(&self) -> String {
        let mut s = String::new();
        if self.ctrl {
            s.push_str("Ctrl+");
        }
        if self.shift {
            s.push_str("Shift+");
        }
        if self.alt {
            s.push_str("Alt+");
        }
        let k = &self.key;
        if k.len() == 1 {
            s.push_str(&k.to_uppercase());
        } else {
            let mut c = k.chars();
            if let Some(f) = c.next() {
                s.push(f.to_ascii_uppercase());
                s.push_str(c.as_str());
            }
        }
        s
    }
}

fn normalize(k: &str) -> String {
    match k {
        "esc" => "escape".into(),
        "return" => "enter".into(),
        "del" => "delete".into(),
        "space" | " " => "space".into(),
        other => other.to_string(),
    }
}

/// Name for a winit logical key, matching what `Binding::parse` produces.
pub fn key_name(key: &Key) -> Option<String> {
    match key {
        Key::Character(c) => {
            let s = c.to_lowercase();
            if s == " " {
                Some("space".into())
            } else {
                Some(s)
            }
        }
        Key::Named(n) => Some(
            match n {
                NamedKey::Escape => "escape",
                NamedKey::Enter => "enter",
                NamedKey::Backspace => "backspace",
                NamedKey::Delete => "delete",
                NamedKey::Tab => "tab",
                NamedKey::Space => "space",
                NamedKey::ArrowLeft => "left",
                NamedKey::ArrowRight => "right",
                NamedKey::ArrowUp => "up",
                NamedKey::ArrowDown => "down",
                NamedKey::Home => "home",
                NamedKey::End => "end",
                NamedKey::PrintScreen => "printscreen",
                NamedKey::F1 => "f1",
                NamedKey::F2 => "f2",
                NamedKey::F3 => "f3",
                NamedKey::F4 => "f4",
                NamedKey::F5 => "f5",
                NamedKey::F6 => "f6",
                NamedKey::F7 => "f7",
                NamedKey::F8 => "f8",
                NamedKey::F9 => "f9",
                NamedKey::F10 => "f10",
                NamedKey::F11 => "f11",
                NamedKey::F12 => "f12",
                _ => return None,
            }
            .to_string(),
        ),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_match() {
        let b = Binding::parse("Ctrl+Shift+S").unwrap();
        assert!(b.ctrl && b.shift && !b.alt);
        assert_eq!(b.key, "s");
        let m = ModifiersState::CONTROL | ModifiersState::SHIFT;
        assert!(b.matches("s", m));
        assert!(!b.matches("s", ModifiersState::CONTROL));
        assert_eq!(b.label(), "Ctrl+Shift+S");
        let esc = Binding::parse("Esc").unwrap();
        assert!(esc.matches("escape", ModifiersState::empty()));
        assert!(Binding::parse("Ctrl+").is_none());
    }
}

/// Letter or digit printed on the physical key (US layout position), used when
/// the active layout produces a non-Latin character, so Ctrl+C still works on
/// a Cyrillic or Greek layout.
pub fn physical_name(k: &winit::keyboard::PhysicalKey) -> Option<String> {
    let winit::keyboard::PhysicalKey::Code(code) = k else {
        return None;
    };
    let s = format!("{code:?}");
    if let Some(l) = s.strip_prefix("Key")
        && l.len() == 1
    {
        return Some(l.to_ascii_lowercase());
    }
    s.strip_prefix("Digit").map(String::from)
}
