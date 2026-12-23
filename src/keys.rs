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

    pub fn contains(self, other: Mods) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn without(self, other: Mods) -> Mods {
        Mods(self.0 & !other.0)
    }

    /// As written in the configuration, such as `ctrl+alt`.
    pub fn name(self) -> String {
        let names = [(Mods::CTRL, "ctrl"), (Mods::ALT, "alt"), (Mods::SHIFT, "shift"), (Mods::CMD, "cmd")];
        names.iter().filter(|(m, _)| self.contains(*m)).map(|(_, n)| *n).collect::<Vec<_>>().join("+")
    }

    /// As macOS shows them in menus, such as `⌃⌥`.
    pub fn symbols(self) -> String {
        let symbols = [(Mods::CTRL, '⌃'), (Mods::ALT, '⌥'), (Mods::SHIFT, '⇧'), (Mods::CMD, '⌘')];
        symbols.iter().filter(|(m, _)| self.contains(*m)).map(|(_, s)| *s).collect()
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

    /// The chord for a key press. None for keys the configuration has no name for, such as those of the keypad.
    pub fn pressed(mods: Mods, code: u16, layout: &HashMap<char, u16>) -> Option<Chord> {
        let key = if NAMED.iter().any(|(_, c)| *c == code) { Key::Code(code) } else { Key::Char(typed(code, layout)?) };
        Some(Chord { mods, key })
    }

    /// As written in the configuration, with `Mod` where it applies.
    pub fn name(self, mod_key: Mods) -> String {
        let mut parts = Vec::new();
        let mut rest = self.mods;
        if mod_key != Mods::default() && rest.contains(mod_key) {
            parts.push("Mod".to_string());
            rest = rest.without(mod_key);
        }
        for (m, name) in [(Mods::CTRL, "Ctrl"), (Mods::ALT, "Alt"), (Mods::CMD, "Cmd"), (Mods::SHIFT, "Shift")] {
            if rest.contains(m) {
                parts.push(name.into());
            }
        }
        parts.push(self.key.name());
        parts.join("+")
    }

    /// As macOS shows shortcuts in menus, with what the key types on the active keyboard layout.
    pub fn symbols(self, layout: &HashMap<char, u16>) -> String {
        self.mods.symbols() + &self.key.label(layout)
    }

    /// Whether this can be a shortcut without getting in the way of typing.
    pub fn usable(self) -> bool {
        let is_function = |name: &str| name.strip_prefix('f').is_some_and(|n| n.parse::<u8>().is_ok());
        let function = matches!(self.key, Key::Code(code) if NAMED.iter().any(|(n, c)| *c == code && is_function(n)));
        function || [Mods::CTRL, Mods::ALT, Mods::CMD].iter().any(|m| self.mods.contains(*m))
    }
}

/// What the key at `code` types.
fn typed(code: u16, layout: &HashMap<char, u16>) -> Option<char> {
    let own = layout.iter().find(|(_, c)| **c == code).map(|(c, _)| *c);
    own.or_else(|| US_LAYOUT.iter().find(|(_, c)| *c == code).map(|(c, _)| *c))
}

/// Capitalizes letters, except those such as ß that become two.
fn capital(c: char) -> char {
    let mut upper = c.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(u), None) => u,
        _ => c,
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

    fn name(self) -> String {
        let title = |name: &str| name.split('_').map(capitalized).collect::<Vec<_>>().join("_");
        match self {
            Key::Char(c) => match SYMBOLS.iter().find(|(_, s)| *s == c) {
                Some((name, _)) => title(name),
                None => capital(c).to_string(),
            },
            Key::Code(code) => NAMED.iter().find(|(_, c)| *c == code).map(|(n, _)| title(n)).unwrap_or_default(),
            Key::WheelUp => "WheelUp".into(),
            Key::WheelDown => "WheelDown".into(),
            Key::WheelLeft => "WheelLeft".into(),
            Key::WheelRight => "WheelRight".into(),
        }
    }

    fn label(self, layout: &HashMap<char, u16>) -> String {
        let label = match self {
            // A character the layout lacks stands for the position it has on a US keyboard.
            Key::Char(c) => {
                return capital(self.code(layout).and_then(|code| typed(code, layout)).unwrap_or(c)).to_string();
            }
            Key::WheelUp => " Scroll Up",
            Key::WheelDown => " Scroll Down",
            Key::WheelLeft => " Scroll Left",
            Key::WheelRight => " Scroll Right",
            Key::Code(36) => "↩",
            Key::Code(76) => "⌤",
            Key::Code(48) => "⇥",
            Key::Code(49) => " Space",
            Key::Code(51) => "⌫",
            Key::Code(53) => "⎋",
            Key::Code(117) => "⌦",
            Key::Code(123) => "←",
            Key::Code(124) => "→",
            Key::Code(125) => "↓",
            Key::Code(126) => "↑",
            Key::Code(115) => "↖",
            Key::Code(119) => "↘",
            Key::Code(116) => "⇞",
            Key::Code(121) => "⇟",
            Key::Code(_) => return self.name(),
        };
        label.to_string()
    }
}

fn capitalized(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map(|c| c.to_ascii_uppercase().to_string() + chars.as_str()).unwrap_or_default()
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

    #[test]
    fn names_read_back_as_the_same_chord() {
        let m = Mods::CTRL.with(Mods::ALT);
        let keys = NAMED.iter().map(|(_, code)| Key::Code(*code));
        let keys = keys.chain(US_LAYOUT.iter().map(|(c, _)| Key::Char(*c)));
        let others = [Key::Char('+'), Key::Char('ß'), Key::Char('ü'), Key::WheelUp, Key::WheelRight];
        for key in keys.chain(others) {
            for mods in (0..16).map(Mods) {
                let chord = Chord { mods, key };
                assert_eq!(Chord::parse(&chord.name(m), m), Ok(chord), "{}", chord.name(m));
            }
        }
        assert_eq!(Chord { mods: Mods(15), key: Key::Code(116) }.name(m), "Mod+Cmd+Shift+Page_Up");
        assert_eq!(Mods::parse(&m.name()), Ok(m));
    }

    #[test]
    fn shows_what_the_key_types() {
        let german = HashMap::from([('z', 16), ('y', 6), ('´', 24), ('ß', 27)]);
        let show = |t| Chord::parse(t, Mods::ALT).unwrap().symbols(&german);
        assert_eq!(show("Mod+Shift+Left"), "⌥⇧←");
        assert_eq!(show("Mod+Z"), "⌥Z");
        assert_eq!(show("Mod+Equal"), "⌥´");
        assert_eq!(Chord::pressed(Mods::CMD, 27, &german).unwrap().name(Mods::ALT), "Cmd+ß");
        assert_eq!(Chord::pressed(Mods::CMD, 36, &german).unwrap().name(Mods::ALT), "Cmd+Return");
        assert_eq!(Chord::pressed(Mods::CMD, 83, &german), None);
    }

    #[test]
    fn plain_keys_are_for_typing() {
        let usable = |t| Chord::parse(t, Mods::ALT).unwrap().usable();
        assert!(usable("Mod+X") && usable("F1") && usable("F12") && usable("Shift+F20"));
        assert!(!usable("X") && !usable("Shift+X") && !usable("Return") && !usable("Shift+Left"));
    }
}
