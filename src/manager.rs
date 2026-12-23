//! The window manager proper: a state machine that takes events and returns effects, with no platform code in it.
//!
//! macOS cannot hide single windows or let them leave the screen, so windows out of view are *parked*: columns scrolled
//! off the side keep a sliver at the display's edge, and windows on inactive workspaces keep one point in a corner.

use crate::action::{Action, Side, Target};
use crate::anim::Motion;
use crate::config::Config;
use crate::geometry::{DisplayId, Insets, Rect, WindowId};
use crate::strip::{Column, Dir, Strip, View, next_preset};
use crate::swipe::{self, SwipeTracker};
use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, Debug, PartialEq)]
pub struct Display {
    pub id: DisplayId,
    /// Stable across reconnects.
    pub key: String,
    pub frame: Rect,
    /// The frame less the menu bar and Dock.
    pub usable: Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WindowInfo {
    pub id: WindowId,
    pub pid: i32,
    pub app_id: String,
    pub title: String,
    pub frame: Rect,
    /// A dialog, or a window that cannot be resized.
    pub floating: bool,
}

#[derive(Clone, Debug)]
pub enum Event {
    /// The connected displays, primary first.
    Displays(Vec<Display>),
    Opened(WindowInfo),
    Closed(WindowId),
    /// Another tab of a native macOS tab group took the window's place.
    Replaced {
        old: WindowId,
        new: WindowInfo,
    },
    /// Minimized, hidden with its application, or in native fullscreen. `refocus` when macOS leaves focus nowhere.
    Suspended {
        id: WindowId,
        refocus: bool,
    },
    Resumed(WindowId),
    FrameChanged {
        id: WindowId,
        frame: Rect,
    },
    /// A placement finished and the application would not take the size asked for.
    Refused {
        id: WindowId,
        requested: Rect,
        actual: Rect,
    },
    Focused(WindowId),
    MouseDown,
    MouseUp {
        x: f64,
        y: f64,
    },
    SwipeBegin {
        x: f64,
        y: f64,
    },
    /// Finger travel in swipe units; right and down are positive.
    SwipeMove {
        dx: f64,
        dy: f64,
    },
    SwipeEnd {
        cancelled: bool,
    },
    Action(Action),
    Config(Box<Config>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// `settled` marks the last placement of an animation.
    Place {
        id: WindowId,
        frame: Rect,
        resize: bool,
        settled: bool,
    },
    Focus(WindowId),
    /// The active workspace is empty: take keyboard focus away from hidden windows.
    FocusNone,
    Close(WindowId),
    ToggleFullscreen(WindowId),
    Spawn(String),
    ReloadConfig,
    OpenSettings,
    Quit,
}

/// Focus changes within this time of our own request are its side effects.
const FOCUS_ECHO: f64 = 0.35;
/// After a close or a workspace switch, macOS may focus a window of the same application on a hidden workspace.
const FOCUS_GUARD: f64 = 0.4;
/// Frame changes this soon after a placement are its echo.
const FRAME_ECHO: f64 = 0.15;
/// How close the strip gets to its place before the window a swipe went to is focused, in points.
const ARRIVED: f64 = 24.0;
const REASSERT_LIMIT: u32 = 3;
/// macOS reports the focus of a new window a moment after the window. Until then, it has not found its place yet.
const ARRIVAL: f64 = 0.5;

#[derive(Debug)]
enum Presence {
    Hidden,
    Shown { x: Motion, y: Motion, w: f64, h: f64 },
}

#[derive(Debug)]
struct Window {
    info: WindowInfo,
    floating: bool,
    float_frame: Rect,
    presence: Presence,
    /// Last frame asked for, and whether as a settled one.
    sent: Option<(Rect, bool)>,
    sent_at: f64,
    /// What the application settled on instead.
    accepted: Option<Rect>,
    reasserts: u32,
    /// When it opened, until it first gets focus.
    arrived: Option<f64>,
    /// Where a suspended window returns to.
    suspended: Option<Slot>,
}

impl Window {
    /// The floating window is already at `frame`, put there by the user or its application.
    fn float_to(&mut self, frame: Rect, now: f64) {
        self.float_frame = frame;
        self.sent = Some((frame.rounded(), true));
        self.presence =
            Presence::Shown { x: Motion::rest(frame.x, now), y: Motion::rest(frame.y, now), w: frame.w, h: frame.h };
    }
}

#[derive(Clone, Debug)]
struct Slot {
    workspace: u64,
    column: usize,
    fraction: f64,
}

#[derive(Debug)]
struct Workspace {
    uid: u64,
    strip: Strip,
    floating: Vec<WindowId>,
    focus: Option<WindowId>,
    /// The disconnected display this workspace came from.
    home: Option<String>,
}

impl Workspace {
    fn is_empty(&self) -> bool {
        self.strip.is_empty() && self.floating.is_empty()
    }
    fn contains(&self, id: WindowId) -> bool {
        self.floating.contains(&id) || self.strip.locate(id).is_some()
    }
    fn ids(&self) -> impl Iterator<Item = WindowId> + '_ {
        self.strip.ids().chain(self.floating.iter().copied())
    }
    fn focused_column(&self) -> Option<usize> {
        self.focus.and_then(|id| self.strip.column_of(id))
    }
}

#[derive(Debug)]
struct Monitor {
    display: Display,
    workspaces: Vec<Workspace>,
    active: usize,
    previous: Option<u64>,
}

#[derive(Debug)]
struct Drag {
    id: WindowId,
    from: Rect,
    frame: Rect,
}

#[derive(Debug)]
struct Swipe {
    monitor: usize,
    workspace: u64,
    travel: (f64, f64),
    /// Set once the swipe has committed to a direction.
    horizontal: Option<bool>,
    tracker: SwipeTracker,
    start: f64,
    bounds: (f64, f64),
}

/// How windows get to a new arrangement.
#[derive(Clone, Copy, PartialEq)]
enum How {
    Animate,
    /// Animate, continuing at the speed a swipe was released with.
    Fling {
        monitor: usize,
        velocity: f64,
    },
    Jump,
}

pub struct Manager {
    config: Config,
    monitors: Vec<Monitor>,
    windows: BTreeMap<WindowId, Window>,
    focused_monitor: usize,
    /// Most recently focused last.
    history: Vec<WindowId>,
    next_uid: u64,
    now: f64,
    effects: Vec<Effect>,
    /// Focus requests not yet confirmed by macOS.
    pending_focus: VecDeque<(WindowId, f64)>,
    /// A focus change that arrived meanwhile, adopted if our request is never confirmed.
    unclaimed_focus: Option<WindowId>,
    /// A swipe moved focus, but macOS has not been asked yet. Heavy applications stand still for a tenth of a second
    /// when they are activated, so this waits until the strip has all but arrived.
    focus_waits: bool,
    guard_until: f64,
    /// A window in native fullscreen that has keyboard focus, on a Space of its own.
    away: Option<WindowId>,
    mouse_down: bool,
    /// A click focused a window: scroll it into view once the button is up, so it does not move under the pointer.
    reveal_on_release: bool,
    drag: Option<Drag>,
    swipe: Option<Swipe>,
}

impl Manager {
    pub fn new(config: Config) -> Self {
        Manager {
            config,
            monitors: Vec::new(),
            windows: BTreeMap::new(),
            focused_monitor: 0,
            history: Vec::new(),
            next_uid: 1,
            now: 0.0,
            effects: Vec::new(),
            pending_focus: VecDeque::new(),
            unclaimed_focus: None,
            focus_waits: false,
            guard_until: 0.0,
            away: None,
            mouse_down: false,
            reveal_on_release: false,
            drag: None,
            swipe: None,
        }
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    // ---- Entry points ---------------------------------------------------------------------------------------------

    /// Handles an event at time `now`, in seconds on any steady clock.
    pub fn handle(&mut self, event: Event, now: f64) -> Vec<Effect> {
        self.now = now;
        if let Event::Displays(displays) = event {
            self.set_displays(displays);
        } else if !self.monitors.is_empty() {
            self.dispatch(event);
        }
        self.catch_up_focus();
        self.place_windows();
        std::mem::take(&mut self.effects)
    }

    /// Advances animations and deadlines. Call while [`next_tick`](Self::next_tick) asks for it.
    pub fn tick(&mut self, now: f64) -> Vec<Effect> {
        self.now = now;
        if self.pending_focus.back().is_some_and(|(_, at)| now - at > FOCUS_ECHO) {
            self.pending_focus.clear();
            if let Some(id) = self.unclaimed_focus.take() {
                self.adopt_focus(id);
            }
        }
        self.catch_up_focus();
        self.place_windows();
        std::mem::take(&mut self.effects)
    }

    /// Seconds until the next tick is needed: 0 while anything moves, `None` when idle.
    pub fn next_tick(&self) -> Option<f64> {
        if self.windows.values().any(|w| matches!(w.sent, Some((_, false)) | None) && w.suspended.is_none()) {
            return Some(0.0);
        }
        let (_, at) = self.pending_focus.back()?;
        Some((at + FOCUS_ECHO - self.now).max(0.0) + 0.01)
    }

    /// Placements that bring every window back on screen, for quitting.
    pub fn release(&mut self) -> Vec<Effect> {
        let mut effects = Vec::new();
        for monitor in &self.monitors {
            let area = monitor.display.usable;
            for (n, id) in monitor.workspaces.iter().flat_map(|w| w.ids()).enumerate() {
                let frame = self.windows[&id].sent.map_or(self.windows[&id].info.frame, |(f, _)| f);
                let (w, h) = (frame.w.min(area.w), frame.h.min(area.h));
                let inside = frame.x >= area.x - 1.0
                    && frame.right() <= area.right() + 1.0
                    && frame.y >= area.y - 1.0
                    && frame.bottom() <= area.bottom() + 1.0;
                if !inside {
                    let step = (n % 10) as f64 * 24.0;
                    let x = (area.x + step).min(area.right() - w);
                    let y = (area.y + step).min(area.bottom() - h);
                    let frame = Rect::new(x, y, w, h).rounded();
                    effects.push(Effect::Place { id, frame, resize: true, settled: true });
                }
            }
        }
        effects
    }

    fn dispatch(&mut self, event: Event) {
        match event {
            Event::Displays(_) => unreachable!("handled by the caller"),
            Event::Opened(info) => self.open(info),
            Event::Closed(id) => self.close(id),
            Event::Replaced { old, new } => self.replace(old, new),
            Event::Suspended { id, refocus } => self.suspend(id, refocus),
            Event::Resumed(id) => self.resume(id),
            Event::FrameChanged { id, frame } => self.frame_changed(id, frame),
            Event::Refused { id, requested, actual } => self.refused(id, requested, actual),
            Event::Focused(id) => self.focus_reported(id),
            Event::MouseDown => {
                self.mouse_down = true;
                // Whatever gets focus from here on is the user's doing.
                self.pending_focus.clear();
                self.unclaimed_focus = None;
                self.focus_waits = false;
                self.guard_until = 0.0;
            }
            Event::MouseUp { x, y } => self.mouse_up(x, y),
            Event::SwipeBegin { x, y } => self.swipe_begin(x, y),
            Event::SwipeMove { dx, dy } => self.swipe_move(dx, dy),
            Event::SwipeEnd { cancelled } => self.swipe_end(cancelled),
            Event::Action(action) => self.act(action),
            Event::Config(config) => {
                self.config = *config;
                for m in 0..self.monitors.len() {
                    self.settle_strips(m);
                }
                self.arrange(How::Animate);
            }
        }
    }

    // ---- Lookup ---------------------------------------------------------------------------------------------------

    fn find(&self, id: WindowId) -> Option<(usize, usize)> {
        self.monitors
            .iter()
            .enumerate()
            .find_map(|(m, mon)| mon.workspaces.iter().position(|w| w.contains(id)).map(|w| (m, w)))
    }

    fn visible(&self, id: WindowId) -> bool {
        self.find(id).is_some_and(|(m, w)| self.monitors[m].active == w)
    }

    fn workspace(&self) -> &Workspace {
        let m = &self.monitors[self.focused_monitor];
        &m.workspaces[m.active]
    }

    fn workspace_mut(&mut self) -> &mut Workspace {
        let m = &mut self.monitors[self.focused_monitor];
        &mut m.workspaces[m.active]
    }

    pub fn focused(&self) -> Option<WindowId> {
        if self.monitors.is_empty() { None } else { self.workspace().focus }
    }

    /// The active workspace of the focused display, counted from 1, and how many that display has.
    pub fn workspace_position(&self) -> Option<(usize, usize)> {
        self.monitors.get(self.focused_monitor).map(|m| (m.active + 1, m.workspaces.len()))
    }

    fn monitor_at(&self, x: f64, y: f64) -> Option<usize> {
        self.monitors.iter().position(|m| m.display.frame.contains(x, y))
    }

    fn margins(&self) -> Insets {
        let (s, g) = (self.config.struts, self.config.gap);
        Insets { left: s.left + g, right: s.right + g, top: s.top + g, bottom: s.bottom + g }
    }

    fn view(&self, m: usize) -> View {
        let (area, pad) = (self.monitors[m].display.usable, self.margins());
        View {
            w: (area.w - pad.left - pad.right).max(1.0),
            h: (area.h - pad.top - pad.bottom).max(1.0),
            gap: self.config.gap,
            pad,
            center_underfull: self.config.center_underfull,
            center_focused: self.config.center_focused,
            default_fraction: self.config.default_fraction,
        }
    }

    fn new_workspace(&mut self) -> Workspace {
        self.next_uid += 1;
        Workspace { uid: self.next_uid, strip: Strip::default(), floating: Vec::new(), focus: None, home: None }
    }

    // ---- Displays -------------------------------------------------------------------------------------------------

    fn set_displays(&mut self, displays: Vec<Display>) {
        // Every display disappears for a moment when the Mac sleeps; keep the layout for when they return.
        if displays.is_empty() {
            return;
        }
        self.drop_swipe();
        self.drag = None;
        let focused_key = self.monitors.get(self.focused_monitor).map(|m| m.display.key.clone());
        let mut old: Vec<Monitor> = std::mem::take(&mut self.monitors);
        let mut moved: Vec<(WindowId, Rect)> = Vec::new();
        for display in displays {
            if let Some(i) = old.iter().position(|m| m.display.key == display.key) {
                let mut monitor = old.remove(i);
                if monitor.display.usable != display.usable {
                    moved.extend(
                        monitor.workspaces.iter().flat_map(|w| &w.floating).map(|id| (*id, monitor.display.usable)),
                    );
                }
                monitor.display = display;
                self.monitors.push(monitor);
            } else {
                let workspace = self.new_workspace();
                self.monitors.push(Monitor { display, workspaces: vec![workspace], active: 0, previous: None });
            }
        }
        // Workspaces of a disconnected display wait on the primary one.
        for gone in old {
            for mut workspace in gone.workspaces.into_iter().filter(|w| !w.is_empty()) {
                moved.extend(workspace.floating.iter().map(|id| (*id, gone.display.usable)));
                workspace.home.get_or_insert_with(|| gone.display.key.clone());
                self.monitors[0].workspaces.push(workspace);
            }
        }
        // And return when it is back.
        for m in 0..self.monitors.len() {
            let key = self.monitors[m].display.key.clone();
            for other in (0..self.monitors.len()).filter(|o| *o != m) {
                let source = &mut self.monitors[other];
                let active = source.workspaces[source.active].uid;
                let (back, stay): (Vec<_>, Vec<_>) =
                    std::mem::take(&mut source.workspaces).into_iter().partition(|w| w.home.as_ref() == Some(&key));
                source.workspaces = stay;
                let usable = source.display.usable;
                if source.workspaces.is_empty() {
                    let empty = self.new_workspace();
                    self.monitors[other].workspaces.push(empty);
                }
                let source = &mut self.monitors[other];
                source.active = source.workspaces.iter().position(|w| w.uid == active).unwrap_or(0);
                for mut workspace in back {
                    workspace.home = None;
                    moved.extend(workspace.floating.iter().map(|id| (*id, usable)));
                    self.monitors[m].workspaces.push(workspace);
                }
            }
            let monitor = &mut self.monitors[m];
            if monitor.workspaces[monitor.active].is_empty() {
                monitor.active = monitor.workspaces.iter().position(|w| !w.is_empty()).unwrap_or(monitor.active);
            }
            self.tidy(m);
        }
        for (id, from) in moved {
            if let Some((m, _)) = self.find(id) {
                self.carry_float(id, from, m);
            }
        }
        self.focused_monitor =
            self.monitors.iter().position(|m| Some(&m.display.key) == focused_key.as_ref()).unwrap_or(0);
        for m in 0..self.monitors.len() {
            self.settle_strips(m);
        }
        // macOS shuffles windows itself when displays change: place every one of them again.
        self.windows.values_mut().for_each(|w| w.sent = None);
        self.arrange(How::Jump);
    }

    /// Keeps a floating window's relative position when it changes display.
    fn carry_float(&mut self, id: WindowId, from: Rect, m: usize) {
        let to = self.monitors[m].display.usable;
        let window = self.windows.get_mut(&id).expect("floating window is known");
        let f = window.float_frame;
        let (w, h) = (f.w.min(to.w), f.h.min(to.h));
        let at = |pos: f64, size: f64, from: (f64, f64), to: (f64, f64), new: f64| {
            let share = ((pos - from.0) / (from.1 - size).max(1.0)).clamp(0.0, 1.0);
            to.0 + share * (to.1 - new)
        };
        let x = at(f.x, f.w, (from.x, from.w), (to.x, to.w), w);
        let y = at(f.y, f.h, (from.y, from.h), (to.y, to.h), h);
        window.float_frame = Rect::new(x, y, w, h).rounded();
    }

    /// Keeps exactly one empty workspace at the end, and no other except the active one.
    fn tidy(&mut self, m: usize) {
        let monitor = &mut self.monitors[m];
        let active = monitor.workspaces[monitor.active].uid;
        monitor.workspaces.retain(|w| !w.is_empty() || w.uid == active);
        if !monitor.workspaces.last().is_some_and(|w| w.is_empty()) {
            let empty = self.new_workspace();
            self.monitors[m].workspaces.push(empty);
        }
        let monitor = &mut self.monitors[m];
        monitor.active = monitor.workspaces.iter().position(|w| w.uid == active).expect("active workspace is kept");
    }

    /// Puts every strip of a display back in range after its viewport changed.
    fn settle_strips(&mut self, m: usize) {
        let v = self.view(m);
        for workspace in &mut self.monitors[m].workspaces {
            workspace.strip.clamp_scroll(&v);
            if let Some(c) = workspace.focused_column() {
                workspace.strip.reevaluate(c, &v);
            }
        }
    }

    // ---- Windows coming and going -----------------------------------------------------------------------------------

    fn open(&mut self, info: WindowInfo) {
        if self.windows.contains_key(&info.id) {
            return;
        }
        let rules = self.config.rules.iter().filter(|r| r.matches(&info.app_id, &info.title));
        let (mut manage, mut floating, mut workspace, mut fraction) = (true, info.floating, None, None);
        for rule in rules {
            manage = rule.manage.unwrap_or(manage);
            floating = rule.floating.unwrap_or(floating);
            workspace = rule.workspace.or(workspace);
            fraction = rule.fraction.or(fraction);
        }
        if !manage {
            return;
        }
        let (cx, cy) = info.frame.center();
        let m = self.monitor_at(cx, cy).unwrap_or(self.focused_monitor);
        let monitor = &self.monitors[m];
        let w = workspace.map_or(monitor.active, |n: usize| (n - 1).min(monitor.workspaces.len() - 1));
        let id = info.id;
        let window = Window {
            floating,
            float_frame: info.frame,
            info,
            presence: Presence::Hidden,
            sent: None,
            sent_at: f64::NEG_INFINITY,
            accepted: None,
            reasserts: 0,
            arrived: Some(self.now),
            suspended: None,
        };
        self.windows.insert(id, window);
        self.attach(id, m, w, fraction.unwrap_or(self.config.default_fraction), None);
        self.tidy(m);
        self.arrange(How::Animate);
    }

    /// The frame, moved inside the display's usable area when less than half of it would show.
    fn on_screen(&self, frame: Rect, m: usize) -> Rect {
        let area = self.monitors[m].display.usable;
        if frame.intersection_area(&area) * 2.0 >= frame.w * frame.h {
            return frame;
        }
        let (w, h) = (frame.w.min(area.w), frame.h.min(area.h));
        Rect::new(area.x + (area.w - w) / 2.0, area.y + (area.h - h) / 2.0, w, h).rounded()
    }

    /// Adds a window to a workspace, after the focused column unless told where. Does not focus it.
    fn attach(&mut self, id: WindowId, m: usize, w: usize, fraction: f64, column: Option<usize>) {
        let v = self.view(m);
        let floating = self.windows[&id].floating;
        // Its floating place may be on a display that is gone, or on the one it just left.
        let float_frame = self.on_screen(self.windows[&id].float_frame, m);
        self.windows.get_mut(&id).expect("window being attached is known").float_frame = float_frame;
        let anchor = self.history.iter().rev().copied();
        let workspace = &mut self.monitors[m].workspaces[w];
        if floating {
            workspace.floating.push(id);
            return;
        }
        let after = workspace
            .focused_column()
            .or_else(|| anchor.into_iter().find_map(|h| workspace.strip.column_of(h)))
            .map_or(workspace.strip.columns.len(), |c| c + 1);
        let index = column.unwrap_or(after).min(workspace.strip.columns.len());
        workspace.strip.insert(id, index, fraction);
        let focused = workspace.focused_column();
        workspace.strip.refit(focused, &v);
    }

    /// Takes a window out of its workspace and moves focus there to a survivor. Returns where it was.
    fn detach(&mut self, id: WindowId) -> Option<Slot> {
        let (m, w) = self.find(id)?;
        let v = self.view(m);
        let history = self.history.clone();
        let rank = |id: WindowId| history.iter().position(|h| *h == id).map_or(0, |r| r + 1);
        let workspace = &mut self.monitors[m].workspaces[w];
        let mut slot = Slot { workspace: workspace.uid, column: 0, fraction: v.default_fraction };
        let was_focused = workspace.focus == Some(id);
        if let Some(c) = workspace.strip.column_of(id) {
            slot.column = c;
            slot.fraction = workspace.strip.columns[c].base_fraction();
            let removed = workspace.strip.remove(id, &v);
            if !was_focused {
                let focused = workspace.focused_column();
                workspace.strip.refit(focused, &v);
                return Some(slot);
            }
            workspace.strip.clamp_scroll(&v);
            let strip = &mut workspace.strip;
            workspace.focus = match removed {
                None => Some(strip.columns[c].active_id()),
                Some(_) => {
                    // The nearer neighbor, or of two the one used last.
                    let right = strip.columns.get(c).map(|col| (c, col.active_id()));
                    let left = c.checked_sub(1).and_then(|l| strip.columns.get(l).map(|col| (l, col.active_id())));
                    let survivor = match (left, right) {
                        (Some(l), Some(r)) => Some(if rank(l.1) > rank(r.1) { l } else { r }),
                        (l, r) => l.or(r),
                    };
                    if let Some((i, _)) = survivor {
                        // The removed column sat right of a left survivor and left of a right one.
                        let came_from = if i < c { i + 1 } else { 0 };
                        strip.reevaluate_after_removal(i, came_from, &v);
                    }
                    survivor.map(|(_, id)| id).or(workspace.floating.last().copied())
                }
            };
        } else {
            workspace.floating.retain(|f| *f != id);
            if was_focused {
                workspace.focus = workspace.ids().max_by_key(|id| rank(*id));
            }
        }
        if was_focused && m == self.focused_monitor && w == self.monitors[m].active {
            self.guard_until = self.now + FOCUS_GUARD;
            self.request_focus();
        }
        Some(slot)
    }

    fn close(&mut self, id: WindowId) {
        let Some((m, _)) = self.find(id) else {
            self.forget(id);
            return;
        };
        self.detach(id);
        self.forget(id);
        self.tidy(m);
        self.arrange(How::Animate);
    }

    fn forget(&mut self, id: WindowId) {
        self.windows.remove(&id);
        self.history.retain(|h| *h != id);
        self.pending_focus.retain(|(p, _)| *p != id);
        self.unclaimed_focus.take_if(|u| *u == id);
        self.away.take_if(|a| *a == id);
        self.drag.take_if(|d| d.id == id);
    }

    fn replace(&mut self, old: WindowId, new: WindowInfo) {
        let Some((m, w)) = self.find(old).filter(|_| !self.windows.contains_key(&new.id)) else {
            return self.open(new);
        };
        let id = new.id;
        let workspace = &mut self.monitors[m].workspaces[w];
        workspace.strip.replace(old, id);
        workspace.floating.iter_mut().filter(|f| **f == old).for_each(|f| *f = id);
        workspace.focus = workspace.focus.map(|f| if f == old { id } else { f });
        self.history.iter_mut().filter(|h| **h == old).for_each(|h| *h = id);
        self.pending_focus.iter_mut().filter(|p| p.0 == old).for_each(|p| p.0 = id);
        self.drag.take_if(|d| d.id == old);
        let mut window = self.windows.remove(&old).expect("window in a workspace is known");
        window.info = new;
        window.sent = None;
        window.accepted = None;
        self.windows.insert(id, window);
    }

    fn suspend(&mut self, id: WindowId, refocus: bool) {
        let Some((m, _)) = self.find(id) else { return };
        let slot = if refocus {
            self.detach(id)
        } else {
            let focused = self.focused() == Some(id);
            let slot = self.detach_quietly(id);
            if focused {
                self.away = Some(id);
                self.guard_until = 0.0;
            }
            slot
        };
        let window = self.windows.get_mut(&id).expect("window in a workspace is known");
        window.suspended = slot;
        window.presence = Presence::Hidden;
        self.drag.take_if(|d| d.id == id);
        self.tidy(m);
        self.arrange(How::Animate);
    }

    fn resume(&mut self, id: WindowId) {
        let Some(slot) = self.windows.get_mut(&id).and_then(|w| w.suspended.take()) else { return };
        self.windows.get_mut(&id).expect("just found").sent = None;
        let home = self
            .monitors
            .iter()
            .enumerate()
            .find_map(|(m, mon)| mon.workspaces.iter().position(|w| w.uid == slot.workspace).map(|w| (m, w)));
        let (m, w) = home.unwrap_or((self.focused_monitor, self.monitors[self.focused_monitor].active));
        self.attach(id, m, w, slot.fraction, home.map(|_| slot.column));
        self.tidy(m);
        if self.away.take_if(|a| *a == id).is_some() {
            // Back from fullscreen, still with keyboard focus.
            self.select(id, None, true);
        }
        self.arrange(How::Animate);
    }

    // ---- Focus ----------------------------------------------------------------------------------------------------

    /// Asks macOS to focus whatever the active workspace has focused.
    fn request_focus(&mut self) {
        self.away = None;
        self.focus_waits = false;
        match self.workspace().focus {
            Some(id) => {
                self.touch(id);
                self.pending_focus.push_back((id, self.now));
                self.unclaimed_focus = None;
                self.effects.push(Effect::Focus(id));
            }
            None => {
                self.pending_focus.clear();
                self.effects.push(Effect::FocusNone);
            }
        }
    }

    /// Makes up for the focus request a swipe put off, once the strip is nearly where it is going.
    fn catch_up_focus(&mut self) {
        if !self.focus_waits || self.swipe.is_some() || self.monitors.is_empty() {
            return;
        }
        let m = self.focused_monitor;
        let left = self.presented_scroll(m) - self.workspace().strip.scroll();
        if left.abs() < ARRIVED {
            self.request_focus();
        }
    }

    fn touch(&mut self, id: WindowId) {
        self.history.retain(|h| *h != id);
        self.history.push(id);
    }

    /// Points the model at a window: display, workspace, column and row. `previous` is as in [`Strip::activate`].
    fn select(&mut self, id: WindowId, previous: Option<usize>, reveal: bool) {
        let Some((m, w)) = self.find(id) else { return };
        let v = self.view(m);
        self.focused_monitor = m;
        if self.monitors[m].active != w {
            self.show_workspace(m, w);
        }
        self.touch(id);
        let monitor = &mut self.monitors[m];
        let workspace = &mut monitor.workspaces[monitor.active];
        workspace.focus = Some(id);
        if let Some((c, r)) = workspace.strip.locate(id) {
            workspace.strip.columns[c].active = r;
            if reveal {
                workspace.strip.activate(c, previous, &v);
            }
        }
    }

    fn focus(&mut self, id: WindowId) {
        self.select(id, None, true);
        self.request_focus();
        self.arrange(How::Animate);
    }

    fn focus_reported(&mut self, id: WindowId) {
        if let Some(i) = self.pending_focus.iter().position(|(p, _)| *p == id) {
            self.pending_focus.drain(..=i);
            self.unclaimed_focus = None;
            return;
        }
        if self.find(id).is_none() {
            self.away = self.windows.contains_key(&id).then_some(id);
            self.focus_waits = false;
            return;
        }
        self.away = None;
        if !self.pending_focus.is_empty() {
            // Activating an application reports its previous window first. Wait for the one we asked for.
            self.unclaimed_focus = Some(id);
            return;
        }
        if self.now < self.guard_until && !self.visible(id) {
            // macOS picked another window of the application, on a workspace nobody asked for.
            self.request_focus();
            return;
        }
        self.adopt_focus(id);
    }

    /// Focus changed outside our control: a click, the app switcher, the Dock, or the application itself.
    fn adopt_focus(&mut self, id: WindowId) {
        self.focus_waits = false;
        if self.focused() == Some(id) || self.find(id).is_none() {
            return;
        }
        self.reveal_on_release = self.mouse_down;
        self.select(id, None, !self.mouse_down);
        if !self.mouse_down {
            self.arrange(How::Animate);
        }
        if let Some(window) = self.windows.get_mut(&id) {
            window.arrived = None;
        }
    }

    fn show_workspace(&mut self, m: usize, w: usize) {
        self.drop_swipe();
        self.drag = None;
        let monitor = &mut self.monitors[m];
        monitor.previous = Some(monitor.workspaces[monitor.active].uid);
        monitor.active = w;
        self.guard_until = self.now + FOCUS_GUARD;
        self.tidy(m);
    }

    fn switch_workspace(&mut self, target: Target) {
        let m = self.focused_monitor;
        if let Some(w) = self.resolve(m, target).filter(|w| *w != self.monitors[m].active) {
            self.show_workspace(m, w);
            self.request_focus();
            self.arrange(How::Animate);
        }
    }

    fn resolve(&self, m: usize, target: Target) -> Option<usize> {
        let monitor = &self.monitors[m];
        match target {
            Target::Index(n) => Some((n - 1).min(monitor.workspaces.len() - 1)),
            Target::Next => Dir::Next.step(monitor.active, monitor.workspaces.len()),
            Target::Previous => Dir::Prev.step(monitor.active, monitor.workspaces.len()),
        }
    }

    // ---- Actions --------------------------------------------------------------------------------------------------

    fn act(&mut self, action: Action) {
        match action {
            Action::Spawn(command) => self.effects.push(Effect::Spawn(command)),
            Action::ConfigReload => self.effects.push(Effect::ReloadConfig),
            Action::SettingsOpen => self.effects.push(Effect::OpenSettings),
            Action::Quit => self.effects.push(Effect::Quit),
            Action::WorkspaceSwitch(target) => self.switch_workspace(target),
            Action::WorkspaceLast => {
                let monitor = &self.monitors[self.focused_monitor];
                if let Some(w) = monitor.workspaces.iter().position(|w| Some(w.uid) == monitor.previous) {
                    self.switch_workspace(Target::Index(w + 1));
                }
            }
            Action::OutputFocus(side) => {
                self.focus_output(side);
            }
            Action::FocusWindow(id) => {
                if self.find(id).is_some() {
                    self.focus(id);
                }
            }
            Action::FocusLast => {
                let current = self.focused();
                let last = self.history.iter().rev().copied().find(|h| Some(*h) != current && self.find(*h).is_some());
                if let Some(id) = last {
                    self.focus(id);
                }
            }
            Action::FocusSide(side) => {
                self.focus_side(side);
            }
            Action::FocusOrOutput(side) => {
                if !self.focus_side(side) {
                    self.focus_output(side);
                }
            }
            Action::FocusOrWorkspace(side) => {
                if !self.focus_side(side) {
                    self.switch_workspace(if side == Side::Up { Target::Previous } else { Target::Next });
                }
            }
            Action::ColumnFocusEnd(dir) => {
                let columns = &self.workspace().strip.columns;
                let end = if dir == Dir::Prev { columns.first() } else { columns.last() };
                if let Some(id) = end.map(Column::active_id) {
                    self.focus(id);
                }
            }
            Action::LayoutScroll(dir) => {
                let (m, step) = (self.focused_monitor, self.config.scroll_step);
                let v = self.view(m);
                let strip = &mut self.workspace_mut().strip;
                let by = if dir == Dir::Next { step } else { -step };
                strip.set_scroll((strip.scroll() + by).clamp(0.0, strip.max_scroll(&v)));
                self.arrange(How::Animate);
            }
            Action::Close | Action::ToggleFullscreen if self.away.is_some() => {
                // The strip still has a focused window, but it is not the one on screen.
                let id = self.away.expect("just checked");
                let close = action == Action::Close;
                self.effects.push(if close { Effect::Close(id) } else { Effect::ToggleFullscreen(id) });
            }
            other => {
                if let Some(id) = self.focused() {
                    self.act_on(id, other);
                }
            }
        }
    }

    /// Actions on the focused window.
    fn act_on(&mut self, id: WindowId, action: Action) {
        let m = self.focused_monitor;
        let v = self.view(m);
        let floating = self.windows[&id].floating;
        match action {
            Action::Close => return self.effects.push(Effect::Close(id)),
            Action::ToggleFullscreen => return self.effects.push(Effect::ToggleFullscreen(id)),
            Action::ToggleFloating => return self.toggle_floating(id),
            Action::FocusStep(dir) => {
                let ids: Vec<_> = self.workspace().ids().collect();
                let at = ids.iter().position(|i| *i == id).expect("focused window is in its workspace");
                let next = if dir == Dir::Next { at + 1 } else { at + ids.len() - 1 } % ids.len();
                return self.focus(ids[next]);
            }
            Action::FocusSwitchFloating => {
                let here = |h: &WindowId| self.workspace().contains(*h) && self.windows[h].floating != floating;
                if let Some(other) = self.history.iter().rev().copied().find(here) {
                    self.focus(other);
                }
                return;
            }
            Action::WindowToWorkspace { target, follow } => return self.send_to_workspace(id, false, target, follow),
            Action::ColumnToWorkspace(target) => return self.send_to_workspace(id, true, target, true),
            Action::WindowToOutput(side) => return self.send_to_output(id, false, side),
            Action::ColumnToOutput(side) => return self.send_to_output(id, true, side),
            Action::WindowMoveOrWorkspace(side) => {
                if !self.move_window(id, side) {
                    let target = if side == Side::Up { Target::Previous } else { Target::Next };
                    self.send_to_workspace(id, false, target, true);
                }
                return;
            }
            Action::WindowMove(side) => {
                self.move_window(id, side);
                return;
            }
            _ if floating => return self.resize_float(id, &action),
            _ => {}
        }

        let presets = self.config.presets.clone();
        let strip = &mut self.workspace_mut().strip;
        let (c, _) = strip.locate(id).expect("tiled window is in the strip");
        match action {
            Action::ColumnMove(_) | Action::ColumnMoveToEnd(_) => {
                let last = strip.columns.len() - 1;
                let to = match action {
                    Action::ColumnMove(dir) => dir.step(c, last + 1).unwrap_or(c),
                    Action::ColumnMoveToEnd(Dir::Prev) => 0,
                    _ => last,
                };
                if to != c {
                    strip.move_column(c, to);
                    strip.activate(to, Some(c), &v);
                }
            }
            Action::ColumnCenter => strip.center(c, &v),
            Action::Consume(dir) => {
                if strip.consume(id, dir, &v) {
                    self.follow(id, c);
                }
            }
            Action::ConsumeFrom(dir) => {
                if strip.consume_from(id, dir, &v) {
                    self.follow(id, c);
                }
            }
            Action::ConsumeOrExpel(dir) => {
                if strip.expel(id, dir, &v) || strip.consume(id, dir, &v) {
                    self.follow(id, c);
                }
            }
            Action::WindowSwap(side) => {
                let moved = match side {
                    Side::Up => strip.move_row(id, Dir::Prev),
                    Side::Down => strip.move_row(id, Dir::Next),
                    Side::Left | Side::Right => {
                        let dir = if side == Side::Left { Dir::Prev } else { Dir::Next };
                        let other = dir.step(c, strip.columns.len()).map(|n| strip.columns[n].active_id());
                        other.is_some_and(|other| strip.swap(id, other))
                    }
                };
                if moved {
                    self.follow(id, c);
                }
            }
            Action::CyclePrimary(dir) => {
                let fraction = next_preset(&presets, strip.columns[c].fraction, dir);
                strip.set_fraction(c, fraction);
                strip.reevaluate(c, &v);
            }
            Action::ModifyPrimary(delta) => {
                let fraction = strip.steppable_fraction(c, &v) + delta;
                strip.set_fraction(c, fraction);
                strip.reevaluate(c, &v);
            }
            Action::SetPrimary(fraction) => {
                strip.set_fraction(c, fraction);
                strip.reevaluate(c, &v);
            }
            Action::CycleSecondary(dir) => {
                let current = strip.height_fraction(id).unwrap_or(1.0);
                strip.set_height_fraction(id, next_preset(&presets, current, dir));
            }
            Action::ModifySecondary(delta) => {
                let current = strip.height_fraction(id).unwrap_or(1.0);
                strip.set_height_fraction(id, current + delta);
            }
            Action::SetSecondary(fraction) => {
                strip.set_height_fraction(id, fraction);
            }
            Action::ToggleMaximize => {
                if strip.columns[c].edges {
                    strip.toggle_edges(c, &v);
                } else {
                    strip.toggle_maximize(c);
                    strip.reevaluate(c, &v);
                }
            }
            Action::ToggleMaximizeToEdges => strip.toggle_edges(c, &v),
            _ => unreachable!("handled above"),
        }
        self.arrange(How::Animate);
    }

    /// Keeps the strip on a focused window that just changed column.
    fn follow(&mut self, id: WindowId, previous: usize) {
        self.select(id, Some(previous), true);
    }

    fn focus_side(&mut self, side: Side) -> bool {
        let workspace = self.workspace();
        let strip = &workspace.strip;
        let Some((c, r)) = workspace.focus.and_then(|id| strip.locate(id)) else {
            // From a floating window or nothing, any direction returns to the strip.
            let last = self.history.iter().rev().copied().find(|h| strip.locate(*h).is_some());
            let Some(id) = last.or_else(|| strip.ids().next()) else { return false };
            self.focus(id);
            return true;
        };
        let target = match side {
            Side::Left | Side::Right => {
                let dir = if side == Side::Left { Dir::Prev } else { Dir::Next };
                dir.step(c, strip.columns.len()).map(|n| strip.columns[n].active_id())
            }
            Side::Up | Side::Down => {
                let dir = if side == Side::Up { Dir::Prev } else { Dir::Next };
                dir.step(r, strip.columns[c].rows.len()).map(|n| strip.columns[c].rows[n].id)
            }
        };
        if let Some(id) = target {
            self.focus(id);
        }
        target.is_some()
    }

    fn output(&self, side: Side) -> Option<usize> {
        let (x, y) = self.monitors[self.focused_monitor].display.frame.center();
        let distance = |m: &Monitor| {
            let (dx, dy) = (m.display.frame.center().0 - x, m.display.frame.center().1 - y);
            let (along, across) = match side {
                Side::Left => (-dx, dy),
                Side::Right => (dx, dy),
                Side::Up => (-dy, dx),
                Side::Down => (dy, dx),
            };
            (along > 0.0 && along >= across.abs() * 0.5).then_some(along + across.abs())
        };
        let candidates = self.monitors.iter().enumerate().filter_map(|(i, m)| distance(m).map(|d| (i, d)));
        candidates.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i)
    }

    fn focus_output(&mut self, side: Side) -> bool {
        let Some(m) = self.output(side) else { return false };
        self.focused_monitor = m;
        self.request_focus();
        true
    }

    /// Moves a tile inside the strip, or a floating window to an edge. False when it is already there.
    fn move_window(&mut self, id: WindowId, side: Side) -> bool {
        let m = self.focused_monitor;
        let v = self.view(m);
        if self.windows[&id].floating {
            let (area, pad) = (self.monitors[m].display.usable, self.margins());
            let window = self.windows.get_mut(&id).expect("focused window is known");
            let before = window.float_frame;
            match side {
                Side::Left => window.float_frame.x = area.x + pad.left,
                Side::Right => window.float_frame.x = area.right() - pad.right - before.w,
                Side::Up => window.float_frame.y = area.y + pad.top,
                Side::Down => window.float_frame.y = area.bottom() - pad.bottom - before.h,
            }
            let moved = window.float_frame != before;
            self.arrange(How::Animate);
            return moved;
        }
        let strip = &mut self.workspace_mut().strip;
        let (c, _) = strip.locate(id).expect("tiled window is in the strip");
        let moved = match side {
            Side::Up => strip.move_row(id, Dir::Prev),
            Side::Down => strip.move_row(id, Dir::Next),
            Side::Left | Side::Right => {
                let dir = if side == Side::Left { Dir::Prev } else { Dir::Next };
                let to = dir.step(c, strip.columns.len());
                if let Some(to) = to {
                    strip.move_column(c, to);
                    strip.activate(to, Some(c), &v);
                }
                to.is_some()
            }
        };
        self.arrange(How::Animate);
        moved
    }

    fn resize_float(&mut self, id: WindowId, action: &Action) {
        let area = self.monitors[self.focused_monitor].display.usable;
        let presets = &self.config.presets;
        let f = self.windows[&id].float_frame;
        let (w, h) = (f.w / area.w, f.h / area.h);
        let (w, h) = match action {
            Action::CyclePrimary(dir) => (next_preset(presets, w, *dir), h),
            Action::ModifyPrimary(delta) => (w + delta, h),
            Action::SetPrimary(fraction) => (*fraction, h),
            Action::CycleSecondary(dir) => (w, next_preset(presets, h, *dir)),
            Action::ModifySecondary(delta) => (w, h + delta),
            Action::SetSecondary(fraction) => (w, *fraction),
            Action::ColumnCenter => (w, h),
            _ => return,
        };
        let (w, h) = (area.w * w.clamp(0.1, 1.0), area.h * h.clamp(0.1, 1.0));
        let (cx, cy) = if *action == Action::ColumnCenter { area.center() } else { f.center() };
        let x = (cx - w / 2.0).clamp(area.x, area.right() - w);
        let y = (cy - h / 2.0).clamp(area.y, area.bottom() - h);
        self.windows.get_mut(&id).expect("focused window is known").float_frame = Rect::new(x, y, w, h).rounded();
        self.arrange(How::Animate);
    }

    fn toggle_floating(&mut self, id: WindowId) {
        let (m, w) = self.find(id).expect("focused window is in a workspace");
        let area = self.monitors[m].display.usable;
        let window = &self.windows[&id];
        let floating = !window.floating;
        let first_time = floating && window.float_frame.near(&window.info.frame, 2.0);
        // A window that never floated gets a size of its own, or it would look tiled still.
        let (fw, fh) = (window.info.frame.w.min(area.w * 0.6), window.info.frame.h.min(area.h * 0.7));
        let slot = self.detach_quietly(id);
        let window = self.windows.get_mut(&id).expect("focused window is known");
        window.floating = floating;
        if first_time || (floating && window.float_frame.w >= area.w * 0.95) {
            window.float_frame =
                Rect::new(area.x + (area.w - fw) / 2.0, area.y + (area.h - fh) / 2.0, fw, fh).rounded();
        }
        let fraction = slot.filter(|_| floating).map_or(self.config.default_fraction, |s| s.fraction);
        self.attach(id, m, w, fraction, None);
        self.select(id, None, true);
        self.request_focus();
        self.arrange(How::Animate);
    }

    /// Detaches a window that stays focused, without asking macOS to focus the survivor in between.
    fn detach_quietly(&mut self, id: WindowId) -> Option<Slot> {
        let (effects, pending) = (self.effects.len(), self.pending_focus.len());
        let slot = self.detach(id);
        self.effects.truncate(effects);
        self.pending_focus.truncate(pending);
        slot
    }

    /// Takes the focused window, or the whole column around it, out of its workspace.
    fn lift(&mut self, id: WindowId, whole: bool) -> Vec<Column> {
        let (m, w) = self.find(id).expect("focused window is in a workspace");
        let v = self.view(m);
        let strip = &self.monitors[m].workspaces[w].strip;
        let Some((c, r)) = strip.locate(id) else {
            self.detach(id);
            return Vec::new();
        };
        let mut column = strip.columns[c].clone();
        if !whole && column.rows.len() > 1 {
            let mut alone = Strip::default();
            alone.insert(id, 0, column.rows[r].remembered.unwrap_or(v.default_fraction));
            column = alone.columns.remove(0);
        }
        // Detach the focused window last, so that focus passes to a neighbor rather than along the column.
        let others: Vec<_> = column.rows.iter().map(|row| row.id).filter(|o| *o != id).collect();
        others.into_iter().chain([id]).for_each(|o| {
            self.detach(o);
        });
        vec![column]
    }

    fn drop_into(&mut self, id: WindowId, lifted: Vec<Column>, m: usize, w: usize, follow: bool) {
        let v = self.view(m);
        if lifted.is_empty() {
            self.attach(id, m, w, v.default_fraction, None);
        }
        let workspace = &mut self.monitors[m].workspaces[w];
        for column in lifted {
            let at = workspace.focused_column().map_or(workspace.strip.columns.len(), |c| c + 1);
            workspace.strip.insert_column(at, column);
        }
        if follow || workspace.focus.is_none() {
            workspace.focus = Some(id);
        }
        if let Some(c) = workspace.focused_column() {
            workspace.strip.activate(c, None, &v);
        }
    }

    fn send_to_workspace(&mut self, id: WindowId, whole: bool, target: Target, follow: bool) {
        let m = self.focused_monitor;
        let Some(w) = self.resolve(m, target).filter(|w| *w != self.monitors[m].active) else { return };
        let lifted = self.lift(id, whole);
        self.drop_into(id, lifted, m, w, follow);
        if follow {
            self.show_workspace(m, w);
            self.effects.retain(|e| !matches!(e, Effect::Focus(_) | Effect::FocusNone));
            self.pending_focus.clear();
            self.request_focus();
        } else {
            self.tidy(m);
        }
        self.arrange(How::Animate);
    }

    fn send_to_output(&mut self, id: WindowId, whole: bool, side: Side) {
        let (from, Some(to)) = (self.focused_monitor, self.output(side)) else { return };
        self.move_to_monitor(id, whole, from, to);
    }

    fn move_to_monitor(&mut self, id: WindowId, whole: bool, from: usize, to: usize) {
        let usable = self.monitors[from].display.usable;
        let lifted = self.lift(id, whole);
        if lifted.is_empty() {
            self.carry_float(id, usable, to);
        }
        self.drop_into(id, lifted, to, self.monitors[to].active, true);
        self.tidy(from);
        self.tidy(to);
        self.effects.retain(|e| !matches!(e, Effect::Focus(_) | Effect::FocusNone));
        self.pending_focus.clear();
        self.focused_monitor = to;
        self.request_focus();
        self.arrange(How::Animate);
    }

    // ---- Mouse ----------------------------------------------------------------------------------------------------

    fn frame_changed(&mut self, id: WindowId, frame: Rect) {
        let shown = self.visible(id);
        let now = self.now;
        let Some(window) = self.windows.get_mut(&id).filter(|w| w.suspended.is_none()) else { return };
        window.info.frame = frame;
        if let Some(drag) = self.drag.as_mut().filter(|d| d.id == id) {
            drag.frame = frame;
            return;
        }
        let Some((sent, true)) = window.sent else { return };
        if now - window.sent_at < FRAME_ECHO || frame.near(&sent, 2.0) {
            return;
        }
        if shown && self.mouse_down {
            self.drag = Some(Drag { id, from: window.accepted.unwrap_or(sent), frame });
        } else if shown && window.floating {
            window.float_to(frame, now);
        } else if window.accepted.is_none_or(|a| !frame.near(&a, 2.0)) && now - window.sent_at > 2.0 * FRAME_ECHO {
            // The application moved itself. Put it back, but do not fight one that insists.
            if now - window.sent_at > 5.0 {
                window.reasserts = 0;
            }
            if window.reasserts < REASSERT_LIMIT {
                window.reasserts += 1;
                window.sent = None;
            }
        }
    }

    fn refused(&mut self, id: WindowId, requested: Rect, actual: Rect) {
        let Some((m, w)) = self.find(id) else { return };
        let v = self.view(m);
        let window = self.windows.get_mut(&id).expect("window in a workspace is known");
        if window.sent.is_none_or(|(sent, _)| sent != requested) {
            return; // About a placement that has been superseded.
        }
        window.accepted = Some(actual);
        window.info.frame = actual;
        if window.floating {
            // It is larger than asked for: keep it from hanging over the display's edge.
            let area = self.monitors[m].display.usable;
            let x = actual.x.min(area.right() - actual.w).max(area.x);
            let y = actual.y.min(area.bottom() - actual.h).max(area.y);
            if self.monitors[m].active == w {
                window.float_frame = Rect { x, y, ..actual };
                self.arrange(How::Animate);
            }
            return;
        }
        let wider = (actual.w > requested.w + 2.0).then_some(actual.w);
        let taller = (actual.h > requested.h + 2.0).then_some(actual.h);
        if wider.is_none() && taller.is_none() {
            return;
        }
        let workspace = &mut self.monitors[m].workspaces[w];
        workspace.strip.learn_minimum(id, wider, taller);
        match workspace.focused_column() {
            Some(c) => workspace.strip.reevaluate(c, &v),
            None => workspace.strip.clamp_scroll(&v),
        }
        self.arrange(How::Animate);
    }

    fn mouse_up(&mut self, x: f64, y: f64) {
        self.mouse_down = false;
        let reveal = std::mem::take(&mut self.reveal_on_release);
        let Some(drag) = self.drag.take() else {
            if let Some(id) = self.focused().filter(|_| reveal) {
                self.select(id, None, true);
                self.arrange(How::Animate);
            }
            return;
        };
        let id = drag.id;
        let Some((m, _)) = self.find(id) else { return };
        let window = self.windows.get_mut(&id).expect("window in a workspace is known");
        window.sent = None;
        if window.floating {
            let (cx, cy) = drag.frame.center();
            if let Some(to) = self.monitor_at(cx, cy).filter(|to| *to != m) {
                self.move_to_monitor(id, false, m, to);
            }
            // Dropped by hand: leave it exactly where it is.
            self.windows.get_mut(&id).expect("still known").float_to(drag.frame, self.now);
            return;
        }
        // Start the animation back into the strip from where the window was let go.
        window.presence = Presence::Hidden;
        if !drag.frame.same_size(&drag.from, 2.0) {
            self.finish_resize(&drag, m);
        } else {
            self.finish_move(id, x, y, m);
        }
    }

    fn finish_resize(&mut self, drag: &Drag, m: usize) {
        let v = self.view(m);
        let monitor = &mut self.monitors[m];
        let strip = &mut monitor.workspaces[monitor.active].strip;
        let Some((c, _)) = strip.locate(drag.id) else { return };
        if (drag.frame.w - drag.from.w).abs() > 2.0 {
            strip.set_width(c, drag.frame.w, &v);
        }
        if (drag.frame.h - drag.from.h).abs() > 2.0 {
            let gaps = v.gap * (strip.columns[c].rows.len() as f64 - 1.0);
            strip.set_height_fraction(drag.id, drag.frame.h / (v.h - gaps).max(1.0));
        }
        self.select(drag.id, None, true);
        self.arrange(How::Animate);
    }

    /// Drops a dragged tile: onto the middle of a column to stack it there, near a side or in a gap for a new column.
    fn finish_move(&mut self, id: WindowId, x: f64, y: f64, from: usize) {
        enum Drop {
            Beside { anchor: WindowId, after: bool },
            Stack { anchor: WindowId, below: bool },
            Alone,
        }
        let to = self.monitor_at(x, y).unwrap_or(from);
        let v = self.view(to);
        let origin = self.viewport(to);
        let monitor = &self.monitors[to];
        let strip = &monitor.workspaces[monitor.active].strip;
        let px = x - origin.x + strip.scroll();
        let count = strip.columns.len();
        let hit = (0..count).find(|i| px < strip.x(*i, &v) + strip.width(*i, &v) + v.gap / 2.0);
        let drop = match hit.or(count.checked_sub(1)) {
            None => Drop::Alone,
            Some(i) => {
                let column = &strip.columns[i];
                let share = (px - strip.x(i, &v)) / strip.width(i, &v);
                let rows: Vec<_> = column.rows.iter().map(|r| r.id).filter(|r| *r != id).collect();
                if rows.is_empty() {
                    // Let go over its own place.
                    self.select(id, None, true);
                    return self.arrange(How::Animate);
                }
                if !(0.25..=0.75).contains(&share) {
                    Drop::Beside { anchor: rows[0], after: share > 0.5 }
                } else {
                    let frames = strip.frames(&v);
                    let middle = |r: &WindowId| {
                        frames.iter().find(|(f, _)| f == r).map_or(0.0, |(_, f)| origin.y + f.y + f.h / 2.0)
                    };
                    let nearest =
                        |a: &&WindowId, b: &&WindowId| (middle(a) - y).abs().total_cmp(&(middle(b) - y).abs());
                    let anchor = *rows.iter().min_by(nearest).expect("rows is not empty");
                    Drop::Stack { anchor, below: y > middle(&anchor) }
                }
            }
        };
        let fraction = self.find(id).and_then(|(m, w)| {
            let strip = &self.monitors[m].workspaces[w].strip;
            strip.column_of(id).map(|c| strip.columns[c].base_fraction())
        });
        self.detach_quietly(id);
        let monitor = &mut self.monitors[to];
        let strip = &mut monitor.workspaces[monitor.active].strip;
        let place = |anchor| strip.locate(anchor).expect("anchor stays in the strip");
        match drop {
            Drop::Alone => strip.insert(id, 0, fraction.unwrap_or(v.default_fraction)),
            Drop::Beside { anchor, after } => {
                let at = place(anchor).0 + usize::from(after);
                strip.insert(id, at, fraction.unwrap_or(v.default_fraction));
            }
            Drop::Stack { anchor, below } => {
                let (c, r) = place(anchor);
                strip.insert_row(id, c, r + usize::from(below));
            }
        }
        self.tidy(from);
        self.tidy(to);
        self.select(id, None, true);
        self.request_focus();
        self.arrange(How::Animate);
    }

    // ---- Swipes ---------------------------------------------------------------------------------------------------

    fn swipe_begin(&mut self, x: f64, y: f64) {
        self.drop_swipe();
        if self.mouse_down {
            return;
        }
        let monitor = self.monitor_at(x, y).unwrap_or(self.focused_monitor);
        let mon = &self.monitors[monitor];
        self.swipe = Some(Swipe {
            monitor,
            workspace: mon.workspaces[mon.active].uid,
            travel: (0.0, 0.0),
            horizontal: None,
            tracker: SwipeTracker::default(),
            start: 0.0,
            bounds: (0.0, 0.0),
        });
    }

    /// Ends a swipe whose workspace is going away, leaving its strip in range.
    fn drop_swipe(&mut self) {
        let Some(swipe) = self.swipe.take().filter(|s| s.monitor < self.monitors.len()) else { return };
        let v = self.view(swipe.monitor);
        let workspaces = &mut self.monitors[swipe.monitor].workspaces;
        if let Some(workspace) = workspaces.iter_mut().find(|w| w.uid == swipe.workspace) {
            workspace.strip.clamp_scroll(&v);
        }
    }

    /// The scroll offset on screen right now, mid-animation included.
    fn presented_scroll(&self, m: usize) -> f64 {
        let monitor = &self.monitors[m];
        let strip = &monitor.workspaces[monitor.active].strip;
        let lag = strip.ids().next().map_or(0.0, |id| match &self.windows[&id].presence {
            Presence::Shown { x, .. } => x.target() - x.sample(self.now).0,
            Presence::Hidden => 0.0,
        });
        strip.scroll() + lag
    }

    fn swipe_move(&mut self, dx: f64, dy: f64) {
        let Some(mut swipe) = self.swipe.take() else { return };
        let m = swipe.monitor;
        if self.monitors[m].workspaces[self.monitors[m].active].uid != swipe.workspace {
            return;
        }
        let v = self.view(m);
        let sign = if self.config.gestures.natural { 1.0 } else { -1.0 };
        swipe.travel = (swipe.travel.0 + dx, swipe.travel.1 + dy);
        if swipe.horizontal.is_none() && swipe.travel.0.hypot(swipe.travel.1) >= swipe::AXIS_LOCK {
            swipe.horizontal = Some(swipe.travel.0.abs() >= swipe.travel.1.abs());
            swipe.start = self.presented_scroll(m);
            let monitor = &self.monitors[m];
            let (low, high) = monitor.workspaces[monitor.active].strip.bounds(&v);
            swipe.bounds = (low.min(swipe.start), high.max(swipe.start));
        }
        match swipe.horizontal {
            Some(true) => {
                swipe.tracker.push(dx * sign, self.now);
                let scale = v.w / swipe::UNITS_PER_VIEWPORT;
                let travelled = swipe.start - swipe.tracker.pos() * scale;
                let (low, high) = swipe.bounds;
                let scroll = swipe::rubber_band(travelled, low, high, swipe::OVERSCROLL_LIMIT * v.w);
                let monitor = &mut self.monitors[m];
                monitor.workspaces[monitor.active].strip.set_interactive_scroll(scroll);
                self.arrange(How::Jump);
            }
            Some(false) => swipe.tracker.push(dy * sign, self.now),
            None => {}
        }
        self.swipe = Some(swipe);
    }

    fn swipe_end(&mut self, cancelled: bool) {
        let Some(mut swipe) = self.swipe.take() else { return };
        let m = swipe.monitor;
        if swipe.horizontal.is_none() || self.monitors[m].workspaces[self.monitors[m].active].uid != swipe.workspace {
            return;
        }
        // Time spent holding still before letting go bleeds off the speed.
        swipe.tracker.push(0.0, self.now);
        if swipe.horizontal == Some(false) {
            let steps = (-swipe.tracker.projected() / swipe::UNITS_PER_WORKSPACE).clamp(-1.0, 1.0).round();
            if !cancelled && steps != 0.0 {
                self.focused_monitor = m;
                self.switch_workspace(if steps > 0.0 { Target::Next } else { Target::Previous });
            }
            return;
        }
        let v = self.view(m);
        let (low, high) = swipe.bounds;
        let limit = swipe::OVERSCROLL_LIMIT * v.w;
        let scale = v.w / swipe::UNITS_PER_VIEWPORT;
        let monitor = &mut self.monitors[m];
        let workspace = &mut monitor.workspaces[monitor.active];
        if cancelled {
            workspace.strip.set_scroll(swipe.start);
            workspace.strip.clamp_scroll(&v);
            return self.arrange(How::Animate);
        }
        let travelled = swipe.start - swipe.tracker.pos() * scale;
        let velocity = swipe.tracker.velocity() * scale * swipe::rubber_band_slope(travelled, low, high, limit);
        let projected = swipe::rubber_band(swipe.start - swipe.tracker.projected() * scale, low, high, limit);
        let Some((snap, column)) = workspace.strip.snap(projected, &v) else {
            // The last column went away under the fingers.
            return workspace.strip.set_scroll(0.0);
        };
        workspace.strip.set_scroll(snap);
        let id = workspace.strip.columns[column].active_id();
        if workspace.focused_column() == Some(column) && self.focused_monitor == m {
            workspace.strip.reevaluate(column, &v);
        } else {
            self.select(id, None, true);
            self.away = None;
            self.focus_waits = true;
        }
        self.arrange(How::Fling { monitor: m, velocity });
    }

    // ---- Placement ------------------------------------------------------------------------------------------------

    fn viewport(&self, m: usize) -> Rect {
        let (area, pad, v) = (self.monitors[m].display.usable, self.margins(), self.view(m));
        Rect::new(area.x + pad.left, area.y + pad.top, v.w, v.h)
    }

    /// Gives every window its target.
    fn arrange(&mut self, how: How) {
        let animate = self.config.animate && how != How::Jump;
        // Where each window goes, the speed it is flung with, and whether all of its width shows there.
        let mut targets: BTreeMap<WindowId, (Rect, f64, bool)> = BTreeMap::new();
        for (m, monitor) in self.monitors.iter().enumerate() {
            let workspace = &monitor.workspaces[monitor.active];
            let origin = self.viewport(m);
            let velocity = match how {
                How::Fling { monitor, velocity } if monitor == m => velocity,
                _ => 0.0,
            };
            for (id, f) in workspace.strip.frames(&self.view(m)) {
                let target = Rect::new(origin.x + f.x, origin.y + f.y, f.w, f.h);
                let display = monitor.display.frame;
                let in_view = target.x >= display.x - 1.0 && target.right() <= display.right() + 1.0;
                targets.insert(id, (target, velocity, in_view));
            }
            targets.extend(workspace.floating.iter().map(|id| (*id, (self.windows[id].float_frame, 0.0, true))));
        }
        let (now, duration, curve) = (self.now, self.config.duration, self.config.curve);
        for (id, window) in &mut self.windows {
            let Some((target, fling, in_view)) = targets.get(id) else {
                window.presence = Presence::Hidden;
                continue;
            };
            let still = |to: f64| Motion::rest(to, now);
            let go = |motion: &Motion, to: f64, extra: f64| {
                if !animate {
                    return still(to);
                }
                if motion.target() == to && extra == 0.0 {
                    return *motion;
                }
                let (at, velocity) = motion.sample(now);
                Motion::new(at, to, velocity + extra, now, duration, curve)
            };
            // A new window has kept the user waiting already: it appears in its place while the others make room. One
            // out of view glides there instead, as focus is likely to bring it back into view at once.
            let direct = *in_view && window.arrived.is_some_and(|at| now - at < ARRIVAL);
            let (x, y) = match &window.presence {
                _ if direct => (still(target.x), still(target.y)),
                Presence::Shown { x, y, .. } => (go(x, target.x, *fling), go(y, target.y, 0.0)),
                // Coming from a hidden workspace: appear in place. Otherwise glide in from where it is.
                Presence::Hidden if window.sent.is_some() => (still(target.x), still(target.y)),
                Presence::Hidden => {
                    let from = window.info.frame;
                    (go(&still(from.x), target.x, 0.0), go(&still(from.y), target.y, 0.0))
                }
            };
            window.presence = Presence::Shown { x, y, w: target.w, h: target.h };
        }
    }

    /// Emits a placement for every window that is not where it should be at this moment.
    fn place_windows(&mut self) {
        let mut placed: Vec<(bool, Effect)> = Vec::new();
        for m in 0..self.monitors.len() {
            for w in 0..self.monitors[m].workspaces.len() {
                let ids: Vec<_> = self.monitors[m].workspaces[w].ids().collect();
                for id in ids {
                    if self.drag.as_ref().is_some_and(|d| d.id == id) {
                        continue;
                    }
                    let window = &self.windows[&id];
                    let (frame, settled, hidden) = match &window.presence {
                        Presence::Shown { x, y, w, h } => {
                            let done = x.done(self.now) && y.done(self.now);
                            let (px, py) = if done {
                                (x.target(), y.target())
                            } else {
                                (x.sample(self.now).0, y.sample(self.now).0)
                            };
                            let frame = Rect::new(px, py, *w, *h).rounded();
                            (if window.floating { frame } else { self.keep_on_display(frame, m) }, done, false)
                        }
                        Presence::Hidden => {
                            let size = window.sent.map_or(window.info.frame, |(f, _)| f);
                            (self.corner(size.w, size.h, m), true, true)
                        }
                    };
                    if window.sent == Some((frame, settled)) {
                        continue;
                    }
                    let resize = window.sent.is_none_or(|(f, _)| !f.same_size(&frame, 0.0));
                    let window = self.windows.get_mut(&id).expect("window in a workspace is known");
                    if window.sent.is_none_or(|(f, _)| f != frame) {
                        window.accepted = None;
                    }
                    window.sent = Some((frame, settled));
                    window.sent_at = self.now;
                    placed.push((hidden, Effect::Place { id, frame, resize, settled }));
                }
            }
        }
        // Bring windows in before others leave, so the desktop does not flash between workspaces.
        placed.sort_by_key(|(hidden, _)| *hidden);
        self.effects.extend(placed.into_iter().map(|(_, e)| e));
    }

    fn overlap_with_others(&self, frame: &Rect, m: usize) -> f64 {
        let others = self.monitors.iter().enumerate().filter(|(i, _)| *i != m);
        others.map(|(_, o)| o.display.frame.intersection_area(frame)).fold(0.0, f64::max)
    }

    /// macOS pulls back windows that leave the screen, so one scrolled out of view keeps a sliver on it. Where that
    /// would put the window on a neighboring display, it goes to a corner instead.
    fn keep_on_display(&self, frame: Rect, m: usize) -> Rect {
        let (display, sliver) = (self.monitors[m].display.frame, self.config.sliver);
        let mut kept = frame;
        kept.x = kept.x.clamp(display.x - frame.w + sliver, display.right() - sliver);
        if self.overlap_with_others(&kept, m) > kept.intersection_area(&display) {
            return self.corner(frame.w, frame.h, m);
        }
        kept
    }

    /// Below the display, with one point showing in the bottom corner that is not shared with another display.
    fn corner(&self, w: f64, h: f64, m: usize) -> Rect {
        let d = self.monitors[m].display.frame;
        let right = Rect::new(d.right() - 1.0, d.bottom() - 1.0, w, h);
        let left = Rect::new(d.x - w + 1.0, d.bottom() - 1.0, w, h);
        if self.overlap_with_others(&left, m) < self.overlap_with_others(&right, m) { left } else { right }
    }

    // ---- Inspection -----------------------------------------------------------------------------------------------

    /// The state as JSON, for `belinda windows --json`.
    pub fn describe(&self) -> serde_json::Value {
        let window = |id: &WindowId, column: Option<usize>, row: Option<usize>| {
            let w = &self.windows[id];
            serde_json::json!({
                "id": id, "pid": w.info.pid, "app_id": w.info.app_id, "title": w.info.title, "column": column,
                "row": row, "floating": w.floating, "focused": self.focused() == Some(*id),
            })
        };
        let workspace = |monitor: &Monitor, i: usize| {
            let w = &monitor.workspaces[i];
            let tiled = w.strip.columns.iter().enumerate().flat_map(|(c, column)| {
                column.rows.iter().enumerate().map(move |(r, row)| (row.id, Some(c + 1), Some(r + 1)))
            });
            let all = tiled.chain(w.floating.iter().map(|id| (*id, None, None)));
            serde_json::json!({
                "index": i + 1, "active": i == monitor.active, "scroll": w.strip.scroll(),
                "extents": w.strip.columns.iter().map(|c| c.fraction).collect::<Vec<_>>(),
                "windows": all.map(|(id, c, r)| window(&id, c, r)).collect::<Vec<_>>(),
            })
        };
        let monitors = self.monitors.iter().enumerate().map(|(m, monitor)| {
            serde_json::json!({
                "display": monitor.display.key, "focused": m == self.focused_monitor,
                "workspaces": (0..monitor.workspaces.len()).map(|i| workspace(monitor, i)).collect::<Vec<_>>(),
            })
        });
        monitors.collect()
    }

    /// Checks that the state is consistent. For tests.
    #[doc(hidden)]
    pub fn check(&self) {
        let mut seen = std::collections::HashSet::new();
        for (m, monitor) in self.monitors.iter().enumerate() {
            let v = self.view(m);
            assert!(monitor.workspaces.last().expect("a workspace").is_empty(), "last workspace is empty");
            for (w, workspace) in monitor.workspaces.iter().enumerate() {
                let last = w + 1 == monitor.workspaces.len();
                assert!(last || w == monitor.active || !workspace.is_empty(), "stray empty workspace");
                for id in workspace.ids() {
                    assert!(seen.insert(id), "window {id} is in two places");
                    assert!(self.windows[&id].suspended.is_none(), "suspended window {id} is placed");
                }
                assert!(workspace.focus.is_none_or(|f| workspace.contains(f)), "focus left the workspace");
                for column in &workspace.strip.columns {
                    assert!(!column.rows.is_empty() && column.active < column.rows.len());
                    assert!(column.rows.iter().all(|r| r.weight.is_finite() && r.weight > 0.0));
                }
                let (low, high) = workspace.strip.bounds(&v);
                let scroll = workspace.strip.scroll();
                if self.swipe.is_none() {
                    assert!(
                        scroll >= low - 1.0 && scroll <= high + 1.0,
                        "scroll {scroll} outside {low}..{high}: {:?}",
                        workspace.strip
                    );
                }
            }
        }
        for (id, window) in &self.windows {
            assert!(seen.contains(id) != window.suspended.is_some(), "window {id} is lost");
        }
    }
}
