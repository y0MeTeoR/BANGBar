//! A shortcut of the user's choice, as it stands in the settings: `win+space`, `ctrl+alt+k`.
use std::fmt;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hotkey {
    pub win: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// The number Windows has for the key itself.
    pub key: u8,
}
const SPACE: u8 = 0x20;
const F1: u8 = 0x70;

impl Hotkey {
    pub const WIN_SPACE: Hotkey = Hotkey { win: true, ctrl: false, alt: false, shift: false, key: SPACE };
    /// In one number, for the thread that looks at every key. None of them is 0.
    pub fn pack(self) -> u32 {
        self.key as u32 | (self.win as u32) << 8 | (self.ctrl as u32) << 9 | (self.alt as u32) << 10 | (self.shift as u32) << 11
    }
    pub fn unpack(n: u32) -> Hotkey {
        let on = |bit: u32| n >> bit & 1 != 0;
        Hotkey { win: on(8), ctrl: on(9), alt: on(10), shift: on(11), key: n as u8 }
    }
    /// Whether it can be one: nothing that is typed, and none of those without which Windows is hard to use.
    pub fn fits(self) -> bool {
        const TAB: u8 = 0x09;
        const ESCAPE: u8 = 0x1B;
        const DELETE: u8 = 0x2E;
        const F4: u8 = 0x73;
        let held = self.win || self.ctrl || self.alt;
        let typed = self.ctrl && !self.win && !self.alt && !self.shift && matches!(self.key, b'A' | b'C' | b'V' | b'X' | b'Z' | b'S');
        let taken = match self.key {
            TAB => self.alt || self.win,
            b'L' => self.win,
            F4 => self.alt,
            DELETE => self.ctrl && self.alt,
            _ => false,
        };
        // Modifiers, and keys of the mouse.
        let real = self.key > 0x07 && !matches!(self.key, 0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5 | ESCAPE);
        real && held && !typed && !taken
    }
    pub fn parse(s: &str) -> Option<Hotkey> {
        let mut h = Hotkey::default();
        for part in s.split('+').map(|p| p.trim().to_ascii_lowercase()) {
            match part.as_str() {
                "win" => h.win = true,
                "ctrl" => h.ctrl = true,
                "alt" => h.alt = true,
                "shift" => h.shift = true,
                _ if h.key != 0 => return None,
                k => h.key = key(k)?,
            }
        }
        Some(h).filter(|h| h.fits())
    }
}
fn key(name: &str) -> Option<u8> {
    let b = name.as_bytes();
    match b {
        b"space" => Some(SPACE),
        [c] if c.is_ascii_alphanumeric() => Some(c.to_ascii_uppercase()),
        [b'f', ..] => name[1..].parse().ok().filter(|n| (1..=24).contains(n)).map(|n: u8| F1 + n - 1),
        // Whatever has no name that is the same on every keyboard.
        [b'#', ..] => u8::from_str_radix(name.get(1..)?, 16).ok().filter(|k| *k != 0),
        _ => None,
    }
}
impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        for (on, name) in [(self.win, "win+"), (self.ctrl, "ctrl+"), (self.alt, "alt+"), (self.shift, "shift+")] {
            if on {
                f.write_str(name)?;
            }
        }
        match self.key {
            SPACE => f.write_str("space"),
            k if k.is_ascii_alphanumeric() && !k.is_ascii_lowercase() => write!(f, "{}", (k as char).to_ascii_lowercase()),
            k @ F1..=0x87 => write!(f, "f{}", k - F1 + 1),
            k => write!(f, "#{k:02x}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_is_written_is_read_again() {
        for s in ["win+space", "ctrl+alt+k", "alt+space", "win+shift+f3", "ctrl+#bf", "win+f24", "ctrl+shift+7"] {
            let h = Hotkey::parse(s).unwrap();
            assert_eq!(h.to_string(), s);
            assert_eq!(Hotkey::unpack(h.pack()), h);
        }
        assert_eq!(Hotkey::parse(" Win + Space "), Some(Hotkey::WIN_SPACE));
        for s in ["", "space", "shift+a", "win", "win+a+b", "win+f25", "win+é", "win+#", "win+#zz", "f5"] {
            assert_eq!(Hotkey::parse(s), None, "{s}");
        }
    }
    #[test]
    fn what_everybody_needs_stays() {
        for s in ["win+l", "alt+tab", "win+tab", "ctrl+c", "ctrl+v", "alt+f4", "ctrl+alt+#2e", "win+#1b", "win+#5b", "ctrl+#a0"] {
            assert_eq!(Hotkey::parse(s), None, "{s}");
        }
    }
}
