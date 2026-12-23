//! Keybind chords such as `Mod+Shift+Left`.

use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Mods(pub u8);

impl Mods {
    pub const CTRL: Mods = Mods(1);
    pub const ALT: Mods = Mods(2);
    pub const SHIFT: Mods = Mods(4);
    pub const CMD: Mods = Mods(8);

    pub fn with(self, other: Mods) -> Mods {
        Mods(self.0 | other.0)
    }

    fn named(name: &str) -> Option<Mods> {
        Some(match name.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => Mods::CTRL,
            "alt" | "option" | "opt" => Mods::ALT,
            "shift" => Mods::SHIFT,
            "cmd" | "command" | "super" => Mods::CMD,
            _ => return None,
        })
    }

    /// One or more modifiers, such as `alt` or `ctrl+alt`.
    pub fn parse(text: &str) -> Result<Mods, String> {
        text.split('+').try_fold(Mods::default(), |mods, name| {
            Mods::named(name.trim()).map(|m| mods.with(m)).ok_or(format!("unknown modifier `{name}` in `{text}`"))
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    /// Found by what it types, so it moves with the keyboard layout.
    Char(char),
    /// Found by position: a macOS virtual key code.
    Code(u16),
    WheelUp,
    WheelDown,
    WheelLeft,
    WheelRight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    pub mods: Mods,
    pub key: Key,
}

const NAMED: &[(&str, u16)] = &[
    ("return", 36),
    ("enter", 76),
    ("tab", 48),
    ("space", 49),
    ("backspace", 51),
    ("escape", 53),
    ("delete", 117),
    ("left", 123),
    ("right", 124),
    ("down", 125),
    ("up", 126),
    ("home", 115),
    ("end", 119),
    ("page_up", 116),
    ("page_down", 121),
    ("f1", 122),
    ("f2", 120),
    ("f3", 99),
    ("f4", 118),
    ("f5", 96),
    ("f6", 97),
    ("f7", 98),
    ("f8", 100),
    ("f9", 101),
    ("f10", 109),
    ("f11", 103),
    ("f12", 111),
    ("f13", 105),
    ("f14", 107),
    ("f15", 113),
    ("f16", 106),
    ("f17", 64),
    ("f18", 79),
    ("f19", 80),
    ("f20", 90),
];

const SYMBOLS: &[(&str, char)] = &[
    ("minus", '-'),
    ("equal", '='),
    ("plus", '+'),
    ("comma", ','),
    ("period", '.'),
    ("slash", '/'),
    ("backslash", '\\'),
    ("semicolon", ';'),
    ("apostrophe", '\''),
    ("grave", '`'),
    ("bracketleft", '['),
    ("bracketright", ']'),
];

/// Key codes on a US keyboard, for characters the active layout cannot type with one key.
const US_LAYOUT: &[(char, u16)] = &[
    ('a', 0),
    ('s', 1),
    ('d', 2),
    ('f', 3),
    ('h', 4),
    ('g', 5),
    ('z', 6),
    ('x', 7),
    ('c', 8),
    ('v', 9),
    ('b', 11),
    ('q', 12),
    ('w', 13),
    ('e', 14),
    ('r', 15),
    ('y', 16),
    ('t', 17),
    ('1', 18),
    ('2', 19),
    ('3', 20),
    ('4', 21),
    ('6', 22),
    ('5', 23),
    ('=', 24),
    ('9', 25),
    ('7', 26),
    ('-', 27),
    ('8', 28),
    ('0', 29),
    (']', 30),
    ('o', 31),
    ('u', 32),
    ('[', 33),
    ('i', 34),
    ('p', 35),
    ('l', 37),
    ('j', 38),
    ('\'', 39),
    ('k', 40),
    (';', 41),
    ('\\', 42),
    (',', 43),
    ('/', 44),
    ('n', 45),
    ('m', 46),
    ('.', 47),
    ('`', 50),
];

impl Chord {
    pub fn parse(text: &str, mod_key: Mods) -> Result<Chord, String> {
        let mut parts: Vec<&str> = text.split('+').map(str::trim).collect();
        let name = parts.pop().unwrap_or_default();
        let mut mods = Mods::default();
        for part in parts {
            let next = if part.eq_ignore_ascii_case("mod") { Some(mod_key) } else { Mods::named(part) };
            mods = mods.with(next.ok_or(format!("unknown modifier `{part}` in `{text}`"))?);
        }
        let lower = name.to_lowercase();
        let mut chars = lower.chars();
        let key = match (chars.next(), chars.next()) {
            (Some(c), None) => Key::Char(c),
            _ => match lower.as_str() {
                "wheelup" => Key::WheelUp,
                "wheeldown" => Key::WheelDown,
                "wheelleft" => Key::WheelLeft,
                "wheelright" => Key::WheelRight,
                name => NAMED
                    .iter()
                    .find(|(n, _)| *n == name)
                    .map(|(_, code)| Key::Code(*code))
                    .or_else(|| SYMBOLS.iter().find(|(n, _)| *n == name).map(|(_, c)| Key::Char(*c)))
                    .ok_or(format!("unknown key `{name}` in `{text}`"))?,
            },
        };
        Ok(Chord { mods, key })
    }
}

impl Key {
    /// The key code to listen for. `layout` maps what each key types without modifiers to its code.
    pub fn code(self, layout: &HashMap<char, u16>) -> Option<u16> {
        match self {
            Key::Code(code) => Some(code),
            Key::Char(c) => {
                layout.get(&c).copied().or_else(|| US_LAYOUT.iter().find(|(u, _)| *u == c).map(|(_, code)| *code))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_chords() {
        let m = Mods::CTRL.with(Mods::ALT);
        let parse = |t| Chord::parse(t, m);
        assert_eq!(parse("Mod+Shift+Left"), Ok(Chord { mods: m.with(Mods::SHIFT), key: Key::Code(123) }));
        assert_eq!(parse("Cmd+H"), Ok(Chord { mods: Mods::CMD, key: Key::Char('h') }));
        assert_eq!(parse("Mod+Minus"), Ok(Chord { mods: m, key: Key::Char('-') }));
        assert_eq!(parse("Mod+WheelUp"), Ok(Chord { mods: m, key: Key::WheelUp }));
        assert!(parse("Hyper+X").is_err());
        assert!(parse("Mod+Nope").is_err());
        assert!(parse("Mod+").is_err());
    }

    #[test]
    fn letters_follow_the_layout_and_fall_back_to_us_positions() {
        let german = HashMap::from([('z', 16), ('y', 6)]);
        assert_eq!(Key::Char('z').code(&german), Some(16));
        assert_eq!(Key::Char('=').code(&german), Some(24));
        assert_eq!(Key::Char('ß').code(&german), None);
    }
}
