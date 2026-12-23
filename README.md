# Belinda

A scrolling window manager for macOS, modelled on [Umbriel](https://github.com/noctalia-dev/umbriel).

Windows sit side by side in columns on a strip that is wider than the display. Opening a window never resizes the
others; the strip scrolls to whatever has focus. Umbriel is a Wayland compositor and cannot run on macOS, so this is a
new program with a port of its scrolling layout. (Belinda, like Umbriel, is a moon of Uranus.)

> **Status: not yet run on a Mac.** It was written on Linux. The layout, focus and swipe logic is tested against a
> simulated desktop, and the macOS code passes the compiler's checks for Apple Silicon and Intel. How it behaves with
> real applications is untested.

**[Documentation](https://thor010111.github.io/belinda/)**

## Install

Needs macOS 13 or later, a current [Rust](https://rustup.rs) and the Xcode command line tools
(`xcode-select --install`).

```sh
cargo test
scripts/bundle.sh
cp -R dist/Belinda.app /Applications/
open /Applications/Belinda.app
```

macOS asks for the Accessibility permission; allow Belinda under System Settings > Privacy & Security > Accessibility.
Belinda waits and starts as soon as it is allowed. Its menu bar item shows a warning triangle while waiting, then the
current workspace and how many the focused display has, such as 2/3. It also quits Belinda. For the command line:

```sh
sudo ln -s /Applications/Belinda.app/Contents/MacOS/belinda /usr/local/bin/belinda
```

On a first try, run `/Applications/Belinda.app/Contents/MacOS/belinda` in a terminal to see its messages. The terminal
may then be the application that needs the permission. Ctrl+C quits and brings all windows back.

The bundle is signed ad hoc, so macOS may want the permission again after a rebuild: remove Belinda from the list and
add it again. Setting `BELINDA_SIGN_ID` to a code signing certificate avoids that.

### macOS settings

- **Trackpad > More Gestures**: set "Swipe between full-screen apps" and "Mission Control" to four fingers, or macOS
  reacts to three-finger swipes too.
- **Desktop & Dock > Mission Control**: keep "Displays have separate Spaces" on.
- Use one macOS Space per display. Belinda has its own workspaces.
- Turn off Stage Manager, and quit other window managers. Rectangle uses the same Ctrl+Option shortcuts.

## Use

Mod is **Ctrl+Option**.

| Input | Does |
| --- | --- |
| Three-finger swipe sideways, or Mod + two-finger scroll | Scroll the strip |
| The same, up or down | Switch workspace |
| Mod+arrows or H J K L | Move focus |
| Mod+Shift+arrows or H J K L | Move the column or window |
| Mod+R, Mod+Minus, Mod+Equal | Cycle or adjust the column width |
| Mod+Comma, Mod+Period | Stack a window into the neighbouring column, or take it out |
| Mod+F, Mod+M | Maximize the column; maximize to the display's edges |
| Mod+C | Center the column |
| Mod+T | Float or tile |
| Mod+1 to 9, Mod+U / Mod+D | Switch workspace; add Shift to take the window along |
| Mod+Cmd+arrows | Focus another display; add Shift to take the column along |
| Mod+Return, Mod+Q | Open Terminal; close the window |
| Mod+Shift+Escape | Quit |

## Configure

```sh
mkdir -p ~/.config/belinda
belinda config example > ~/.config/belinda/config.toml
```

The file reloads when saved; with a mistake in it, the previous configuration stays. [config.example.toml](config.example.toml)
documents everything, including window rules.

`belinda actions` lists what can be bound. Scripts can run the same actions: `belinda msg window-focus-right`.
`belinda windows` shows the current layout, `--json` for scripts.

## Limits

- macOS does not let windows leave the screen entirely. Columns scrolled out of view keep a 5-point sliver at the edge,
  and windows on other workspaces one point in a corner.
- Every application moves its own windows, so slow ones lag behind the animation.
- If Belinda is killed, windows stay where they were parked. Start it again to get them back.
- It needs no changes to System Integrity Protection, but does use one private function (`_AXUIElementGetWindow`), so it
  cannot go in the App Store.

Not carried over from Umbriel: the dwindle, master and stacking layouts, vertical strips, tab groups, overview,
scratchpad, pinned windows, borders, blur and shadows, focus follows mouse, and workspace slide animations.

## Develop

`src/manager.rs` turns events into effects and knows nothing about macOS; `src/strip.rs` is the scrolling layout.
`src/mac/` connects them to the system. The tests run anywhere, and `cargo check --target aarch64-apple-darwin` checks
the macOS code from Linux. `BELINDA_SEEDS=40000 cargo test --release` runs the random test for longer.

MIT licensed. The scrolling layout and swipe physics are ported from Umbriel; see [LICENSE](LICENSE).
