//! `config.toml`. Keys follow Umbriel's; unknown keys are errors so that typos surface.

use crate::action::Action;
use crate::anim::Curve;
use crate::geometry::Insets;
use crate::keys::{Chord, Mods};
use crate::strip::{CenterFocused, MAX_FRACTION, MIN_FRACTION};
use regex::Regex;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Shipped as the starting configuration, and used when there is no file.
pub const EXAMPLE: &str = include_str!("../config.example.toml");

#[derive(Clone, Debug)]
pub struct Config {
    pub gap: f64,
    pub struts: Insets,
    pub presets: Vec<f64>,
    pub default_fraction: f64,
    pub center_underfull: bool,
    pub center_focused: CenterFocused,
    pub scroll_step: f64,
    pub sliver: f64,
    pub animate: bool,
    pub duration: f64,
    pub curve: Curve,
    pub gestures: Gestures,
    pub mod_key: Mods,
    pub binds: Vec<(Chord, Bind)>,
    pub rules: Vec<Rule>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bind {
    pub action: Action,
    pub repeat: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Gestures {
    /// Fingers of the touchpad swipe; 0 turns it off.
    pub fingers: usize,
    /// Mod plus a two-finger scroll does the same as the swipe.
    pub mod_scroll: bool,
    pub natural: bool,
    pub sensitivity: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Rule {
    app_id: Option<Regex>,
    title: Option<Regex>,
    pub manage: Option<bool>,
    pub floating: Option<bool>,
    pub workspace: Option<usize>,
    pub fraction: Option<f64>,
}

impl Rule {
    /// The patterns for the bundle identifier and the title.
    pub fn patterns(&self) -> (Option<&str>, Option<&str>) {
        (self.app_id.as_ref().map(Regex::as_str), self.title.as_ref().map(Regex::as_str))
    }

    pub fn matches(&self, app_id: &str, title: &str) -> bool {
        self.app_id.as_ref().is_none_or(|r| r.is_match(app_id)) && self.title.as_ref().is_none_or(|r| r.is_match(title))
    }
}

impl Default for Config {
    fn default() -> Self {
        Config::parse(EXAMPLE).expect("the example configuration is valid")
    }
}

// ---- File format ----------------------------------------------------------------------------------------------------

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct File {
    input: InputFile,
    layout: LayoutFile,
    animation: AnimationFile,
    keybinds: Option<BTreeMap<String, BindFile>>,
    window_rule: Vec<RuleFile>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct InputFile {
    r#mod: Option<String>,
    touchpad: TouchpadFile,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, default)]
struct TouchpadFile {
    swipe_fingers: usize,
    mod_scroll: bool,
    natural_scroll: bool,
    sensitivity: f64,
}

impl Default for TouchpadFile {
    fn default() -> Self {
        TouchpadFile { swipe_fingers: 3, mod_scroll: true, natural_scroll: true, sensitivity: 1.0 }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, default)]
struct LayoutFile {
    gap: f64,
    extent_presets: Vec<f64>,
    offscreen_sliver: f64,
    struts: StrutsFile,
    scrolling: ScrollingFile,
}

impl Default for LayoutFile {
    fn default() -> Self {
        LayoutFile {
            gap: 8.0,
            extent_presets: vec![0.333, 0.5, 0.667],
            offscreen_sliver: 5.0,
            struts: StrutsFile::default(),
            scrolling: ScrollingFile::default(),
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct StrutsFile {
    left: f64,
    right: f64,
    top: f64,
    bottom: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, default)]
struct ScrollingFile {
    default_extent_fraction: f64,
    center_underfull_strip: bool,
    center_focused: String,
    scroll_step: f64,
}

impl Default for ScrollingFile {
    fn default() -> Self {
        ScrollingFile {
            default_extent_fraction: 0.5,
            center_underfull_strip: true,
            center_focused: "never".into(),
            scroll_step: 60.0,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, default)]
struct AnimationFile {
    enabled: bool,
    duration_ms: f64,
    curve: String,
}

impl Default for AnimationFile {
    fn default() -> Self {
        AnimationFile { enabled: true, duration_ms: 250.0, curve: "spring:1,900".into() }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum BindFile {
    Short(String),
    Long(LongBind),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LongBind {
    action: String,
    #[serde(default = "yes")]
    repeat: bool,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleFile {
    #[serde(default)]
    r#match: MatchFile,
    manage: Option<bool>,
    default_floating: Option<bool>,
    default_workspace: Option<usize>,
    default_scrolling_extent: Option<f64>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct MatchFile {
    app_id: Option<String>,
    title: Option<String>,
}

fn range(name: &str, value: f64, low: f64, high: f64) -> Result<f64, String> {
    if (low..=high).contains(&value) { Ok(value) } else { Err(format!("{name} must be {low} to {high}, not {value}")) }
}

fn pattern(text: Option<String>) -> Result<Option<Regex>, String> {
    text.map(|t| Regex::new(&t).map_err(|e| format!("window_rule: {e}"))).transpose()
}

fn binds(table: &BTreeMap<String, BindFile>, mod_key: Mods) -> Result<Vec<(Chord, Bind)>, String> {
    let mut out: Vec<(Chord, Bind)> = Vec::new();
    for (keys, bind) in table {
        let (action, repeat) = match bind {
            BindFile::Short(action) => (action, true),
            BindFile::Long(long) => (&long.action, long.repeat),
        };
        let chord = Chord::parse(keys, mod_key).map_err(|e| format!("keybinds: {e}"))?;
        let action = Action::parse(action).map_err(|e| format!("keybinds: \"{keys}\": {e}"))?;
        if out.iter().any(|(c, _)| *c == chord) {
            return Err(format!("keybinds: \"{keys}\" is bound twice"));
        }
        out.push((chord, Bind { action, repeat }));
    }
    Ok(out)
}

impl Config {
    pub fn parse(text: &str) -> Result<Config, String> {
        let file: File = toml::from_str(text).map_err(|e| e.to_string())?;
        let mod_key =
            Mods::parse(file.input.r#mod.as_deref().unwrap_or("ctrl+alt")).map_err(|e| format!("input.mod: {e}"))?;
        // Defining [keybinds] replaces the built-in set.
        let binds = match &file.keybinds {
            Some(table) => binds(table, mod_key)?,
            None => {
                let example: File = toml::from_str(EXAMPLE).map_err(|e| e.to_string())?;
                binds(&example.keybinds.unwrap_or_default(), mod_key)?
            }
        };
        let layout = file.layout;
        let scrolling = &layout.scrolling;
        let center_focused = match scrolling.center_focused.as_str() {
            "never" => CenterFocused::Never,
            "always" => CenterFocused::Always,
            "on_overflow" => CenterFocused::OnOverflow,
            other => {
                return Err(format!(
                    "layout.scrolling.center_focused: use never, always or on_overflow, not `{other}`"
                ));
            }
        };
        if layout.extent_presets.is_empty() {
            return Err("layout.extent_presets must not be empty".into());
        }
        for preset in &layout.extent_presets {
            range("layout.extent_presets", *preset, MIN_FRACTION, MAX_FRACTION)?;
        }
        let strut = |name: &str, v: f64| range(&format!("layout.struts.{name}"), v, -500.0, 2000.0);
        let mut rules = Vec::new();
        for r in file.window_rule {
            if let Some(f) = r.default_scrolling_extent {
                range("window_rule: default_scrolling_extent", f, MIN_FRACTION, MAX_FRACTION)?;
            }
            if r.default_workspace.is_some_and(|w| !(1..=64).contains(&w)) {
                return Err("window_rule: default_workspace must be 1 to 64".into());
            }
            rules.push(Rule {
                app_id: pattern(r.r#match.app_id)?,
                title: pattern(r.r#match.title)?,
                manage: r.manage,
                floating: r.default_floating,
                workspace: r.default_workspace,
                fraction: r.default_scrolling_extent,
            });
        }
        let touchpad = file.input.touchpad;
        if !matches!(touchpad.swipe_fingers, 0 | 3 | 4) {
            return Err("input.touchpad.swipe_fingers must be 3, 4, or 0 to turn swipes off".into());
        }
        Ok(Config {
            gap: range("layout.gap", layout.gap, 0.0, 200.0)?.round(),
            struts: Insets {
                left: strut("left", layout.struts.left)?,
                right: strut("right", layout.struts.right)?,
                top: strut("top", layout.struts.top)?,
                bottom: strut("bottom", layout.struts.bottom)?,
            },
            presets: layout.extent_presets,
            default_fraction: range(
                "layout.scrolling.default_extent_fraction",
                scrolling.default_extent_fraction,
                MIN_FRACTION,
                MAX_FRACTION,
            )?,
            center_underfull: scrolling.center_underfull_strip,
            center_focused,
            scroll_step: range("layout.scrolling.scroll_step", scrolling.scroll_step, 1.0, 1000.0)?,
            sliver: range("layout.offscreen_sliver", layout.offscreen_sliver, 1.0, 50.0)?.round(),
            animate: file.animation.enabled,
            duration: range("animation.duration_ms", file.animation.duration_ms, 0.0, 5000.0)? / 1000.0,
            curve: Curve::parse(&file.animation.curve).map_err(|e| format!("animation: {e}"))?,
            gestures: Gestures {
                fingers: touchpad.swipe_fingers,
                mod_scroll: touchpad.mod_scroll,
                natural: touchpad.natural_scroll,
                sensitivity: range("input.touchpad.sensitivity", touchpad.sensitivity, 0.1, 10.0)?,
            },
            mod_key,
            binds,
            rules,
        })
    }

    pub fn path() -> PathBuf {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"));
        base.join("belinda/config.toml")
    }

    /// The user's configuration, or the default when there is no file.
    pub fn load() -> Result<Config, String> {
        let path = Config::path();
        match std::fs::read_to_string(&path) {
            Ok(text) => Config::parse(&text).map_err(|e| format!("{}: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_matches_built_in_defaults() {
        let (example, empty) = (Config::default(), Config::parse("").unwrap());
        assert_eq!(example.binds, empty.binds);
        assert_eq!((example.gap, example.sliver, example.curve), (empty.gap, empty.sliver, empty.curve));
        assert_eq!((example.default_fraction, &example.presets), (empty.default_fraction, &empty.presets));
        assert_eq!((example.gestures, example.mod_key), (empty.gestures, empty.mod_key));
    }

    #[test]
    fn mod_applies_to_default_binds() {
        let config = Config::parse("[input]\nmod = \"alt\"").unwrap();
        let left = Chord::parse("Alt+Left", Mods::default()).unwrap();
        assert!(
            config.binds.iter().any(|(c, b)| *c == left && b.action == Action::parse("window-focus-left").unwrap())
        );
    }

    #[test]
    fn reports_mistakes() {
        for (text, expected) in [
            ("[layout]\ngpa = 3", "gpa"),
            ("[layout]\ngap = -1", "layout.gap"),
            ("[layout.scrolling]\ncenter_focused = \"maybe\"", "maybe"),
            ("[keybinds]\n\"Mod+X\" = \"dance\"", "dance"),
            ("[keybinds]\n\"Mod+x\" = \"window-close\"\n\"Mod+X\" = \"window-close\"", "twice"),
            ("[[window_rule]]\nmatch.app_id = \"(\"", "window_rule"),
            ("[animation]\ncurve = \"bouncy\"", "bouncy"),
        ] {
            let error = Config::parse(text).expect_err(text);
            assert!(error.contains(expected), "{text}: {error}");
        }
    }
}
