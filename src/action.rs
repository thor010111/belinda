//! Actions: what keybinds and `belinda msg` can ask for. Names follow Umbriel's where the behavior matches.

use crate::strip::Dir;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// One-based position.
    Index(usize),
    Next,
    Previous,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Spawn(String),

    FocusSide(Side),
    FocusOrWorkspace(Side),
    FocusOrOutput(Side),
    FocusStep(Dir),
    FocusLast,
    FocusWindow(u32),
    FocusSwitchFloating,
    ColumnFocusEnd(Dir),
    OutputFocus(Side),

    ColumnMove(Dir),
    ColumnMoveToEnd(Dir),
    ColumnCenter,
    WindowMove(Side),
    WindowMoveOrWorkspace(Side),
    WindowSwap(Side),
    Consume(Dir),
    ConsumeFrom(Dir),
    ConsumeOrExpel(Dir),
    LayoutScroll(Dir),

    CyclePrimary(Dir),
    ModifyPrimary(f64),
    SetPrimary(f64),
    CycleSecondary(Dir),
    ModifySecondary(f64),
    SetSecondary(f64),

    Close,
    ToggleFloating,
    ToggleMaximize,
    ToggleMaximizeToEdges,
    ToggleFullscreen,

    WorkspaceSwitch(Target),
    WorkspaceLast,
    WindowToWorkspace { target: Target, follow: bool },
    ColumnToWorkspace(Target),
    WindowToOutput(Side),
    ColumnToOutput(Side),

    ConfigReload,
    SettingsOpen,
    Quit,
}

/// Name, argument and description of every action, as printed by `belinda actions`.
pub const ACTIONS: &[(&str, &str, &str)] = &[
    ("spawn", "<command...>", "Run a shell command"),
    ("window-focus-left", "", "Focus the column to the left"),
    ("window-focus-right", "", "Focus the column to the right"),
    ("window-focus-up", "", "Focus the window above in the column"),
    ("window-focus-down", "", "Focus the window below in the column"),
    ("window-focus-or-workspace-up", "", "Focus up, or the previous workspace at the edge"),
    ("window-focus-or-workspace-down", "", "Focus down, or the next workspace at the edge"),
    ("window-focus-or-output-left", "", "Focus left, or the display to the left at the edge"),
    ("window-focus-or-output-right", "", "Focus right, or the display to the right at the edge"),
    ("window-focus-next", "", "Focus the next window in layout order"),
    ("window-focus-previous", "", "Focus the previous window in layout order"),
    ("window-focus-last", "", "Focus the previously focused window"),
    ("window-focus", "<window-id>", "Focus a window by ID"),
    ("window-focus-switch-floating", "", "Focus the last window of the opposite floating state"),
    ("column-focus-first", "", "Focus the first column"),
    ("column-focus-last", "", "Focus the last column"),
    ("output-focus-left", "", "Focus the display to the left"),
    ("output-focus-right", "", "Focus the display to the right"),
    ("output-focus-up", "", "Focus the display above"),
    ("output-focus-down", "", "Focus the display below"),
    ("column-move-left", "", "Move the focused column one position left"),
    ("column-move-right", "", "Move the focused column one position right"),
    ("column-move-to-first", "", "Move the focused column to the first position"),
    ("column-move-to-last", "", "Move the focused column to the last position"),
    ("column-center", "", "Center the focused column"),
    ("window-move-left", "", "Move the window's column left, or a float to the left edge"),
    ("window-move-right", "", "Move the window's column right, or a float to the right edge"),
    ("window-move-up", "", "Move up in the column, or a float to the top edge"),
    ("window-move-down", "", "Move down in the column, or a float to the bottom edge"),
    ("window-move-or-workspace-up", "", "Move up, or to the previous workspace at the edge"),
    ("window-move-or-workspace-down", "", "Move down, or to the next workspace at the edge"),
    ("window-swap-left", "", "Swap with the window to the left"),
    ("window-swap-right", "", "Swap with the window to the right"),
    ("window-swap-up", "", "Swap with the window above"),
    ("window-swap-down", "", "Swap with the window below"),
    ("window-consume-left", "", "Stack the focused window into the column left"),
    ("window-consume-right", "", "Stack the focused window into the column right"),
    ("window-consume-from-left", "", "Pull the left column's window into the focused column"),
    ("window-consume-from-right", "", "Pull the right column's window into the focused column"),
    ("window-consume-or-expel-left", "", "Split the window out, or stack it into the column left"),
    ("window-consume-or-expel-right", "", "Split the window out, or stack it into the column right"),
    ("layout-scroll-left", "", "Scroll the strip toward its start"),
    ("layout-scroll-right", "", "Scroll the strip toward its end"),
    ("window-cycle-primary-extent", "", "Cycle the width through the presets"),
    ("window-cycle-primary-extent-back", "", "Cycle the width presets in reverse"),
    ("window-modify-primary-extent", "<delta>", "Change the width by a fraction"),
    ("window-set-primary-extent", "<fraction>", "Set the width"),
    ("window-cycle-secondary-extent", "", "Cycle the height through the presets"),
    ("window-cycle-secondary-extent-back", "", "Cycle the height presets in reverse"),
    ("window-modify-secondary-extent", "<delta>", "Change the height by a fraction"),
    ("window-set-secondary-extent", "<fraction>", "Set the height"),
    ("window-close", "", "Close the focused window"),
    ("window-toggle-floating", "", "Float or tile the focused window"),
    ("window-toggle-maximize", "", "Toggle full width, keeping gaps"),
    ("window-toggle-maximize-to-edges", "", "Toggle filling the display without gaps"),
    ("window-toggle-fullscreen", "", "Toggle native macOS fullscreen"),
    ("workspace-switch", "--index <n>", "Switch to a workspace on this display"),
    ("workspace-next", "", "Switch to the next workspace"),
    ("workspace-previous", "", "Switch to the previous workspace"),
    ("workspace-focus-last", "", "Switch to the previously active workspace"),
    ("window-move-to-workspace", "--index <n>", "Move the window to a workspace and follow it"),
    ("window-move-to-workspace-next", "", "Move the window to the next workspace"),
    ("window-move-to-workspace-previous", "", "Move the window to the previous workspace"),
    ("window-move-to-workspace-silent", "--index <n>", "Move the window to a workspace without following"),
    ("column-move-to-workspace", "--index <n>", "Move the column to a workspace and follow it"),
    ("column-move-to-workspace-next", "", "Move the column to the next workspace"),
    ("column-move-to-workspace-previous", "", "Move the column to the previous workspace"),
    ("window-move-to-output-left", "", "Move the window to the display to the left"),
    ("window-move-to-output-right", "", "Move the window to the display to the right"),
    ("window-move-to-output-up", "", "Move the window to the display above"),
    ("window-move-to-output-down", "", "Move the window to the display below"),
    ("column-move-to-output-left", "", "Move the column to the display to the left"),
    ("column-move-to-output-right", "", "Move the column to the display to the right"),
    ("column-move-to-output-up", "", "Move the column to the display above"),
    ("column-move-to-output-down", "", "Move the column to the display below"),
    ("settings-open", "", "Open the settings window"),
    ("config-reload", "", "Reload the configuration file"),
    ("session-quit", "", "Quit Belinda and bring every window back on screen"),
];

fn side(word: &str) -> Option<Side> {
    Some(match word {
        "left" => Side::Left,
        "right" => Side::Right,
        "up" => Side::Up,
        "down" => Side::Down,
        _ => return None,
    })
}

fn number(name: &str, arg: &str) -> Result<f64, String> {
    arg.parse::<f64>().ok().filter(|n| n.is_finite()).ok_or_else(|| format!("{name}: expected a number, got `{arg}`"))
}

impl Action {
    pub fn parse(text: &str) -> Result<Action, String> {
        let text = text.trim();
        let (name, arg) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        let arg = arg.trim();
        let Some((_, form, _)) = ACTIONS.iter().find(|(n, ..)| *n == name) else {
            return Err(format!("unknown action `{name}`; `belinda actions` lists them"));
        };
        if form.is_empty() != arg.is_empty() {
            return Err(if form.is_empty() {
                format!("{name} takes no argument")
            } else {
                format!("{name} needs {form}")
            });
        }
        let index = || -> Result<Target, String> {
            let n = arg.strip_prefix("--index").and_then(|n| n.trim().parse::<usize>().ok());
            n.filter(|n| (1..=64).contains(n)).map(Target::Index).ok_or(format!("{name} needs --index <1-64>"))
        };
        // `prefix-<side>` families.
        let by_side = |prefix: &str| name.strip_prefix(prefix).and_then(side);
        for (prefix, make) in [
            ("window-focus-or-workspace-", Action::FocusOrWorkspace as fn(Side) -> Action),
            ("window-focus-or-output-", Action::FocusOrOutput),
            ("window-focus-", Action::FocusSide),
            ("output-focus-", Action::OutputFocus),
            ("window-move-or-workspace-", Action::WindowMoveOrWorkspace),
            ("window-move-to-output-", Action::WindowToOutput),
            ("column-move-to-output-", Action::ColumnToOutput),
            ("window-move-", Action::WindowMove),
            ("window-swap-", Action::WindowSwap),
        ] {
            if let Some(side) = by_side(prefix) {
                return Ok(make(side));
            }
        }
        use Dir::{Next, Prev};
        Ok(match name {
            "spawn" => Action::Spawn(arg.to_string()),
            "window-focus-next" => Action::FocusStep(Next),
            "window-focus-previous" => Action::FocusStep(Prev),
            "window-focus-last" => Action::FocusLast,
            "window-focus" => {
                Action::FocusWindow(arg.parse().map_err(|_| format!("window-focus: `{arg}` is not a window ID"))?)
            }
            "window-focus-switch-floating" => Action::FocusSwitchFloating,
            "column-focus-first" => Action::ColumnFocusEnd(Prev),
            "column-focus-last" => Action::ColumnFocusEnd(Next),
            "column-move-left" => Action::ColumnMove(Prev),
            "column-move-right" => Action::ColumnMove(Next),
            "column-move-to-first" => Action::ColumnMoveToEnd(Prev),
            "column-move-to-last" => Action::ColumnMoveToEnd(Next),
            "column-center" => Action::ColumnCenter,
            "window-consume-left" => Action::Consume(Prev),
            "window-consume-right" => Action::Consume(Next),
            "window-consume-from-left" => Action::ConsumeFrom(Prev),
            "window-consume-from-right" => Action::ConsumeFrom(Next),
            "window-consume-or-expel-left" => Action::ConsumeOrExpel(Prev),
            "window-consume-or-expel-right" => Action::ConsumeOrExpel(Next),
            "layout-scroll-left" => Action::LayoutScroll(Prev),
            "layout-scroll-right" => Action::LayoutScroll(Next),
            "window-cycle-primary-extent" => Action::CyclePrimary(Next),
            "window-cycle-primary-extent-back" => Action::CyclePrimary(Prev),
            "window-modify-primary-extent" => Action::ModifyPrimary(number(name, arg)?),
            "window-set-primary-extent" => Action::SetPrimary(number(name, arg)?),
            "window-cycle-secondary-extent" => Action::CycleSecondary(Next),
            "window-cycle-secondary-extent-back" => Action::CycleSecondary(Prev),
            "window-modify-secondary-extent" => Action::ModifySecondary(number(name, arg)?),
            "window-set-secondary-extent" => Action::SetSecondary(number(name, arg)?),
            "window-close" => Action::Close,
            "window-toggle-floating" => Action::ToggleFloating,
            "window-toggle-maximize" => Action::ToggleMaximize,
            "window-toggle-maximize-to-edges" => Action::ToggleMaximizeToEdges,
            "window-toggle-fullscreen" => Action::ToggleFullscreen,
            "workspace-switch" => Action::WorkspaceSwitch(index()?),
            "workspace-next" => Action::WorkspaceSwitch(Target::Next),
            "workspace-previous" => Action::WorkspaceSwitch(Target::Previous),
            "workspace-focus-last" => Action::WorkspaceLast,
            "window-move-to-workspace" => Action::WindowToWorkspace { target: index()?, follow: true },
            "window-move-to-workspace-next" => Action::WindowToWorkspace { target: Target::Next, follow: true },
            "window-move-to-workspace-previous" => Action::WindowToWorkspace { target: Target::Previous, follow: true },
            "window-move-to-workspace-silent" => Action::WindowToWorkspace { target: index()?, follow: false },
            "column-move-to-workspace" => Action::ColumnToWorkspace(index()?),
            "column-move-to-workspace-next" => Action::ColumnToWorkspace(Target::Next),
            "column-move-to-workspace-previous" => Action::ColumnToWorkspace(Target::Previous),
            "settings-open" => Action::SettingsOpen,
            "config-reload" => Action::ConfigReload,
            "session-quit" => Action::Quit,
            _ => unreachable!("listed action `{name}` is not implemented"),
        })
    }
}

/// What an action with its argument does, in words.
pub fn describe(text: &str) -> String {
    let (name, arg) = text.trim().split_once(char::is_whitespace).unwrap_or((text.trim(), ""));
    let arg = arg.trim();
    let percent = |n: f64| format!("{}%", (n * 1000.0).round() / 10.0);
    let change = |more: &str, less: &str| {
        let by = arg.parse::<f64>().unwrap_or(0.0);
        format!("Make the {} by {}", if by < 0.0 { less } else { more }, percent(by.abs()))
    };
    let index = arg.strip_prefix("--index").unwrap_or(arg).trim();
    match name {
        "spawn" => match arg.strip_prefix("open -a ") {
            Some(app) => format!("Open {}", app.trim().trim_matches(['"', '\''])),
            None => format!("Run “{arg}”"),
        },
        "window-focus" => format!("Focus window {arg}"),
        "window-modify-primary-extent" => change("column wider", "column narrower"),
        "window-modify-secondary-extent" => change("window taller", "window shorter"),
        "window-set-primary-extent" => format!("Set the width to {}", percent(arg.parse().unwrap_or(0.0))),
        "window-set-secondary-extent" => format!("Set the height to {}", percent(arg.parse().unwrap_or(0.0))),
        "workspace-switch" => format!("Switch to workspace {index}"),
        "window-move-to-workspace" => format!("Move the window to workspace {index} and follow it"),
        "window-move-to-workspace-silent" => format!("Move the window to workspace {index} without following"),
        "column-move-to-workspace" => format!("Move the column to workspace {index} and follow it"),
        _ => ACTIONS.iter().find(|(n, ..)| *n == name).map_or(text, |(_, _, about)| about).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_listed_action_parses() {
        for (name, form, _) in ACTIONS {
            let arg = match *form {
                "" => "",
                "--index <n>" => " --index 3",
                "<command...>" => " open -a Terminal",
                _ => " 1",
            };
            Action::parse(&format!("{name}{arg}")).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }

    #[test]
    fn describes_arguments() {
        for (action, expected) in [
            ("spawn open -a 'Visual Studio Code'", "Open Visual Studio Code"),
            ("spawn say hi", "Run “say hi”"),
            ("workspace-switch --index 3", "Switch to workspace 3"),
            ("window-modify-primary-extent -0.05", "Make the column narrower by 5%"),
            ("window-close", "Close the focused window"),
        ] {
            assert_eq!(describe(action), expected);
        }
    }

    #[test]
    fn rejects_bad_arguments() {
        for bad in [
            "fly",
            "window-close now",
            "workspace-switch",
            "workspace-switch 3",
            "workspace-switch --index 0",
            "window-set-primary-extent wide",
            "window-set-primary-extent NaN",
        ] {
            assert!(Action::parse(bad).is_err(), "{bad}");
        }
    }
}
