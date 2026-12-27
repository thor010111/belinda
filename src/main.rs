use belinda::action::ACTIONS;
use belinda::config::{Config, EXAMPLE};
use belinda::ipc;
use std::process::ExitCode;

const HELP: &str = "\
Belinda, a scrolling window manager for macOS

Usage:
  belinda                          Run the window manager
  belinda settings                 Open the settings window
  belinda msg <action> [argument]  Run an action in the running instance
  belinda windows [--json]         List windows by display, workspace and column
  belinda input                    Show what arrives from the touchpad, for when swipes do nothing
  belinda actions                  List every action
  belinda config validate [file]   Check the configuration
  belinda config example           Print the default configuration
  belinda config path              Print where the configuration is read from
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match run(&words) {
        Ok(output) => {
            print!("{output}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("belinda: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(words: &[&str]) -> Result<String, String> {
    Ok(match words {
        [] => return manage(),
        ["settings"] => return settings(),
        ["msg", action @ ..] if !action.is_empty() => ipc::request(&format!("msg {}", action.join(" ")))?,
        ["windows", "--json"] => ipc::request("windows")?,
        ["windows"] => list(&ipc::request("windows")?)?,
        ["input"] => ipc::request("input")?,
        ["actions"] => {
            ACTIONS.iter().map(|(name, arg, about)| format!("{:<48} {about}\n", format!("{name} {arg}"))).collect()
        }
        ["config", "validate"] => {
            Config::load()?;
            "The configuration is valid.\n".into()
        }
        ["config", "validate", file] => {
            let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
            Config::parse(&text).map_err(|e| format!("{file}: {e}"))?;
            "The configuration is valid.\n".into()
        }
        ["config", "example"] => EXAMPLE.into(),
        ["config", "path"] => format!("{}\n", Config::path().display()),
        ["--help" | "-h" | "help"] => HELP.into(),
        ["--version" | "-V"] => format!("belinda {}\n", env!("CARGO_PKG_VERSION")),
        _ => return Err(format!("unknown arguments: {}\n\n{HELP}", words.join(" "))),
    })
}

/// Web pages choose their window's title, so keep them from sending commands to the terminal.
fn printable(text: &serde_json::Value) -> String {
    text.as_str().unwrap_or("").chars().map(|c| if c.is_control() { '\u{fffd}' } else { c }).collect()
}

/// A readable version of the state.
fn list(json: &str) -> Result<String, String> {
    let state: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let mut out = String::new();
    let many = |v: &serde_json::Value| v.as_array().cloned().unwrap_or_default();
    for monitor in many(&state) {
        out += &format!("Display {}\n", monitor["display"].as_str().unwrap_or("?"));
        for workspace in many(&monitor["workspaces"]) {
            let active = if workspace["active"] == true { " (active)" } else { "" };
            out += &format!("  Workspace {}{active}\n", workspace["index"]);
            for w in many(&workspace["windows"]) {
                let place = match (&w["column"], &w["row"]) {
                    (serde_json::Value::Null, _) => "floating".to_string(),
                    (column, row) => format!("{column}.{row}"),
                };
                let mark = if w["focused"] == true { '*' } else { ' ' };
                let (app, title) = (printable(&w["app_id"]), printable(&w["title"]));
                out += &format!("  {mark} {place:<8} {:<8} {app}  {title}\n", w["id"].to_string());
            }
        }
    }
    Ok(out)
}

#[cfg(target_os = "macos")]
fn manage() -> Result<String, String> {
    belinda::mac::run().map(|()| String::new())
}

#[cfg(target_os = "macos")]
fn settings() -> Result<String, String> {
    belinda::mac::open_settings().map(|()| String::new())
}

#[cfg(not(target_os = "macos"))]
fn settings() -> Result<String, String> {
    manage()
}

#[cfg(not(target_os = "macos"))]
fn manage() -> Result<String, String> {
    Err("the window manager only runs on macOS".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_cannot_control_the_terminal() {
        let window = serde_json::json!({ "id": 1, "app_id": "a", "title": "x\u{1b}]0;y\u{7}\u{9b}z\nü" });
        let state = serde_json::json!([{ "display": "D", "workspaces": [{ "index": 1, "windows": [window] }] }]);
        let out = list(&state.to_string()).unwrap();
        assert!(out.lines().count() == 3 && out.contains('ü') && !out.contains(['\u{1b}', '\u{7}', '\u{9b}']));
    }
}
