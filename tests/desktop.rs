//! Workspaces, displays, the mouse, and macOS doing things on its own.

mod common;
use belinda::action::{ACTIONS, Action};
use belinda::geometry::{Rect, WindowId};
use belinda::manager::{Effect, Event, WindowInfo};
use common::{Mac, display};

const LEFT: f64 = 8.0;
const MIDDLE: f64 = 812.0;

// ---- Workspaces ---------------------------------------------------------------------------------------------------------

#[test]
fn switching_workspaces_parks_and_restores() {
    let mut mac = Mac::new("");
    mac.open([1, 2]);
    let before = mac.frames.clone();
    mac.act("workspace-switch --index 2");
    assert_eq!(mac.focused, None);
    assert!(mac.showing(1) <= 1.0 && mac.showing(2) <= 1.0);
    mac.open([3]);
    mac.act("workspace-previous");
    assert_eq!((mac.focused, &mac.frames[&1], &mac.frames[&2]), (Some(2), &before[&1], &before[&2]));
    assert!(mac.showing(3) <= 1.0);
    mac.act("workspace-focus-last");
    assert_eq!(mac.focused, Some(3));
}

#[test]
fn workspace_position_follows_the_focused_display() {
    let mut mac = side_by_side();
    assert_eq!(mac.manager.workspace_position(), Some((1, 1)));
    open_on(&mut mac, 1, 100.0);
    assert_eq!(mac.manager.workspace_position(), Some((1, 2)));
    mac.act("workspace-next");
    assert_eq!(mac.manager.workspace_position(), Some((2, 2)));
    open_on(&mut mac, 2, 100.0);
    assert_eq!(mac.manager.workspace_position(), Some((2, 3)));
    open_on(&mut mac, 3, 1800.0);
    assert_eq!(mac.manager.workspace_position(), Some((1, 2)));
    mac.user_focus(1);
    mac.settle();
    assert_eq!(mac.manager.workspace_position(), Some((1, 3)));
}

#[test]
fn parking_does_not_resize() {
    let mut mac = Mac::new("");
    mac.open([1, 2]);
    mac.log.clear();
    mac.act("workspace-next");
    mac.act("workspace-previous");
    assert!(!mac.log.iter().any(|e| matches!(e, Effect::Place { resize: true, .. })));
}

#[test]
fn sending_windows_and_columns_between_workspaces() {
    let mut mac = Mac::new("");
    mac.open([1, 2, 3]);
    mac.act("window-move-to-workspace-silent --index 2");
    assert_eq!(mac.focused, Some(2));
    assert!(mac.showing(3) <= 1.0);
    mac.act("window-consume-left");
    mac.act("column-move-to-workspace-next");
    assert_eq!(mac.focused, Some(2));
    assert!([1, 2, 3].iter().all(|id| mac.on_screen(*id)));
    assert_eq!(mac.x(1), mac.x(2), "the column stays stacked");
}

#[test]
fn the_app_switcher_brings_up_the_right_workspace() {
    let mut mac = Mac::new("");
    mac.open([1]);
    mac.act("workspace-next");
    mac.open([2]);
    mac.run(1.0);
    mac.user_focus(1);
    mac.settle();
    assert!(mac.on_screen(1) && mac.showing(2) <= 1.0);
}

// ---- Focus races ----------------------------------------------------------------------------------------------------------

#[test]
fn late_focus_confirmations_do_not_pull_focus_back() {
    let mut mac = Mac::new("");
    mac.open(1..=5);
    mac.confirm_focus = false;
    for _ in 0..3 {
        mac.send(Event::Action(Action::parse("window-focus-left").unwrap()));
        mac.run(0.03);
    }
    for id in [4, 3, 2] {
        mac.send(Event::Focused(id));
    }
    mac.settle();
    assert_eq!((mac.manager.focused(), mac.x(2)), (Some(2), LEFT));
}

#[test]
fn the_window_an_application_activates_with_is_ignored() {
    let mut mac = Mac::new("");
    mac.open(1..=4);
    mac.confirm_focus = false;
    mac.send(Event::Action(Action::parse("window-focus 1").unwrap()));
    mac.send(Event::Focused(3));
    mac.send(Event::Focused(1));
    mac.settle();
    assert_eq!(mac.manager.focused(), Some(1));
}

#[test]
fn a_focus_request_macos_ignores_gives_way_to_the_truth() {
    let mut mac = Mac::new("");
    mac.open(1..=4);
    mac.confirm_focus = false;
    mac.send(Event::Action(Action::parse("window-focus 1").unwrap()));
    mac.send(Event::Focused(3));
    mac.settle();
    assert_eq!(mac.manager.focused(), Some(3));
}

#[test]
fn closing_a_window_does_not_jump_to_the_applications_other_workspace() {
    let mut mac = Mac::new("");
    mac.open([1]);
    mac.act("workspace-next");
    mac.open([2, 3]);
    // Closing 3 makes macOS focus window 1 of the same application, which is on the other workspace.
    mac.frames.remove(&3);
    mac.confirm_focus = false;
    mac.send(Event::Closed(3));
    mac.send(Event::Focused(2));
    mac.send(Event::Focused(1));
    mac.settle();
    assert_eq!(mac.manager.focused(), Some(2));
    assert!(mac.on_screen(2));
}

// ---- Windows macOS takes away and gives back --------------------------------------------------------------------------------

#[test]
fn a_minimized_window_returns_to_its_place() {
    let mut mac = Mac::new("");
    mac.open([1, 2, 3]);
    mac.act("window-focus 2");
    mac.act("window-set-primary-extent 0.3");
    let before = mac.frames.clone();
    mac.send(Event::Suspended { id: 2, refocus: true });
    mac.settle();
    assert_ne!(mac.focused, Some(2));
    mac.send(Event::Resumed(2));
    mac.user_focus(2);
    mac.settle();
    assert!([1, 2, 3].iter().all(|id| mac.frames[id].w == before[id].w));
    assert!(mac.x(1) < mac.x(2) && mac.x(2) < mac.x(3));
}

#[test]
fn native_fullscreen_is_left_alone_and_can_be_left() {
    let mut mac = Mac::new("");
    mac.open([1, 2, 3]);
    let before = mac.frames.clone();
    mac.log.clear();
    mac.send(Event::Suspended { id: 3, refocus: false });
    mac.settle();
    assert!(!mac.log.iter().any(|e| matches!(e, Effect::Focus(_) | Effect::FocusNone)), "would leave its Space");
    mac.log.clear();
    mac.act("window-toggle-fullscreen");
    assert_eq!(mac.log, [Effect::ToggleFullscreen(3)]);
    mac.send(Event::Resumed(3));
    mac.settle();
    assert_eq!((mac.manager.focused(), &mac.frames), (Some(3), &before));
}

#[test]
fn native_tabs_share_one_column() {
    let mut mac = Mac::new("");
    mac.open([1, 2, 3]);
    let before = mac.frames[&2];
    let info =
        |id| WindowInfo { id, pid: 2, app_id: "app".into(), title: "tab".into(), frame: before, floating: false };
    mac.send(Event::Replaced { old: 2, new: info(20) });
    mac.frames.remove(&2);
    mac.settle();
    assert_eq!(mac.frames[&20], before);
    mac.act("window-focus 20");
    mac.send(Event::Replaced { old: 20, new: info(2) });
    mac.settle();
    assert_eq!(mac.manager.focused(), Some(2));
}

#[test]
fn a_window_that_moves_itself_is_put_back_but_not_forever() {
    let mut mac = Mac::new("");
    mac.open([1, 2]);
    let place = mac.frames[&1];
    let away = Rect { x: 300.0, ..place };
    for round in 0..6 {
        mac.frames.insert(1, away);
        mac.send(Event::FrameChanged { id: 1, frame: away });
        mac.settle();
        assert_eq!(mac.frames[&1] == place, round < 3, "round {round}");
    }
}

#[test]
fn rules_and_dialogs() {
    let mut mac = Mac::new(
        "[[window_rule]]\nmatch.app_id = \"^calc$\"\ndefault_floating = true\n
         [[window_rule]]\nmatch.title = \"^PiP$\"\nmanage = false\n
         [[window_rule]]\nmatch.app_id = \"^browser$\"\ndefault_scrolling_extent = 0.8\n",
    );
    let frame = Rect::new(200.0, 200.0, 300.0, 400.0);
    mac.open_as(1, "calc", "", frame, false);
    mac.open_as(2, "video", "PiP", frame, false);
    mac.open_as(3, "browser", "", frame, false);
    mac.open_as(4, "browser", "Save", frame, true);
    mac.settle();
    assert_eq!((mac.frames[&1], mac.frames[&2], mac.frames[&4]), (frame, frame, frame));
    assert_eq!(mac.frames[&3].w, (0.8f64 * 1608.0).round() - 8.0);
}

// ---- Mouse ----------------------------------------------------------------------------------------------------------------

#[test]
fn clicking_a_partly_hidden_window_waits_for_the_button() {
    let mut mac = Mac::new("");
    mac.open([1, 2, 3]);
    mac.act("layout-scroll-left");
    let before = mac.frames.clone();
    mac.send(Event::MouseDown);
    mac.user_focus(1);
    mac.run(0.5);
    assert_eq!(mac.frames, before, "nothing moves under the pointer");
    mac.send(Event::MouseUp { x: 30.0, y: 300.0 });
    mac.settle();
    assert_eq!(mac.x(1), LEFT);
}

fn drag(mac: &mut Mac, id: WindowId, to: Rect, x: f64, y: f64) {
    mac.send(Event::MouseDown);
    mac.user_focus(id);
    for _ in 0..5 {
        mac.run(0.02);
        mac.frames.insert(id, to);
        mac.send(Event::FrameChanged { id, frame: to });
    }
    mac.send(Event::MouseUp { x, y });
    mac.settle();
}

#[test]
fn dragging_an_edge_resizes_the_column() {
    let mut mac = Mac::new("");
    mac.open([1, 2, 3]);
    let wider = Rect { w: 1000.0, ..mac.frames[&2] };
    drag(&mut mac, 2, wider, 1000.0, 400.0);
    assert_eq!(mac.frames[&2].w, 1000.0);
    assert_eq!(mac.frames[&2].right() + 8.0, mac.frames[&3].x.min(mac.frames[&2].right() + 8.0));
}

#[test]
fn dragging_a_window_reorders_or_stacks_it() {
    let mut mac = Mac::new("");
    mac.open([1, 2]);
    let lift = |mac: &Mac| Rect { x: 500.0, y: 100.0, ..mac.frames[&1] };
    let lifted = lift(&mac);
    drag(&mut mac, 1, lifted, 1590.0, 300.0);
    assert_eq!((mac.x(2), mac.x(1)), (LEFT, MIDDLE), "dropped at the right end");
    let lifted = lift(&mac);
    drag(&mut mac, 1, lifted, 400.0, 100.0);
    assert_eq!(mac.x(1), mac.x(2), "dropped onto the middle of a column");
    assert!(mac.frames[&1].y < mac.frames[&2].y, "above, where it was let go");
    let lifted = lift(&mac);
    drag(&mut mac, 1, lifted, 800.0, 700.0);
    assert!(mac.frames[&1].y > mac.frames[&2].y);
    let lifted = lift(&mac);
    drag(&mut mac, 1, lifted, 420.0, 700.0);
    assert!(mac.x(1) < mac.x(2), "dropped at the left side");
    let before = mac.frames.clone();
    let lifted = lift(&mac);
    drag(&mut mac, 1, lifted, 300.0, 700.0);
    assert_eq!(mac.frames, before, "dropped on its own place");
}

#[test]
fn floating_windows_move_freely_and_come_back_to_the_strip() {
    let mut mac = Mac::new("");
    mac.open([1, 2, 3]);
    mac.act("window-toggle-floating");
    assert_eq!((mac.x(1), mac.x(2)), (LEFT, MIDDLE));
    let moved = Rect::new(40.0, 60.0, 500.0, 300.0);
    drag(&mut mac, 3, moved, 100.0, 70.0);
    assert_eq!(mac.frames[&3], moved);
    mac.act("workspace-next");
    assert!(mac.showing(3) <= 1.0);
    mac.act("workspace-previous");
    assert_eq!(mac.frames[&3], moved);
    mac.act("window-focus-switch-floating");
    assert_eq!(mac.focused, Some(2));
    mac.act("window-focus-switch-floating");
    mac.act("window-toggle-floating");
    assert_eq!(mac.x(3), MIDDLE);
}

// ---- Displays ---------------------------------------------------------------------------------------------------------------

fn side_by_side() -> Mac {
    Mac::with_displays("", vec![display(1, 0.0, 0.0, 1616.0, 925.0), display(2, 1616.0, 0.0, 1616.0, 925.0)])
}

fn open_on(mac: &mut Mac, id: WindowId, x: f64) {
    mac.open_as(id, "app", "", Rect::new(x, 200.0, 600.0, 500.0), false);
    mac.user_focus(id);
    mac.settle();
}

#[test]
fn hidden_columns_never_show_up_on_a_neighboring_display() {
    let mut mac = side_by_side();
    for id in 1..=4 {
        open_on(&mut mac, id, 100.0);
    }
    for id in 5..=8 {
        open_on(&mut mac, id, 1800.0);
    }
    for action in ["column-focus-first", "column-focus-last", "layout-scroll-left"] {
        for id in [1, 5] {
            mac.act(&format!("window-focus {id}"));
            mac.act(action);
            for id in 1..=8 {
                let own = &mac.displays[usize::from(id > 4)].frame;
                let other = &mac.displays[usize::from(id <= 4)].frame;
                let f = &mac.frames[&id];
                let (inside, outside) = (own.intersection_area(f), other.intersection_area(f));
                assert!(outside <= inside.max(1.0), "window {id} shows on the wrong display after {action}");
            }
        }
    }
}

#[test]
fn moving_between_displays() {
    let mut mac = side_by_side();
    open_on(&mut mac, 1, 100.0);
    open_on(&mut mac, 2, 100.0);
    mac.act("column-move-to-output-right");
    assert_eq!((mac.focused, mac.x(2)), (Some(2), 1616.0 + 410.0));
    mac.act("window-focus-or-output-left");
    assert_eq!(mac.focused, Some(1));
    // By hand, too.
    let over = Rect { x: 2000.0, y: 100.0, ..mac.frames[&1] };
    drag(&mut mac, 1, over, 3200.0, 110.0);
    assert_eq!((mac.x(2), mac.x(1)), (1616.0 + LEFT, 1616.0 + MIDDLE));
}

#[test]
fn unplugging_a_display_keeps_its_workspaces_for_later() {
    let mut mac = side_by_side();
    open_on(&mut mac, 1, 100.0);
    open_on(&mut mac, 2, 1800.0);
    open_on(&mut mac, 3, 1800.0);
    mac.act("workspace-next");
    open_on(&mut mac, 4, 1800.0);
    let before = mac.frames.clone();
    let both = mac.displays.clone();
    mac.set_displays(vec![]);
    mac.set_displays(both[..1].to_vec());
    mac.settle();
    assert!(mac.on_screen(1));
    assert!([2, 3, 4].iter().all(|id| mac.showing(*id) <= 1.0), "waiting on other workspaces");
    mac.act("workspace-next");
    assert!(mac.on_screen(2) && mac.on_screen(3));
    mac.act("workspace-previous");
    mac.set_displays(both);
    mac.settle();
    assert_eq!(mac.frames[&1], before[&1]);
    mac.act("window-focus 4");
    assert_eq!(mac.frames, before);
}

#[test]
fn quitting_brings_everything_back() {
    let mut mac = side_by_side();
    for id in 1..=5 {
        open_on(&mut mac, id, 100.0);
    }
    mac.act("workspace-next");
    open_on(&mut mac, 6, 100.0);
    let effects = mac.manager.release();
    for effect in effects {
        if let Effect::Place { id, frame, .. } = effect {
            mac.frames.insert(id, frame);
        }
    }
    assert!((1..=6).all(|id| mac.on_screen(id)));
}

// ---- Everything at once -------------------------------------------------------------------------------------------------------

/// xorshift, so that failures repeat.
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// Prints how it came to this when a check fails.
struct Trail(u64, Vec<String>);

impl Drop for Trail {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("seed {}: {}", self.0, self.1.join(", "));
        }
    }
}

/// Throws random events at the manager. `Mac::apply` checks its invariants after every one; at the end of each round
/// the layout must come to rest with the focused window in view and no tiles overlapping.
///
/// Set BELINDA_SEEDS to try more than the default number of sequences.
#[test]
fn survives_random_use() {
    let seeds: u64 = std::env::var("BELINDA_SEEDS").map_or(400, |n| n.parse().expect("BELINDA_SEEDS is a number"));
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get() as u64);
    std::thread::scope(|scope| {
        for first in 1..=threads {
            scope.spawn(move || (first..=seeds).step_by(threads as usize).for_each(random_use));
        }
    });
}

fn random_use(seed: u64) {
    let policies = ["never", "always", "on_overflow"];
    let sides = [display(1, 0.0, 0.0, 1616.0, 925.0), display(2, 1616.0, -200.0, 1280.0, 800.0)];
    let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let config = format!("[layout.scrolling]\ncenter_focused = \"{}\"", policies[r.below(3)]);
    let mut mac = Mac::with_displays(&config, sides[..1 + r.below(2)].to_vec());
    let (mut open, mut suspended, mut next) = (Vec::<WindowId>::new(), Vec::<WindowId>::new(), 1);
    let mut trail = Trail(seed, Vec::new());
    for _ in 0..80 {
        let any = |r: &mut Random, v: &Vec<WindowId>| (!v.is_empty()).then(|| v[r.below(v.len())]);
        match r.below(20) {
            0..=2 => {
                let frame = Rect::new(r.below(2600) as f64, 200.0, 600.0, 400.0);
                if r.below(4) == 0 {
                    mac.minimums.insert(next, (r.below(1900) as f64, r.below(500) as f64));
                }
                mac.open_as(next, "app", "", frame, r.below(6) == 0);
                trail.1.push(format!("open {next}"));
                open.push(next);
                next += 1;
            }
            3 => {
                if let Some(id) = any(&mut r, &open) {
                    trail.1.push(format!("close {id}"));
                    open.retain(|o| *o != id);
                    suspended.retain(|o| *o != id);
                    mac.frames.remove(&id);
                    mac.send(Event::Closed(id));
                }
            }
            4 => {
                if let Some(id) = any(&mut r, &open).filter(|id| !suspended.contains(id)) {
                    trail.1.push(format!("suspend {id}"));
                    suspended.push(id);
                    mac.send(Event::Suspended { id, refocus: r.below(2) == 0 });
                } else if let Some(id) = suspended.pop() {
                    trail.1.push(format!("resume {id}"));
                    mac.send(Event::Resumed(id));
                }
            }
            5 | 6 => {
                if let Some(id) = any(&mut r, &open) {
                    trail.1.push(format!("focus {id}"));
                    mac.user_focus(id);
                }
            }
            7 => {
                mac.send(Event::SwipeBegin { x: r.below(2800) as f64, y: 400.0 });
                trail.1.push("swipe".into());
                for _ in 0..r.below(10) {
                    mac.run(0.009);
                    mac.send(Event::SwipeMove { dx: r.below(300) as f64 - 150.0, dy: r.below(120) as f64 - 60.0 });
                }
                mac.send(Event::SwipeEnd { cancelled: r.below(5) == 0 });
            }
            8 => {
                if let Some(id) = any(&mut r, &open).filter(|id| mac.on_screen(*id)) {
                    trail.1.push(format!("drag {id}"));
                    mac.settle();
                    let f = mac.frames[&id];
                    let grow = if r.below(2) == 0 { 0.0 } else { 150.0 };
                    let to = Rect::new(f.x + 40.0, f.y + 9.0, f.w + grow, f.h);
                    drag(&mut mac, id, to, r.below(2800) as f64, r.below(900) as f64);
                }
            }
            9 => {
                trail.1.push("displays".into());
                let n = 1 + r.below(2);
                let mut displays = sides[..n].to_vec();
                if r.below(3) == 0 {
                    displays.reverse();
                }
                mac.set_displays(displays);
            }
            _ => {
                let (name, form, _) = ACTIONS[r.below(ACTIONS.len())];
                let arg = match form {
                    "" => String::new(),
                    "--index <n>" => format!(" --index {}", 1 + r.below(5)),
                    "<fraction>" => format!(" {}", 0.1 * (1 + r.below(20)) as f64),
                    "<delta>" => format!(" {}", 0.1 * (r.below(9) as f64 - 4.0)),
                    _ => format!(" {}", 1 + r.below(8)),
                };
                trail.1.push(format!("{name}{arg}"));
                mac.send(Event::Action(Action::parse(&format!("{name}{arg}")).unwrap()));
            }
        }
        if r.below(3) == 0 {
            mac.run(r.below(30) as f64 / 100.0);
        }
    }
    mac.run(3.0);
    let context = || format!("seed {seed}: {}", trail.1.join(", "));
    assert_eq!(mac.manager.next_tick(), None, "never comes to rest: {}", context());
    let placed: usize = mac
        .manager
        .describe()
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|m| m["workspaces"].as_array().unwrap())
        .map(|w| w["windows"].as_array().unwrap().len())
        .sum();
    assert_eq!(placed + suspended.len(), open.len(), "windows went missing: {}", context());
    if let Some(id) = mac.manager.focused() {
        mac.act(&format!("window-focus {id}"));
        let display = mac.displays.iter().map(|d| d.frame.intersection_area(&mac.frames[&id])).fold(0.0, f64::max);
        let f = mac.frames[&id];
        assert!(display >= 0.4 * f.w * f.h, "window {id} at {f:?} is out of view: {}", context());
    }
}
