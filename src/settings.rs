//! What the settings window shows, and how its changes get into `config.toml`.
//!
//! The file stays the user's: changes replace only the text of what changed, so comments, order and formatting survive.

use crate::action::{ACTIONS, Action, describe};
use crate::config::{Config, EXAMPLE};
use crate::strip::{CenterFocused, MAX_FRACTION, MIN_FRACTION};
use std::borrow::Cow;
use std::io::ErrorKind;
use std::ops::Range;
use toml::Spanned;
use toml::de::{DeTable, DeValue};

// ---- Settings ---------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Flag(bool),
    Number(f64),
    Numbers(Vec<f64>),
    Text(Cow<'static, str>),
}

impl Value {
    fn toml(&self) -> String {
        match self {
            Value::Flag(b) => b.to_string(),
            // Prints whole numbers without a point, which some settings require and all accept.
            Value::Number(n) => n.to_string(),
            Value::Numbers(all) => format!("[{}]", all.iter().map(f64::to_string).collect::<Vec<_>>().join(", ")),
            Value::Text(t) => quoted(t),
        }
    }
}

fn quoted(text: &str) -> String {
    toml::Value::String(text.into()).to_string()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    General,
    Layout,
    Trackpad,
}

pub enum Kind {
    Flag,
    /// Numbers, with the step their arrows take and how far.
    Points(f64, Range<f64>),
    Factor(f64, Range<f64>),
    Milliseconds(f64, Range<f64>),
    /// Stored as a fraction.
    Percent,
    Percents,
    Choice(&'static [(&'static str, Value)]),
}

pub struct Setting {
    pub pane: Pane,
    pub path: &'static [&'static str],
    pub label: &'static str,
    pub note: &'static str,
    pub kind: Kind,
    pub get: fn(&Config) -> Value,
}

const fn text(t: &'static str) -> Value {
    Value::Text(Cow::Borrowed(t))
}

/// Everything with a single value. Shortcuts and window rules have lists of their own.
pub static SETTINGS: &[Setting] = &[
    Setting {
        pane: Pane::General,
        path: &["animation", "enabled"],
        label: "Animate window movement",
        note: "",
        kind: Kind::Flag,
        get: |c| Value::Flag(c.animate),
    },
    Setting {
        pane: Pane::General,
        path: &["animation", "curve"],
        label: "Movement",
        note: "",
        kind: Kind::Choice(&[
            ("Spring, relaxed", text("spring:1,400")),
            ("Spring (default)", text("spring:1,900")),
            ("Spring, quick", text("spring:1,2000")),
            ("Slow down at the end", text("easeout")),
            ("Speed up, then slow down", text("easeinout")),
            ("Constant speed", text("linear")),
        ]),
        get: |c| Value::Text(c.curve.to_string().into()),
    },
    Setting {
        pane: Pane::General,
        path: &["animation", "duration_ms"],
        label: "Duration",
        note: "A spring sets its own duration.",
        kind: Kind::Milliseconds(50.0, 0.0..5000.0),
        get: |c| Value::Number((c.duration * 1000.0).round()),
    },
    Setting {
        pane: Pane::Layout,
        path: &["layout", "gap"],
        label: "Gap between windows",
        note: "",
        kind: Kind::Points(1.0, 0.0..200.0),
        get: |c| Value::Number(c.gap),
    },
    Setting {
        pane: Pane::Layout,
        path: &["layout", "scrolling", "default_extent_fraction"],
        label: "Width of new windows",
        note: "Part of the display’s width.",
        kind: Kind::Percent,
        get: |c| Value::Number(c.default_fraction),
    },
    Setting {
        pane: Pane::Layout,
        path: &["layout", "extent_presets"],
        label: "Width steps",
        note: "What the shortcuts for cycling the width and height step through, separated by spaces.",
        kind: Kind::Percents,
        get: |c| Value::Numbers(c.presets.clone()),
    },
    Setting {
        pane: Pane::Layout,
        path: &["layout", "scrolling", "center_focused"],
        label: "Center the focused window",
        note: "",
        kind: Kind::Choice(&[
            ("Never", text("never")),
            ("When it and the previous one do not fit", text("on_overflow")),
            ("Always", text("always")),
        ]),
        get: |c| {
            text(match c.center_focused {
                CenterFocused::Never => "never",
                CenterFocused::OnOverflow => "on_overflow",
                CenterFocused::Always => "always",
            })
        },
    },
    Setting {
        pane: Pane::Layout,
        path: &["layout", "scrolling", "center_underfull_strip"],
        label: "Center windows that do not fill the display",
        note: "",
        kind: Kind::Flag,
        get: |c| Value::Flag(c.center_underfull),
    },
    Setting {
        pane: Pane::Layout,
        path: &["layout", "scrolling", "scroll_step"],
        label: "Scroll step",
        note: "How far the shortcuts for scrolling the strip move it.",
        kind: Kind::Points(10.0, 1.0..1000.0),
        get: |c| Value::Number(c.scroll_step),
    },
    Setting {
        pane: Pane::Layout,
        path: &["layout", "offscreen_sliver"],
        label: "Visible edge of hidden windows",
        note: "macOS does not let windows leave the display entirely.",
        kind: Kind::Points(1.0, 1.0..50.0),
        get: |c| Value::Number(c.sliver),
    },
    Setting {
        pane: Pane::Layout,
        path: &["layout", "struts", "top"],
        label: "Keep free at the top",
        note: "",
        kind: Kind::Points(1.0, 0.0..2000.0),
        get: |c| Value::Number(c.struts.top),
    },
    Setting {
        pane: Pane::Layout,
        path: &["layout", "struts", "bottom"],
        label: "At the bottom",
        note: "",
        kind: Kind::Points(1.0, 0.0..2000.0),
        get: |c| Value::Number(c.struts.bottom),
    },
    Setting {
        pane: Pane::Layout,
        path: &["layout", "struts", "left"],
        label: "On the left",
        note: "",
        kind: Kind::Points(1.0, 0.0..2000.0),
        get: |c| Value::Number(c.struts.left),
    },
    Setting {
        pane: Pane::Layout,
        path: &["layout", "struts", "right"],
        label: "On the right",
        note: "",
        kind: Kind::Points(1.0, 0.0..2000.0),
        get: |c| Value::Number(c.struts.right),
    },
    Setting {
        pane: Pane::Trackpad,
        path: &["input", "touchpad", "swipe_fingers"],
        label: "Swipe with",
        note: "Sideways scrolls the strip, up and down switches workspaces. Set the macOS swipes under System Settings > \
               Trackpad > More Gestures to a different number of fingers.",
        kind: Kind::Choice(&[
            ("Three fingers", Value::Number(3.0)),
            ("Four fingers", Value::Number(4.0)),
            ("Off", Value::Number(0.0)),
        ]),
        get: |c| Value::Number(c.gestures.fingers as f64),
    },
    Setting {
        pane: Pane::Trackpad,
        path: &["input", "touchpad", "mod_scroll"],
        label: "Scroll with two fingers while holding the Mod keys",
        note: "Does the same as the swipe. Choose the Mod keys under Shortcuts.",
        kind: Kind::Flag,
        get: |c| Value::Flag(c.gestures.mod_scroll),
    },
    Setting {
        pane: Pane::Trackpad,
        path: &["input", "touchpad", "natural_scroll"],
        label: "Natural scrolling: windows follow the fingers",
        note: "",
        kind: Kind::Flag,
        get: |c| Value::Flag(c.gestures.natural),
    },
    Setting {
        pane: Pane::Trackpad,
        path: &["input", "touchpad", "sensitivity"],
        label: "Sensitivity",
        note: "1 is normal, 2 moves twice as far.",
        kind: Kind::Factor(0.1, 0.1..10.0),
        get: |c| Value::Number(c.gestures.sensitivity),
    },
];

/// A fraction as the user sees it, such as 33.3 for 0.333.
pub fn percent(fraction: f64) -> f64 {
    (fraction * 1000.0).round() / 10.0
}

fn fraction(text: &str) -> Result<f64, String> {
    let fraction = (number(text)? * 100.0).round() / 10000.0;
    if (MIN_FRACTION..=MAX_FRACTION).contains(&fraction) {
        return Ok(fraction);
    }
    Err(format!("Use {}% to {}%.", percent(MIN_FRACTION), percent(MAX_FRACTION)))
}

/// Reads a number as typed, with a point or a comma.
fn number(text: &str) -> Result<f64, String> {
    let text = text.trim().trim_end_matches('%').trim_end();
    let parsed = text.replace(',', ".").parse::<f64>().ok().filter(|n| n.is_finite());
    parsed.ok_or_else(|| format!("“{text}” is not a number."))
}

impl Kind {
    pub fn unit(&self) -> &'static str {
        match self {
            Kind::Points(..) => "points",
            Kind::Milliseconds(..) => "ms",
            Kind::Percent | Kind::Percents => "%",
            _ => "",
        }
    }

    /// What one click on the arrows changes and how far they go, as shown.
    pub fn step(&self) -> Option<(f64, Range<f64>)> {
        match self {
            Kind::Points(step, range) | Kind::Factor(step, range) | Kind::Milliseconds(step, range) => {
                Some((*step, range.clone()))
            }
            Kind::Percent => Some((5.0, percent(MIN_FRACTION)..percent(MAX_FRACTION))),
            _ => None,
        }
    }

    /// The text for a field.
    pub fn show(&self, value: &Value) -> String {
        match (self, value) {
            (Kind::Percent, Value::Number(n)) => percent(*n).to_string(),
            (_, Value::Number(n)) => n.to_string(),
            (_, Value::Numbers(all)) => all.iter().map(|n| percent(*n).to_string()).collect::<Vec<_>>().join("  "),
            (_, Value::Text(t)) => t.to_string(),
            (_, Value::Flag(b)) => b.to_string(),
        }
    }

    /// The value of a field's text.
    pub fn read(&self, text: &str) -> Result<Value, String> {
        match self {
            Kind::Percent => Ok(Value::Number(fraction(text)?)),
            Kind::Percents => {
                let words = text.split(|c: char| c.is_whitespace() || c == ';').map(|w| w.trim_end_matches(','));
                let numbers = words.filter(|w| !w.is_empty() && *w != "%").map(fraction);
                Ok(Value::Numbers(numbers.collect::<Result<_, _>>()?))
            }
            _ => Ok(Value::Number(number(text)?)),
        }
    }
}

// ---- Shortcuts --------------------------------------------------------------------------------------------------------

/// A line of the `[keybinds]` table.
#[derive(Clone, Debug, PartialEq)]
pub struct Keybind {
    pub keys: String,
    pub action: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Group(&'static str),
    /// An action and one of its shortcuts, if it has any.
    Shortcut {
        title: String,
        action: String,
        keys: Option<String>,
    },
}

const GROUPS: [&str; 7] =
    ["Focus", "Move and stack", "Size and state", "Workspaces", "Displays", "Applications and commands", "Belinda"];

fn group(name: &str) -> &'static str {
    let has = |part| name.contains(part);
    GROUPS[match name {
        "spawn" => 5,
        "settings-open" | "config-reload" | "session-quit" => 6,
        _ if has("output") => 4,
        _ if has("workspace") => 3,
        _ if has("focus") || has("scroll") => 0,
        _ if has("extent") || has("toggle") || has("close") || has("center") => 2,
        _ => 1,
    }]
}

/// Every action worth a shortcut with the ones it has, by group.
pub fn shortcuts(binds: &[Keybind]) -> Vec<Row> {
    let mut rows = Vec::new();
    for title in GROUPS {
        rows.push(Row::Group(title));
        for (name, form, _) in ACTIONS.iter().filter(|(name, ..)| group(name) == title) {
            let mut wanted: Vec<String> = match (*name, *form) {
                (_, "") => vec![name.to_string()],
                ("workspace-switch" | "window-move-to-workspace", _) => {
                    (1..=9).map(|n| format!("{name} --index {n}")).collect()
                }
                (_, "<delta>") => ["-0.05", "+0.05"].iter().map(|by| format!("{name} {by}")).collect(),
                // Without a fixed set of arguments, only those in use.
                _ => Vec::new(),
            };
            let same = |a: &str, b: &str| Action::parse(a) == Action::parse(b);
            for bind in binds.iter().filter(|b| b.action.split_whitespace().next() == Some(name)) {
                if !wanted.iter().any(|w| same(w, &bind.action)) {
                    wanted.push(bind.action.clone());
                }
            }
            for action in wanted {
                let keys: Vec<_> = binds.iter().filter(|b| same(&b.action, &action)).map(|b| b.keys.clone()).collect();
                let row = |keys| Row::Shortcut { title: describe(&action), action: action.clone(), keys };
                if keys.is_empty() {
                    rows.push(row(None));
                }
                rows.extend(keys.into_iter().map(|k| row(Some(k))));
            }
        }
        if rows.last() == Some(&Row::Group(title)) {
            rows.pop();
        }
    }
    rows
}

/// Whether holding the keys down should run the action again and again.
fn repeats(action: &str) -> bool {
    let name = action.split_whitespace().next().unwrap_or_default();
    let once = ["spawn", "window-close", "window-focus-last", "window-focus-switch-floating"];
    !(once.contains(&name) || name.contains("toggle") || group(name) == "Belinda")
}

/// The action that opens an application.
pub fn open_app(name: &str) -> String {
    format!("spawn open -a '{}'", name.replace('\'', r"'\''"))
}

// ---- Window rules -----------------------------------------------------------------------------------------------------

/// A pattern that matches exactly this bundle identifier.
pub fn exactly(app_id: &str) -> String {
    let escaped: String =
        app_id.chars().map(|c| if c == '.' { "[.]".into() } else { regex::escape(&c.to_string()) }).collect();
    format!("^{}$", escaped.replace(r"\-", "-"))
}

/// The texts a pattern matches, if it is a plain list of them such as `^com[.]apple[.](mail|Notes)$`.
pub fn exact(pattern: &str) -> Option<Vec<String>> {
    let inner = pattern.strip_prefix('^')?.strip_suffix('$')?;
    let (before, choices, after) = match inner.split_once('(') {
        Some((before, rest)) => {
            let (choices, after) = rest.split_once(')')?;
            (before, choices, after)
        }
        None => (inner, "", ""),
    };
    let plain = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ');
    let text = |choice: &str| {
        let text = format!("{before}{choice}{after}").replace("[.]", ".").replace(r"\.", ".").replace(r"\-", "-");
        // An unescaped point would match any character, but nobody means that.
        text.chars().all(plain).then_some(text)
    };
    choices.split('|').map(text).collect()
}

// ---- The file ---------------------------------------------------------------------------------------------------------

const BY_HAND: &str =
    "The configuration file is written in a way that this window cannot change. Edit the file instead.";

type Tables<'a, 'i> = &'a DeTable<'i>;

/// The text of a configuration file.
#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    text: String,
}

fn child<'a, 'i>(table: Tables<'a, 'i>, name: &str) -> Option<&'a Spanned<DeValue<'i>>> {
    table.iter().find(|(k, _)| k.get_ref() == name).map(|(_, v)| v)
}

/// The end of the line that `at` is on, including the line break.
fn line_end(text: &str, at: usize) -> usize {
    text[at..].find('\n').map_or(text.len(), |n| at + n + 1)
}

fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |n| n + 1)
}

/// Where a new line for the table with this header goes: after its last own entry, or else its header.
fn insertion(text: &str, header: Range<usize>, table: Tables) -> usize {
    let own = table.values().filter(|v| !v.get_ref().is_table() || text[v.span()].starts_with('{'));
    line_end(text, own.map(|v| v.span().end).max().unwrap_or(header.end))
}

impl Document {
    pub fn new(text: impl Into<String>) -> Document {
        Document { text: text.into() }
    }

    /// The user's file, or the default one when there is none.
    pub fn load() -> Result<Document, String> {
        let path = Config::path();
        match std::fs::read_to_string(&path) {
            Ok(text) => Ok(Document { text }),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Document::new(EXAMPLE)),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    /// Writes the user's file in one step, so that nobody reads half of it.
    pub fn save(&self) -> Result<(), String> {
        let path = Config::path();
        // Follow a link, as people keep the file with their other dotfiles, instead of replacing it.
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        let write = || {
            std::fs::create_dir_all(path.parent().unwrap_or(&path))?;
            let new = path.with_extension("toml.new");
            std::fs::write(&new, &self.text)?;
            if let Ok(old) = std::fs::metadata(&path) {
                std::fs::set_permissions(&new, old.permissions())?;
            }
            std::fs::rename(&new, &path)
        };
        write().map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn config(&self) -> Result<Config, String> {
        Config::parse(&self.text)
    }

    fn read<T>(&self, f: impl FnOnce(Tables) -> Result<T, String>) -> Result<T, String> {
        f(DeTable::parse(&self.text).map_err(|e| e.to_string())?.get_ref())
    }

    fn insert_line(&mut self, at: usize, line: &str) {
        let missing = if at > 0 && !self.text[..at].ends_with('\n') { "\n" } else { "" };
        self.text.insert_str(at, &format!("{missing}{line}\n"));
    }

    fn append_section(&mut self, section: &str) {
        let kept = self.text.trim_end().len();
        self.text.truncate(kept);
        if kept > 0 {
            self.text += "\n\n";
        }
        self.text += section.trim_end();
        self.text.push('\n');
    }

    /// Changes a setting, adding it if it is not in the file yet.
    pub fn set(&mut self, path: &[&str], value: &Value) -> Result<(), String> {
        enum Place {
            Value(Range<usize>),
            Line(usize),
            Section,
        }
        let (name, tables) = path.split_last().ok_or(BY_HAND)?;
        let header = format!("[{}]", tables.join("."));
        let place = self.read(|root| {
            let mut table = root;
            let mut span = 0..0;
            for name in tables {
                let Some(next) = child(table, name) else {
                    // A dotted or inline parent cannot be extended by a section of its own.
                    return Ok(Place::Section);
                };
                table = next.get_ref().as_table().ok_or(BY_HAND)?;
                span = next.span();
            }
            if let Some(value) = child(table, name) {
                return Ok(Place::Value(value.span()));
            }
            let written: String = self.text[span.clone()].split_whitespace().collect();
            // Otherwise it only exists because of a table inside it.
            Ok(if written == header { Place::Line(insertion(&self.text, span, table)) } else { Place::Section })
        })?;
        let line = format!("{name} = {}", value.toml());
        let before = self.text.clone();
        match place {
            Place::Value(span) => self.text.replace_range(span, &value.toml()),
            Place::Line(at) => self.insert_line(at, &line),
            Place::Section => self.append_section(&format!("{header}\n{line}")),
        }
        if self.read(|_| Ok(())).is_err() {
            self.text = before;
            return Err(BY_HAND.into());
        }
        Ok(())
    }

    // ---- Shortcuts ----

    /// The shortcuts in the order they are written. Without any in the file, the built-in ones apply.
    pub fn keybinds(&self) -> Result<Vec<Keybind>, String> {
        let found = self.read(|root| {
            let Some(table) = child(root, "keybinds").and_then(|t| t.get_ref().as_table()) else { return Ok(None) };
            let mut binds = Vec::new();
            for (keys, bind) in table {
                let value = bind.get_ref();
                let action = value.as_str().or_else(|| child(value.as_table()?, "action")?.get_ref().as_str());
                let bind = Keybind { keys: keys.get_ref().to_string(), action: action.ok_or(BY_HAND)?.to_string() };
                binds.push((keys.span().start, bind));
            }
            binds.sort_by_key(|(at, _)| *at);
            Ok(Some(binds.into_iter().map(|(_, b)| b).collect()))
        })?;
        match found {
            Some(binds) => Ok(binds),
            None => Document::new(EXAMPLE).keybinds(),
        }
    }

    /// The text of the `[keybinds]` section, from its header to its last entry.
    fn keybind_section(&self) -> Result<Option<Range<usize>>, String> {
        self.read(|root| {
            let Some(section) = child(root, "keybinds") else { return Ok(None) };
            let table = section.get_ref().as_table().ok_or(BY_HAND)?;
            let header: String = self.text[section.span()].split_whitespace().collect();
            if header != "[keybinds]" {
                return Err(BY_HAND.into());
            }
            Ok(Some(section.span().start..insertion(&self.text, section.span(), table)))
        })
    }

    /// Brings back the built-in shortcuts.
    pub fn reset_keybinds(&mut self) -> Result<(), String> {
        let example = Document::new(EXAMPLE);
        let built_in = &EXAMPLE[example.keybind_section()?.ok_or(BY_HAND)?];
        match self.keybind_section()? {
            Some(old) => self.text.replace_range(old, built_in),
            None => self.append_section(built_in),
        }
        Ok(())
    }

    pub fn unbind(&mut self, keys: &str) -> Result<(), String> {
        if self.keybind_section()?.is_none() {
            self.reset_keybinds()?;
        }
        let (key, value) = self.keybind_spans(keys)?;
        self.text.replace_range(line_start(&self.text, key.start)..line_end(&self.text, value.end), "");
        Ok(())
    }

    fn keybind_spans(&self, keys: &str) -> Result<(Range<usize>, Range<usize>), String> {
        self.read(|root| {
            let table = child(root, "keybinds").and_then(|t| t.get_ref().as_table()).ok_or(BY_HAND)?;
            let entry = table.iter().find(|(k, _)| k.get_ref() == keys);
            entry.map(|(k, v)| (k.span(), v.span())).ok_or_else(|| BY_HAND.into())
        })
    }

    /// Gives an action a shortcut, in place of `old` if there is one.
    pub fn bind(&mut self, old: Option<&str>, keys: &str, action: &str) -> Result<(), String> {
        if self.keybind_section()?.is_none() {
            self.reset_keybinds()?;
        }
        if let Some(old) = old {
            let (key, _) = self.keybind_spans(old)?;
            self.text.replace_range(key, &quoted(keys));
            return Ok(());
        }
        let value =
            if repeats(action) { quoted(action) } else { format!("{{ action = {}, repeat = false }}", quoted(action)) };
        let at = self.keybind_section()?.ok_or(BY_HAND)?.end;
        self.insert_line(at, &format!("{} = {value}", quoted(keys)));
        Ok(())
    }

    // ---- Window rules ----

    pub fn add_rule(&mut self, app_id: &str, key: &str, value: &Value) {
        let pattern = quoted(&exactly(app_id));
        self.append_section(&format!("[[window_rule]]\nmatch.app_id = {pattern}\n{key} = {}", value.toml()));
    }

    /// Changes one key of a rule, or takes it out.
    pub fn set_rule(&mut self, index: usize, key: &str, value: Option<&Value>) -> Result<(), String> {
        let (existing, end) = self.read(|root| {
            let rule = rule(root, index)?;
            let table = rule.get_ref().as_table().ok_or(BY_HAND)?;
            if !self.text[rule.span()].starts_with("[[") {
                return Err(BY_HAND.into());
            }
            let entry = table.iter().find(|(k, _)| k.get_ref() == key).map(|(k, v)| k.span().start..v.span().end);
            // After the dotted `match` keys too, unless they have a section of their own.
            let mut end = insertion(&self.text, rule.span(), table);
            if let Some(matches) = child(table, "match").filter(|m| !self.text[m.span()].starts_with('[')) {
                let table = matches.get_ref().as_table().ok_or(BY_HAND)?;
                end = end.max(insertion(&self.text, matches.span(), table));
            }
            Ok((entry, end))
        })?;
        match (existing, value) {
            (Some(entry), Some(value)) => self.text.replace_range(entry, &format!("{key} = {}", value.toml())),
            (Some(entry), None) => {
                self.text.replace_range(line_start(&self.text, entry.start)..line_end(&self.text, entry.end), "");
            }
            (None, Some(value)) => self.insert_line(end, &format!("{key} = {}", value.toml())),
            (None, None) => {}
        }
        Ok(())
    }

    pub fn remove_rule(&mut self, index: usize) -> Result<(), String> {
        fn end(value: &Spanned<DeValue>) -> usize {
            let inner = value.get_ref().as_table().into_iter().flat_map(|t| t.values()).map(end).max();
            inner.unwrap_or(0).max(value.span().end)
        }
        let span = self.read(|root| {
            let rule = rule(root, index)?;
            if !self.text[rule.span()].starts_with("[[") {
                return Err(BY_HAND.into());
            }
            Ok(line_start(&self.text, rule.span().start)..line_end(&self.text, end(rule)))
        })?;
        self.text.replace_range(span, "");
        Ok(())
    }
}

fn rule<'a, 'i>(root: Tables<'a, 'i>, index: usize) -> Result<&'a Spanned<DeValue<'i>>, String> {
    let rules = child(root, "window_rule").and_then(|r| r.get_ref().as_array());
    rules.and_then(|r| r.get(index)).ok_or_else(|| BY_HAND.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines_changed(before: &str, after: &str) -> usize {
        let (before, after): (Vec<_>, Vec<_>) = (before.lines().collect(), after.lines().collect());
        assert_eq!(before.len(), after.len());
        before.iter().zip(&after).filter(|(a, b)| a != b).count()
    }

    #[test]
    fn every_setting_is_read_from_where_it_is_written() {
        for setting in SETTINGS {
            let default = (setting.get)(&Config::default());
            let others: Vec<Value> = match (&setting.kind, &default) {
                (Kind::Choice(choices), _) => {
                    assert!(choices.iter().any(|(_, v)| *v == default), "{:?}", setting.path);
                    choices.iter().map(|(_, v)| v.clone()).collect()
                }
                (_, Value::Flag(b)) => vec![Value::Flag(!b)],
                (_, Value::Number(n)) => vec![Value::Number(n + 1.0), Value::Number(n + 2.0)],
                (_, Value::Numbers(_)) => vec![Value::Numbers(vec![0.25, 1.0])],
                (_, Value::Text(_)) => unreachable!(),
            };
            for other in others {
                for start in [EXAMPLE, "", "# mine\n[layout.scrolling]\nscroll_step = 50 # far\n"] {
                    let mut document = Document::new(start);
                    document.set(setting.path, &other).unwrap();
                    let config = document.config().unwrap_or_else(|e| panic!("{e}\n{}", document.text()));
                    assert_eq!((setting.get)(&config), other, "{:?} in\n{}", setting.path, document.text());
                }
            }
            let mut document = Document::new(EXAMPLE);
            document.set(setting.path, &default).unwrap();
            assert!(lines_changed(EXAMPLE, document.text()) <= 1, "{:?}", setting.path);
        }
    }

    #[test]
    fn fields_accept_what_they_show() {
        for setting in SETTINGS.iter().filter(|s| s.kind.step().is_some() || matches!(s.kind, Kind::Percents)) {
            let value = (setting.get)(&Config::default());
            assert_eq!(setting.kind.read(&setting.kind.show(&value)), Ok(value));
        }
        assert_eq!(Kind::Percents.read("33,3; 50, 66.7 %"), Ok(Value::Numbers(vec![0.333, 0.5, 0.667])));
        assert_eq!(Kind::Factor(0.1, 0.0..9.0).read(" 1,5 "), Ok(Value::Number(1.5)));
        assert!(Kind::Percent.read("half").is_err());
    }

    #[test]
    fn keeps_comments_and_trailing_text() {
        let mut document = Document::new("# mine\n[layout]\ngap = 8 # small\n# done");
        document.set(&["layout", "gap"], &Value::Number(12.0)).unwrap();
        document.set(&["layout", "offscreen_sliver"], &Value::Number(3.0)).unwrap();
        assert_eq!(document.text(), "# mine\n[layout]\ngap = 12 # small\noffscreen_sliver = 3\n# done");
    }

    #[test]
    fn refuses_what_it_cannot_change() {
        for (text, path) in [
            ("layout = { gap = 3 }", ["layout", "offscreen_sliver"].as_slice()),
            ("[input]\ntouchpad.mod_scroll = true", &["input", "touchpad", "swipe_fingers"]),
        ] {
            let mut document = Document::new(text);
            assert_eq!(document.set(path, &Value::Number(3.0)), Err(BY_HAND.into()));
            assert_eq!(document.text(), text);
        }
        assert!(Document::new("keybinds = {}").bind(None, "Mod+X", "window-close").is_err());
    }

    #[test]
    fn changes_shortcuts_in_place() {
        let start = "[keybinds]\n# close\n\"Mod+Q\" = { action = \"window-close\", repeat = false } # bye\n\
                     # \"Mod+D\" = \"workspace-next\"\n\"Mod+F\" = \"window-toggle-maximize\"\n\n[layout]\ngap = 1\n";
        let mut document = Document::new(start);
        document.bind(Some("Mod+Q"), "Mod+W", "window-close").unwrap();
        assert_eq!(document.text(), start.replace("Mod+Q", "Mod+W"));
        document.unbind("Mod+F").unwrap();
        document.bind(None, "Mod+S", "spawn open -a 'Safari'").unwrap();
        document.bind(None, "Mod+Left", "window-focus-left").unwrap();
        let added = "\"Mod+S\" = { action = \"spawn open -a 'Safari'\", repeat = false }\n\
                     \"Mod+Left\" = \"window-focus-left\"\n";
        let without = start.replace("Mod+Q", "Mod+W").replace("\"Mod+F\" = \"window-toggle-maximize\"\n", "");
        assert_eq!(document.text(), without.replacen("# bye\n", &format!("# bye\n{added}"), 1));
        assert_eq!(document.config().unwrap().binds.len(), 3);
        document.reset_keybinds().unwrap();
        assert_eq!(document.config().unwrap().binds, Config::default().binds);
        assert!(document.text().ends_with("[layout]\ngap = 1\n"));
    }

    #[test]
    fn the_first_change_keeps_the_built_in_shortcuts() {
        let mut document = Document::new("[layout]\ngap = 1");
        document.unbind("Mod+Q").unwrap();
        let config = document.config().unwrap();
        assert_eq!((config.gap, config.binds.len()), (1.0, Config::default().binds.len() - 1));
    }

    #[test]
    fn the_last_shortcut_can_go() {
        let mut document = Document::new("[keybinds]\n\"Mod+Q\" = \"window-close\"");
        document.unbind("Mod+Q").unwrap();
        assert!(document.config().unwrap().binds.is_empty());
        document.bind(None, "Mod+Q", "window-close").unwrap();
        assert_eq!(document.config().unwrap().binds.len(), 1);
    }

    #[test]
    fn lists_every_shortcut_once() {
        let binds = Document::new(EXAMPLE).keybinds().unwrap();
        let rows = shortcuts(&binds);
        let bound = rows.iter().filter(|r| matches!(r, Row::Shortcut { keys: Some(_), .. })).count();
        assert_eq!(bound, binds.len());
        assert!(
            rows.iter().any(|r| matches!(r, Row::Shortcut { action, keys: None, .. } if action == "settings-open"))
        );
        assert!(rows.contains(&Row::Shortcut {
            title: "Open Terminal".into(),
            action: "spawn open -a Terminal".into(),
            keys: Some("Mod+Return".into())
        }));
        // What the window adds behaves like what comes with Belinda.
        for (_, bind) in &Config::default().binds {
            let text = binds.iter().find(|b| Action::parse(&b.action).unwrap() == bind.action).unwrap();
            assert_eq!(repeats(&text.action), bind.repeat, "{}", text.action);
        }
    }

    #[test]
    fn edits_rules() {
        let mut document = Document::new(EXAMPLE);
        document.add_rule("com.apple.Safari", "default_floating", &Value::Flag(true));
        document.set_rule(2, "default_workspace", Some(&Value::Number(2.0))).unwrap();
        document.set_rule(2, "default_floating", Some(&Value::Flag(false))).unwrap();
        let config = document.config().unwrap();
        let rule = &config.rules[2];
        assert!(rule.matches("com.apple.Safari", "") && !rule.matches("com.apple.Safari2", ""));
        assert_eq!((rule.floating, rule.workspace), (Some(false), Some(2)));
        document.set_rule(2, "default_workspace", None).unwrap();
        assert_eq!(document.config().unwrap().rules[2].workspace, None);
        document.remove_rule(0).unwrap();
        document.remove_rule(1).unwrap();
        let config = document.config().unwrap();
        assert_eq!(config.rules.len(), 1);
        assert_eq!(config.rules[0].manage, Some(false));
        assert!(document.text().contains("# default_workspace = 2"));
    }

    #[test]
    fn rules_with_a_match_section() {
        let mut document = Document::new("[[window_rule]]\nmanage = true\n[window_rule.match]\ntitle = \"x\"\n");
        document.set_rule(0, "default_workspace", Some(&Value::Number(3.0))).unwrap();
        assert_eq!(document.config().unwrap().rules[0].workspace, Some(3));
        document.remove_rule(0).unwrap();
        assert_eq!(document.text(), "");
    }

    #[test]
    fn patterns_for_one_application() {
        for app_id in ["com.apple.Safari", "com.google.Chrome-beta", "org.x_y"] {
            assert_eq!(exact(&exactly(app_id)), Some(vec![app_id.to_string()]));
        }
        assert_eq!(exact("^com[.]apple[.](mail|x)$"), Some(vec!["com.apple.mail".into(), "com.apple.x".into()]));
        assert_eq!(exact("^com[.]apple[.].*$"), None);
        assert_eq!(exact("^a|b$"), None);
        assert_eq!(exact("Safari"), None);
    }

    #[test]
    fn quotes_application_names() {
        assert_eq!(open_app("Bob's App"), r"spawn open -a 'Bob'\''s App'");
    }
}
