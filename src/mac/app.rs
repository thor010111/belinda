//! One thread per application. It owns the application's accessibility elements, watches its windows and moves them, so
//! an application that hangs holds up nobody else.

use super::ax::Element;
use super::emit;
use crate::geometry::{Rect, WindowId};
use crate::manager::{Event, WindowInfo};
use block2::RcBlock;
use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication};
use objc2_application_services::{AXError, AXObserver, AXUIElement};
use objc2_core_foundation::{CFRetained, CFRunLoop, CFString, kCFRunLoopDefaultMode};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// Moved and resized notifications this soon after our own command are its echo.
const ECHO: Duration = Duration::from_millis(120);
/// How long an application gets to apply a size before it is checked.
const VERIFY_AFTER: Duration = Duration::from_millis(100);
/// How long an application may take to launch before it is given up on.
const LAUNCH_LIMIT: Duration = Duration::from_secs(60);
/// When to look again after a window opened. Some only find out what they are a moment later.
const LOOK_AGAIN: [Duration; 3] = [Duration::from_millis(30), Duration::from_millis(100), Duration::from_millis(250)];
/// How long to wait for a change of Space to explain why a window left the list.
const VANISH_AFTER: Duration = Duration::from_millis(1500);

#[derive(Clone, Copy, Debug)]
pub struct Placement {
    pub frame: Rect,
    pub resize: bool,
    pub settled: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum Command {
    Focus(WindowId),
    Close(WindowId),
    ToggleFullscreen(WindowId),
    /// The application came to the front, or left it.
    Active(bool),
    Hidden(bool),
    Rescan,
    /// The user switched macOS Spaces, so windows disappear from the list without being gone.
    SpaceChanged,
    /// Gives up on a window that left the list for another reason.
    Vanished(WindowId),
    Verify(WindowId),
    Stop,
}

struct Loop(CFRetained<CFRunLoop>);
// SAFETY: only used for CFRunLoopPerformBlock and CFRunLoopWakeUp, which may be called from any thread.
unsafe impl Send for Loop {}
unsafe impl Sync for Loop {}

#[derive(Default)]
struct Shared {
    /// Latest wanted place of each window. Newer animation frames replace ones the application was too slow for.
    placements: Mutex<BTreeMap<WindowId, Placement>>,
    commands: Mutex<Vec<Command>>,
    run_loop: OnceLock<Loop>,
    woken: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone)]
pub struct Handle(Arc<Shared>);

impl Handle {
    pub fn start(pid: i32, app_id: String, hidden: bool, active: bool) -> Handle {
        let handle = Handle(Arc::new(Shared::default()));
        let mine = handle.clone();
        let run = move || {
            // Moving windows is as urgent as drawing them, even while the machine is busy compiling.
            // SAFETY: only affects this thread.
            unsafe { libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0) };
            App::run(pid, app_id, hidden, active, mine);
        };
        if let Err(e) = std::thread::Builder::new().name(format!("app {pid}")).spawn(run) {
            eprintln!("belinda: cannot watch process {pid}: {e}");
        }
        handle
    }

    pub fn place(&self, id: WindowId, placement: Placement) {
        let mut placements = lock(&self.0.placements);
        let resize = placement.resize || placements.get(&id).is_some_and(|p| p.resize);
        placements.insert(id, Placement { resize, ..placement });
        drop(placements);
        self.wake();
    }

    pub fn post(&self, command: Command) {
        lock(&self.0.commands).push(command);
        self.wake();
    }

    fn post_later(&self, delay: Duration, command: Command) {
        let handle = self.clone();
        super::after(delay, move || handle.post(command));
    }

    fn wake(&self) {
        // Before the thread has published its loop, it still drains everything on its way in.
        let Some(Loop(run_loop)) = self.0.run_loop.get() else { return };
        if self.0.woken.swap(true, Ordering::AcqRel) {
            return;
        }
        let block = RcBlock::new(|| with_app(App::drain));
        // SAFETY: the mode is a CFString and the block captures nothing.
        unsafe { run_loop.perform_block(kCFRunLoopDefaultMode.map(|m| m.as_ref()), Some(&block)) };
        run_loop.wake_up();
    }
}

struct Tracked {
    element: Element,
    /// Known to the manager. Popovers and other odd windows never are; background tabs are not at the moment.
    managed: bool,
    /// In the application's window list, which leaves out background tabs and windows on other macOS Spaces.
    listed: bool,
    suspended: bool,
    frame: Rect,
    commanded: Option<Instant>,
    /// Settled placement still to be checked.
    wanted: Option<Rect>,
}

struct App {
    pid: i32,
    app_id: String,
    element: Element,
    observer: Option<CFRetained<AXObserver>>,
    windows: BTreeMap<WindowId, Tracked>,
    active: bool,
    hidden: bool,
    /// The application has AXEnhancedUserInterface on, which makes some applications animate every move. Looked up only
    /// at rest: a busy application takes long to answer, and would hold up its own windows with every frame.
    enhanced: bool,
    /// We switched it off for the time being.
    enhanced_off: bool,
    space_changed: Option<Instant>,
    handle: Handle,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn with_app(f: impl FnOnce(&mut App)) {
    APP.with_borrow_mut(|app| {
        if let Some(app) = app {
            f(app);
        }
    });
}

unsafe extern "C-unwind" fn notified(
    _observer: NonNull<AXObserver>,
    element: NonNull<AXUIElement>,
    name: NonNull<CFString>,
    _context: *mut c_void,
) {
    let element = Element::retain(element);
    // SAFETY: the name is valid for the duration of the callback.
    let name = unsafe { name.as_ref() }.to_string();
    with_app(|app| app.notification(&name, &element));
}

impl App {
    fn run(pid: i32, app_id: String, hidden: bool, active: bool, handle: Handle) {
        let Some(run_loop) = CFRunLoop::current() else { return };
        let element = Element::application(pid);
        let mut app = App {
            pid,
            app_id,
            element,
            observer: None,
            windows: BTreeMap::new(),
            active,
            hidden,
            enhanced: false,
            enhanced_off: false,
            space_changed: None,
            handle: handle.clone(),
        };
        if !app.observe(&run_loop) {
            super::forget(pid);
            return;
        }
        app.enhanced = app.enhanced_now();
        app.rescan();
        app.look_again();
        app.report_focus();
        APP.set(Some(app));
        let _ = handle.0.run_loop.set(Loop(run_loop));
        // Whatever was posted before the loop was published did not wake it.
        with_app(App::drain);
        if APP.with_borrow(Option::is_some) {
            CFRunLoop::run();
        }
        APP.set(None);
    }

    fn stopping(&self) -> bool {
        lock(&self.handle.0.commands).iter().any(|c| matches!(c, Command::Stop))
    }

    /// Subscribes to the application. One that is still launching does not answer yet, so this keeps trying a while.
    fn observe(&mut self, run_loop: &CFRunLoop) -> bool {
        let mut observer: *mut AXObserver = std::ptr::null_mut();
        // SAFETY: the callback has the required signature and `observer` is a valid place for the result.
        let error = unsafe { AXObserver::create(self.pid, Some(notified), NonNull::from(&mut observer)) };
        let Some(observer) = NonNull::new(observer).filter(|_| error == AXError::Success) else { return false };
        // SAFETY: created observers are returned retained.
        let observer = unsafe { CFRetained::from_raw(observer) };
        // SAFETY: the observer is valid.
        let source = unsafe { observer.run_loop_source() };
        // SAFETY: reading a framework constant.
        run_loop.add_source(Some(&source), unsafe { kCFRunLoopDefaultMode });
        self.observer = Some(observer);
        let started = Instant::now();
        loop {
            match self.watch(&self.element, "AXWindowCreated") {
                Ok(()) => {
                    for name in ["AXFocusedWindowChanged", "AXMainWindowChanged"] {
                        let _ = self.watch(&self.element, name);
                    }
                    return true;
                }
                Err(AXError::CannotComplete) if !self.stopping() && started.elapsed() < LAUNCH_LIMIT => {
                    // Its first window waits for this, so ask often at first.
                    let quick = started.elapsed() < Duration::from_secs(3);
                    std::thread::sleep(Duration::from_millis(if quick { 20 } else { 250 }));
                }
                Err(_) => return false,
            }
        }
    }

    fn watch(&self, element: &Element, name: &str) -> Result<(), AXError> {
        let Some(observer) = &self.observer else { return Err(AXError::Failure) };
        // SAFETY: the context is unused.
        let error =
            unsafe { observer.add_notification(element.raw(), &CFString::from_str(name), std::ptr::null_mut()) };
        match error {
            AXError::Success | AXError::NotificationAlreadyRegistered => Ok(()),
            error => Err(error),
        }
    }

    fn id_of(&self, element: &Element) -> Option<WindowId> {
        // A destroyed element no longer knows its window number.
        self.windows.iter().find(|(_, t)| t.element == *element).map(|(id, _)| *id)
    }

    fn notification(&mut self, name: &str, element: &Element) {
        match name {
            "AXWindowCreated" => {
                self.rescan();
                self.look_again();
            }
            "AXFocusedWindowChanged" | "AXMainWindowChanged" => {
                // Switching between native tabs shows up here first.
                self.rescan();
                self.report_focus();
            }
            "AXUIElementDestroyed" => {
                if let Some(id) = self.id_of(element) {
                    self.destroyed(id);
                }
            }
            "AXWindowMoved" | "AXWindowResized" => {
                if let Some(id) = self.id_of(element) {
                    self.moved(id);
                }
            }
            "AXWindowMiniaturized" | "AXWindowDeminiaturized" => {
                if let Some(id) = self.id_of(element) {
                    self.update_suspension(id);
                }
            }
            _ => {}
        }
    }

    // ---- Discovery ------------------------------------------------------------------------------------------------

    /// Whether this is a window to manage, and if so whether it should float.
    fn classify(element: &Element) -> Option<bool> {
        if element.text("AXRole")? != "AXWindow" {
            return None;
        }
        match element.text("AXSubrole")?.as_str() {
            "AXStandardWindow" => Some(!element.settable("AXSize") || element.flag("AXModal") == Some(true)),
            "AXDialog" | "AXSystemDialog" => Some(true),
            _ => None,
        }
    }

    fn info(&self, id: WindowId, element: &Element, floating: bool, frame: Rect) -> WindowInfo {
        let title = element.text("AXTitle").unwrap_or_default();
        WindowInfo { id, pid: self.pid, app_id: self.app_id.clone(), title, frame, floating }
    }

    fn look_again(&self) {
        for delay in LOOK_AGAIN {
            self.handle.post_later(delay, Command::Rescan);
        }
    }

    fn rescan(&mut self) {
        let Ok(elements) = self.element.windows() else { return };
        let listed: Vec<(WindowId, Element)> =
            elements.into_iter().filter_map(|e| e.window_id().map(|id| (id, e))).collect();
        let mut vanished: Vec<WindowId> = Vec::new();
        for (id, tracked) in &mut self.windows {
            if tracked.listed && !listed.iter().any(|(l, _)| l == id) {
                tracked.listed = false;
                if tracked.managed && !tracked.suspended {
                    vanished.push(*id);
                }
            }
        }

        let mut appeared = Vec::new();
        for (id, element) in listed {
            if let Some(tracked) = self.windows.get_mut(&id) {
                tracked.listed = true;
                if tracked.managed {
                    self.update_suspension(id);
                    continue;
                }
            }
            let Some(frame) = element.frame() else { continue };
            let floating = Self::classify(&element);
            if !self.windows.contains_key(&id) {
                for name in [
                    "AXUIElementDestroyed",
                    "AXWindowMoved",
                    "AXWindowResized",
                    "AXWindowMiniaturized",
                    "AXWindowDeminiaturized",
                ] {
                    let _ = self.watch(&element, name);
                }
            }
            let tracked = Tracked {
                element,
                managed: false,
                listed: true,
                suspended: false,
                frame,
                commanded: None,
                wanted: None,
            };
            self.windows.insert(id, tracked);
            if let Some(floating) = floating {
                appeared.push((id, frame, floating));
            }
        }
        // At startup, keep the order the windows already have from left to right.
        appeared.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));

        for (id, frame, floating) in appeared {
            // A window that takes the exact place of one that vanished is another tab of the same tab group.
            let same_place = |old: &WindowId| self.windows[old].frame.near(&frame, 2.0);
            let old = vanished.iter().position(same_place).map(|i| vanished.remove(i));
            self.adopt(id, frame, floating, old);
        }
        for old in vanished {
            self.handle.post_later(VANISH_AFTER, Command::Vanished(old));
        }
    }

    /// A window that left the list while the Space stayed the same became a background tab, or was sent to another
    /// Space on its own. Windows left behind by a change of Space keep their place in the strip.
    fn vanished(&mut self, id: WindowId) {
        let Some(tracked) = self.windows.get(&id) else { return };
        let space_changed = self.space_changed.is_some_and(|at| at.elapsed() < 2 * VANISH_AFTER);
        if tracked.managed && !tracked.listed && !tracked.suspended && !space_changed {
            self.unmanage(id);
            emit(Event::Closed(id));
        }
    }

    fn adopt(&mut self, id: WindowId, frame: Rect, floating: bool, old: Option<WindowId>) {
        let info = self.info(id, &self.windows[&id].element, floating, frame);
        if let Some(old) = old {
            self.unmanage(old);
            emit(Event::Replaced { old, new: info });
        } else {
            emit(Event::Opened(info));
        }
        if let Some(tracked) = self.windows.get_mut(&id) {
            tracked.managed = true;
        }
        self.update_suspension(id);
    }

    fn unmanage(&mut self, id: WindowId) {
        if let Some(tracked) = self.windows.get_mut(&id) {
            tracked.managed = false;
            tracked.suspended = false;
            tracked.wanted = None;
        }
    }

    fn destroyed(&mut self, id: WindowId) {
        let Some(gone) = self.windows.remove(&id) else { return };
        if gone.managed && !gone.suspended {
            // Closing a tab reveals its neighbor in the same place: hand the column over instead of closing it.
            for element in self.element.windows().unwrap_or_default() {
                let Some(next) = element.window_id() else { continue };
                if self.windows.get(&next).is_some_and(|t| t.managed) {
                    continue;
                }
                let Some(frame) = element.frame().filter(|f| f.near(&gone.frame, 2.0)) else { continue };
                if let Some(floating) = Self::classify(&element) {
                    self.windows.entry(next).or_insert(Tracked {
                        element,
                        managed: false,
                        listed: true,
                        suspended: false,
                        frame,
                        commanded: None,
                        wanted: None,
                    });
                    self.adopt(next, frame, floating, Some(id));
                    return self.rescan();
                }
            }
        }
        if gone.managed {
            emit(Event::Closed(id));
        }
        self.rescan();
    }

    fn update_suspension(&mut self, id: WindowId) {
        let hidden = self.hidden;
        let Some(tracked) = self.windows.get_mut(&id).filter(|t| t.managed) else { return };
        let suspended = hidden
            || tracked.element.flag("AXMinimized") == Some(true)
            || tracked.element.flag("AXFullScreen") == Some(true);
        if suspended != tracked.suspended {
            tracked.suspended = suspended;
            // Minimizing leaves focus nowhere. Hiding and fullscreen move it themselves, the latter to another Space.
            let refocus = !hidden && tracked.element.flag("AXFullScreen") != Some(true);
            emit(if suspended { Event::Suspended { id, refocus } } else { Event::Resumed(id) });
        }
    }

    fn moved(&mut self, id: WindowId) {
        let Some(tracked) = self.windows.get_mut(&id) else { return };
        if tracked.commanded.is_some_and(|at| at.elapsed() < ECHO) {
            return;
        }
        let Some(frame) = tracked.element.frame() else { return };
        let resized = !frame.same_size(&tracked.frame, 1.0);
        tracked.frame = frame;
        if !tracked.managed {
            return;
        }
        if resized || tracked.suspended {
            // Entering and leaving native fullscreen has no notification of its own.
            self.update_suspension(id);
        }
        if self.windows.get(&id).is_some_and(|t| !t.suspended) {
            emit(Event::FrameChanged { id, frame });
        }
    }

    fn report_focus(&self) {
        if !self.active {
            return;
        }
        let id = self.element.element("AXFocusedWindow").and_then(|w| w.window_id());
        if let Some(id) = id.filter(|id| self.windows.get(id).is_some_and(|t| t.managed)) {
            emit(Event::Focused(id));
        }
    }

    // ---- Commands ---------------------------------------------------------------------------------------------------

    fn drain(&mut self) {
        let shared = self.handle.0.clone();
        shared.woken.store(false, Ordering::Release);
        let placements = std::mem::take(&mut *lock(&shared.placements));
        let commands = std::mem::take(&mut *lock(&shared.commands));
        if !placements.is_empty() {
            self.place(placements);
        }
        for command in commands {
            match command {
                Command::Focus(id) => self.focus(id),
                Command::Close(id) => {
                    if let Some(tracked) = self.windows.get(&id) {
                        let _ = tracked.element.element("AXCloseButton").map(|b| b.perform("AXPress"));
                    }
                }
                Command::ToggleFullscreen(id) => {
                    if let Some(tracked) = self.windows.get(&id) {
                        let on = tracked.element.flag("AXFullScreen") == Some(true);
                        let _ = tracked.element.set_flag("AXFullScreen", !on);
                    }
                }
                Command::Active(active) => {
                    self.active = active;
                    if active {
                        self.rescan();
                        self.report_focus();
                    }
                }
                Command::Hidden(hidden) => {
                    self.hidden = hidden;
                    let ids: Vec<_> = self.windows.keys().copied().collect();
                    ids.into_iter().for_each(|id| self.update_suspension(id));
                }
                Command::Rescan => self.rescan(),
                Command::SpaceChanged => {
                    self.space_changed = Some(Instant::now());
                    self.rescan();
                }
                Command::Vanished(id) => self.vanished(id),
                Command::Verify(id) => self.verify(id),
                Command::Stop => {
                    if let Some(run_loop) = CFRunLoop::current() {
                        run_loop.stop();
                    }
                }
            }
        }
    }

    fn enhanced_now(&self) -> bool {
        self.element.flag("AXEnhancedUserInterface") == Some(true)
    }

    fn place(&mut self, placements: BTreeMap<WindowId, Placement>) {
        if self.enhanced && !self.enhanced_off {
            self.enhanced_off = self.element.set_flag("AXEnhancedUserInterface", false).is_ok();
        }
        for (id, Placement { frame, resize, settled }) in placements {
            let Some(tracked) = self.windows.get_mut(&id) else { continue };
            tracked.commanded = Some(Instant::now());
            // A resize is limited by the display the window is on, so it is asked for on both sides of a move.
            if resize {
                let _ = tracked.element.set_size(frame.w, frame.h);
            }
            let _ = tracked.element.set_position(frame.x, frame.y);
            if resize {
                let _ = tracked.element.set_size(frame.w, frame.h);
            }
            tracked.frame = frame;
            tracked.commanded = Some(Instant::now());
            tracked.wanted = settled.then_some(frame);
            if settled {
                self.handle.post_later(VERIFY_AFTER, Command::Verify(id));
            }
        }
    }

    /// Checks a finished placement, and reports back what the application made of it.
    fn verify(&mut self, id: WindowId) {
        // Restore what we switched off once nothing is moving anymore.
        let moving = !lock(&self.handle.0.placements).is_empty()
            || self.windows.values().any(|t| t.commanded.is_some_and(|at| at.elapsed() < VERIFY_AFTER / 2));
        if !moving {
            if self.enhanced_off {
                self.enhanced_off = false;
                let _ = self.element.set_flag("AXEnhancedUserInterface", true);
            } else {
                self.enhanced = self.enhanced_now();
            }
        }
        let Some(tracked) = self.windows.get_mut(&id) else { return };
        // Under a swipe, every frame counts as finished. Only the last one is worth asking the application about.
        if tracked.commanded.is_some_and(|at| at.elapsed() < VERIFY_AFTER / 2) {
            return;
        }
        let Some(wanted) = tracked.wanted.take() else { return };
        let Some(mut actual) = tracked.element.frame() else { return };
        if !actual.near(&wanted, 2.0) {
            // macOS cuts a window short that would grow far past the display's edge: make room for it to grow first.
            let missing = (wanted.w - actual.w).max(0.0);
            let _ = tracked.element.set_position(wanted.x - missing, wanted.y);
            let _ = tracked.element.set_size(wanted.w, wanted.h);
            let _ = tracked.element.set_position(wanted.x, wanted.y);
            tracked.commanded = Some(Instant::now());
            actual = tracked.element.frame().unwrap_or(actual);
        }
        tracked.frame = actual;
        if !actual.near(&wanted, 2.0) && tracked.managed {
            emit(Event::Refused { id, requested: wanted, actual });
        }
    }

    fn focus(&self, id: WindowId) {
        let Some(tracked) = self.windows.get(&id) else { return };
        let _ = tracked.element.set_flag("AXMain", true);
        let _ = tracked.element.perform("AXRaise");
        // Even if it seems active already: another application may be coming to the front right now.
        let _ = self.element.set_flag("AXFrontmost", true);
        if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(self.pid) {
            #[allow(deprecated)] // Without it, macOS 14 and later may decline the activation.
            app.activateWithOptions(NSApplicationActivationOptions::ActivateIgnoringOtherApps);
        }
    }
}
