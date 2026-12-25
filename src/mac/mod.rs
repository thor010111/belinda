//! The macOS side: notifications in, effects out.
//!
//! The main thread owns the manager and never talks to other applications itself; that happens on their own threads in
//! [`app`]. Everything reaches the manager through the main queue, so events are handled strictly one at a time.

mod app;
mod ax;
mod input;
mod menu;
mod settings;
mod spawn;
mod ticker;
mod touch;

use crate::action::Action;
use crate::config::Config;
use crate::geometry::{Rect, WindowId};
use crate::ipc;
use crate::manager::{Display, Effect, Event, Manager};
use app::{Command, Handle, Placement};
use block2::RcBlock;
use dispatch2::{DispatchQoS, DispatchQueue, DispatchTime, GlobalQueueIdentifier};
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDidChangeScreenParametersNotification,
    NSRunningApplication, NSScreen, NSWorkspace, NSWorkspaceActiveSpaceDidChangeNotification,
    NSWorkspaceApplicationKey, NSWorkspaceDidActivateApplicationNotification,
    NSWorkspaceDidDeactivateApplicationNotification, NSWorkspaceDidHideApplicationNotification,
    NSWorkspaceDidLaunchApplicationNotification, NSWorkspaceDidTerminateApplicationNotification,
    NSWorkspaceDidUnhideApplicationNotification, NSWorkspaceDidWakeNotification,
};
use objc2_application_services::{AXIsProcessTrustedWithOptions, kAXTrustedCheckOptionPrompt};
use objc2_core_foundation::{CFBoolean, CFDictionary, CFRetained, CFType, CFUUID};
use objc2_foundation::{
    NSDistributedNotificationCenter, NSNotification, NSNotificationCenter, NSNotificationName, NSString,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::NonNull;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use ticker::Ticker;

struct Runtime {
    manager: Manager,
    apps: HashMap<i32, Handle>,
    owners: HashMap<WindowId, i32>,
    started: Instant,
    ticker: Ticker,
    /// Fingers are on the touchpad, and how far they got since the last frame. A touchpad reports more or less often than
    /// the display refreshes; passed on as it comes, some frames would show two steps and others none.
    swiping: bool,
    travel: (f64, f64),
}

impl Runtime {
    fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    /// Tells the manager how far the fingers have moved.
    fn catch_up(&mut self) -> Vec<Effect> {
        let (dx, dy) = std::mem::take(&mut self.travel);
        if (dx, dy) == (0.0, 0.0) {
            return Vec::new();
        }
        let now = self.now();
        self.manager.handle(Event::SwipeMove { dx, dy }, now)
    }
}

thread_local! {
    static RUNTIME: RefCell<Option<Runtime>> = const { RefCell::new(None) };
}

/// Runs `f` on the main thread, after whatever it is doing now.
fn on_main(f: impl FnOnce(MainThreadMarker) + Send + 'static) {
    DispatchQueue::main()
        .exec_async(move || f(MainThreadMarker::new().expect("the main queue runs on the main thread")));
}

/// Runs `f` on a background thread after `delay`, even while the main thread is busy quitting.
fn after(delay: Duration, f: impl FnOnce() + Send + 'static) {
    if let Ok(when) = DispatchTime::try_from(delay) {
        let queue = DispatchQueue::global_queue(GlobalQueueIdentifier::QualityOfService(DispatchQoS::UserInteractive));
        let _ = queue.after(when, f);
    }
}

/// Queues an event for the manager. Callable from any thread.
fn emit(event: Event) {
    on_main(move |mtm| handle(event, mtm));
}

fn handle(event: Event, mtm: MainThreadMarker) {
    // Still waiting for the permission: there is no manager yet to turn this into an effect.
    if matches!(event, Event::Action(Action::Quit)) && !managing() {
        quit();
    }
    if matches!(event, Event::Action(Action::SettingsOpen)) && !managing() {
        return settings::open(mtm);
    }
    let effects = RUNTIME.with_borrow_mut(|runtime| {
        let Some(runtime) = runtime else { return Vec::new() };
        match &event {
            Event::SwipeMove { dx, dy } if runtime.swiping => {
                runtime.travel = (runtime.travel.0 + dx, runtime.travel.1 + dy);
                return Vec::new();
            }
            Event::SwipeBegin { .. } => runtime.swiping = true,
            Event::SwipeEnd { .. } => runtime.swiping = false,
            // Still in the queue when its application quit.
            Event::Opened(info) | Event::Replaced { new: info, .. } if !runtime.apps.contains_key(&info.pid) => {
                return Vec::new();
            }
            Event::Opened(info) | Event::Replaced { new: info, .. } => drop(runtime.owners.insert(info.id, info.pid)),
            Event::Closed(id) => drop(runtime.owners.remove(id)),
            _ => {}
        }
        let mut effects = runtime.catch_up();
        let now = runtime.now();
        effects.extend(runtime.manager.handle(event, now));
        effects
    });
    perform(effects, mtm);
}

/// Whether the permission was given and windows are being managed.
fn managing() -> bool {
    RUNTIME.with_borrow(|runtime| runtime.is_some())
}

/// Shows the state of `age` seconds ago, when the current frame began.
fn tick(age: f64, mtm: MainThreadMarker) {
    let effects = RUNTIME.with_borrow_mut(|runtime| {
        let Some(runtime) = runtime else { return Vec::new() };
        let mut effects = runtime.catch_up();
        let now = runtime.now() - age;
        effects.extend(runtime.manager.tick(now));
        effects
    });
    perform(effects, mtm);
}

fn perform(effects: Vec<Effect>, mtm: MainThreadMarker) {
    for effect in effects {
        match effect {
            Effect::Place { id, frame, resize, settled } => {
                with_owner(id, |app| app.place(id, Placement { frame, resize, settled }));
            }
            Effect::Focus(id) => with_owner(id, |app| app.post(Command::Focus(id))),
            Effect::Close(id) => with_owner(id, |app| app.post(Command::Close(id))),
            Effect::ToggleFullscreen(id) => with_owner(id, |app| app.post(Command::ToggleFullscreen(id))),
            Effect::FocusNone => {
                #[allow(deprecated)] // The replacement needs macOS 14 and may be declined.
                NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
            }
            Effect::Spawn(command) => run_command(&command),
            Effect::ReloadConfig => reload(mtm),
            Effect::OpenSettings => settings::open(mtm),
            Effect::Quit => quit(),
        }
    }
    let position = RUNTIME.with_borrow(|runtime| runtime.as_ref().and_then(|r| r.manager.workspace_position()));
    if let Some(position) = position {
        menu::show_workspace(position, mtm);
    }
    schedule();
}

fn with_owner(id: WindowId, f: impl FnOnce(&Handle)) {
    RUNTIME.with_borrow(|runtime| {
        if let Some(app) = runtime.as_ref().and_then(|r| r.apps.get(r.owners.get(&id)?)) {
            f(app);
        }
    });
}

/// Keeps the ticker running exactly while the manager has something in motion, or is about to.
fn schedule() {
    RUNTIME.with_borrow_mut(|runtime| {
        let Some(runtime) = runtime else { return };
        let next = runtime.manager.next_tick();
        let moving = next == Some(0.0) || runtime.swiping;
        runtime.ticker.run(moving);
        if moving {
            return;
        }
        if let Some(delay) = next {
            after(Duration::from_secs_f64(delay), || on_main(|mtm| tick(0.0, mtm)));
        }
    });
}

fn run_command(command: &str) {
    match spawn::shell(command) {
        // Collect the exit status, or finished commands pile up as zombies.
        Ok(pid) => drop(std::thread::spawn(move || spawn::wait(pid))),
        Err(e) => eprintln!("belinda: spawn {command}: {e}"),
    }
}

/// Shows a problem where someone who started Belinda at login can see it.
fn complain(message: &str) {
    eprintln!("belinda: {message}");
    let script = ["on run argv", "display notification (item 1 of argv) with title \"Belinda\"", "end run"];
    let mut command = std::process::Command::new("/usr/bin/osascript");
    for line in script {
        command.args(["-e", line]);
    }
    if let Ok(mut child) = command.arg(message).spawn() {
        std::thread::spawn(move || child.wait());
    }
}

fn reload(mtm: MainThreadMarker) {
    match Config::load() {
        Ok(config) => {
            input::configure(&config);
            handle(Event::Config(Box::new(config)), mtm);
        }
        Err(e) => complain(&format!("Keeping the previous configuration. {e}")),
    }
    settings::refresh(mtm);
}

fn quit() -> ! {
    let managing = managing();
    let effects = RUNTIME.with_borrow_mut(|r| r.as_mut().map(|r| r.manager.release())).unwrap_or_default();
    for effect in effects {
        if let Effect::Place { id, frame, resize, settled } = effect {
            with_owner(id, |app| app.place(id, Placement { frame, resize, settled }));
        }
    }
    let _ = std::fs::remove_file(ipc::socket_path());
    // Give the application threads time to bring their windows back.
    if managing {
        std::thread::sleep(Duration::from_millis(500));
    }
    std::process::exit(0);
}

// ---- Displays ---------------------------------------------------------------------------------------------------------

#[link(name = "ColorSync", kind = "framework")]
unsafe extern "C" {
    fn CGDisplayCreateUUIDFromDisplayID(display: u32) -> *mut CFUUID;
}

fn display_key(id: u32) -> String {
    // SAFETY: returns a retained UUID, or null for a display that just disappeared.
    let uuid = unsafe { NonNull::new(CGDisplayCreateUUIDFromDisplayID(id)).map(|u| CFRetained::from_raw(u)) };
    uuid.and_then(|u| CFUUID::new_string(None, Some(&u))).map_or(format!("display-{id}"), |s| s.to_string())
}

fn displays(mtm: MainThreadMarker) -> Vec<Display> {
    let screens = NSScreen::screens(mtm);
    // AppKit measures from the bottom left of the primary screen, which comes first.
    let height = screens.iter().next().map_or(0.0, |s| s.frame().size.height);
    let flip = |r: objc2_foundation::NSRect| {
        Rect::new(r.origin.x, height - r.origin.y - r.size.height, r.size.width, r.size.height)
    };
    let number = NSString::from_str("NSScreenNumber");
    let display = |screen: Retained<NSScreen>| {
        let id = screen.deviceDescription().objectForKey(&number)?;
        let id = id.downcast::<objc2_foundation::NSNumber>().ok()?.unsignedIntValue();
        Some(Display { id, key: display_key(id), frame: flip(screen.frame()), usable: flip(screen.visibleFrame()) })
    };
    screens.iter().filter_map(display).collect()
}

fn displays_changed(mtm: MainThreadMarker) {
    let displays = displays(mtm);
    if displays.is_empty() {
        return;
    }
    input::set_displays(displays.iter().map(|d| d.frame).collect());
    RUNTIME.with_borrow_mut(|runtime| {
        if let Some(runtime) = runtime {
            runtime.ticker = Ticker::new(mtm);
        }
    });
    handle(Event::Displays(displays), mtm);
}

// ---- Applications -----------------------------------------------------------------------------------------------------

fn watch_app(app: &NSRunningApplication) {
    let pid = app.processIdentifier();
    if pid <= 0 || pid == std::process::id() as i32 {
        return;
    }
    RUNTIME.with_borrow_mut(|runtime| {
        let Some(runtime) = runtime else { return };
        runtime.apps.entry(pid).or_insert_with(|| {
            let id = app.bundleIdentifier().or_else(|| app.localizedName()).map_or(String::new(), |s| s.to_string());
            Handle::start(pid, id, app.isHidden(), app.isActive())
        });
    });
}

/// The application could not be watched. It gets another chance when it next comes to the front.
fn forget(pid: i32) {
    on_main(move |_| {
        RUNTIME.with_borrow_mut(|runtime| runtime.as_mut().and_then(|r| r.apps.remove(&pid)));
    });
}

fn app_event(app: &NSRunningApplication, command: Command) {
    RUNTIME.with_borrow(|runtime| {
        if let Some(handle) = runtime.as_ref().and_then(|r| r.apps.get(&app.processIdentifier())) {
            handle.post(command);
        }
    });
}

fn app_quit(pid: i32, mtm: MainThreadMarker) {
    let gone = RUNTIME.with_borrow_mut(|runtime| {
        let Some(runtime) = runtime else { return Vec::new() };
        if let Some(app) = runtime.apps.remove(&pid) {
            app.post(Command::Stop);
        }
        runtime.owners.iter().filter(|(_, owner)| **owner == pid).map(|(id, _)| *id).collect()
    });
    gone.into_iter().for_each(|id| handle(Event::Closed(id), mtm));
}

fn observe(
    center: &NSNotificationCenter,
    name: &NSNotificationName,
    f: impl Fn(&NSNotification, MainThreadMarker) + 'static,
) {
    let block = RcBlock::new(move |notification: NonNull<NSNotification>| {
        let mtm = MainThreadMarker::new().expect("AppKit posts its notifications on the main thread");
        // SAFETY: the notification is valid for the duration of the block.
        f(unsafe { notification.as_ref() }, mtm);
    });
    // SAFETY: with no queue the block runs on the posting thread, which is checked above.
    let observer = unsafe { center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block) };
    // Observed for as long as the process lives.
    std::mem::forget(observer);
}

fn observe_app(name: &NSNotificationName, f: impl Fn(&NSRunningApplication, MainThreadMarker) + 'static) {
    observe(&NSWorkspace::sharedWorkspace().notificationCenter(), name, move |notification, mtm| {
        // SAFETY: reading a framework constant.
        let key: &AnyObject = unsafe { NSWorkspaceApplicationKey }.as_ref();
        let app = notification.userInfo().and_then(|info| info.objectForKey(key));
        if let Some(app) = app.and_then(|a| a.downcast::<NSRunningApplication>().ok()) {
            f(&app, mtm);
        }
    });
}

fn observe_everything() {
    // SAFETY: these are all framework constants.
    unsafe {
        observe_app(NSWorkspaceDidLaunchApplicationNotification, |app, _| {
            if app.activationPolicy() == NSApplicationActivationPolicy::Regular {
                watch_app(app);
            }
        });
        observe_app(NSWorkspaceDidActivateApplicationNotification, |app, _| {
            // Menu bar applications are only worth a thread once they show a window.
            watch_app(app);
            app_event(app, Command::Active(true));
        });
        observe_app(NSWorkspaceDidDeactivateApplicationNotification, |app, _| app_event(app, Command::Active(false)));
        observe_app(NSWorkspaceDidHideApplicationNotification, |app, _| app_event(app, Command::Hidden(true)));
        observe_app(NSWorkspaceDidUnhideApplicationNotification, |app, _| app_event(app, Command::Hidden(false)));
        observe_app(NSWorkspaceDidTerminateApplicationNotification, |app, mtm| app_quit(app.processIdentifier(), mtm));
        let workspace = NSWorkspace::sharedWorkspace().notificationCenter();
        observe(&workspace, NSWorkspaceActiveSpaceDidChangeNotification, |_, _| {
            RUNTIME.with_borrow(|r| r.iter().flat_map(|r| r.apps.values()).for_each(|a| a.post(Command::SpaceChanged)));
        });
        observe(&workspace, NSWorkspaceDidWakeNotification, |_, mtm| displays_changed(mtm));
        let center = NSNotificationCenter::defaultCenter();
        observe(&center, NSApplicationDidChangeScreenParametersNotification, |_, mtm| displays_changed(mtm));
    }
    let layout = NSString::from_str("com.apple.Carbon.TISNotifySelectedKeyboardInputSourceChanged");
    observe(&NSDistributedNotificationCenter::defaultCenter(), &layout, |_, _| {
        RUNTIME.with_borrow(|r| {
            if let Some(runtime) = r {
                input::configure(runtime.manager.config());
            }
        });
    });
}

// ---- Startup ----------------------------------------------------------------------------------------------------------

/// Whether Belinda has the Accessibility permission. With `ask`, macOS asks the user for it if not.
fn trusted(ask: bool) -> bool {
    // SAFETY: the key is a framework constant and the value a boolean, as documented.
    unsafe {
        let key: &CFType = kAXTrustedCheckOptionPrompt.as_ref();
        let options = CFDictionary::<CFType, CFType>::from_slices(&[key], &[CFBoolean::new(ask).as_ref()]);
        AXIsProcessTrustedWithOptions(Some(options.as_opaque()))
    }
}

/// Starts managing once the permission is there. The main thread stays free meanwhile, so that quitting works.
fn start_when_trusted(mtm: MainThreadMarker) {
    if !trusted(false) {
        after(Duration::from_secs(1), || on_main(start_when_trusted));
        return;
    }
    if let Err(e) = start(mtm) {
        complain(&e);
        let _ = std::fs::remove_file(ipc::socket_path());
        std::process::exit(1);
    }
}

/// Turns SIGINT and SIGTERM into a clean exit, so that no window stays parked. Call before starting any thread.
fn quit_on_signals() {
    // SAFETY: the set is initialized by sigemptyset before use, and threads started later inherit the mask.
    let set = unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGINT);
        libc::sigaddset(&mut set, libc::SIGTERM);
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        set
    };
    std::thread::spawn(move || {
        let mut signal = 0;
        // SAFETY: both pointers are valid.
        unsafe { libc::sigwait(&set, &mut signal) };
        emit(Event::Action(Action::Quit));
    });
}

/// Reloads the configuration when its file changes.
fn watch_config() {
    std::thread::spawn(|| {
        let stamp = || std::fs::metadata(Config::path()).and_then(|m| m.modified()).ok();
        let mut last = stamp();
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let now = stamp();
            // An editor that replaces the file makes it disappear for a moment.
            if now.is_some() && now != last {
                on_main(reload);
            }
            last = now.or(last);
        }
    });
}

const WAITING: &str = "Belinda is waiting for the Accessibility permission";

fn answer(request: &str) -> Result<String, String> {
    let (reply, wait) = mpsc::channel();
    match request.split_once(' ').unwrap_or((request, "")) {
        ("msg", action) => {
            let action = Action::parse(action)?;
            on_main(move |mtm| {
                if !managing() && !matches!(action, Action::Quit | Action::SettingsOpen) {
                    let _ = reply.send(Err(WAITING.to_string()));
                    return;
                }
                // Before acting on it: quitting does not come back.
                let _ = reply.send(Ok(String::new()));
                handle(Event::Action(action), mtm);
            });
        }
        ("windows", _) => on_main(move |_| {
            let state = RUNTIME.with_borrow(|r| r.as_ref().map(|r| r.manager.describe()));
            let _ = reply.send(state.map(|s| format!("{s}\n")).ok_or_else(|| WAITING.to_string()));
        }),
        ("input", _) => on_main(move |_| {
            let _ = reply.send(input::describe().ok_or_else(|| WAITING.to_string()));
        }),
        _ => return Err(format!("unknown request `{request}`")),
    }
    wait.recv_timeout(Duration::from_secs(4)).map_err(|_| "the main thread did not answer".to_string())?
}

/// Runs the window manager. Returns only when it cannot start.
pub fn run() -> Result<(), String> {
    let mtm = MainThreadMarker::new().ok_or("must start on the main thread")?;
    quit_on_signals();
    // First, so that a second instance stops here.
    ipc::serve(answer)?;
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    if trusted(true) {
        start(mtm)?;
    } else {
        menu::show(menu::Status::NeedsPermission, mtm);
        complain("Allow Belinda in System Settings > Privacy & Security > Accessibility. It starts by itself then.");
        start_when_trusted(mtm);
    }
    app.run();
    Ok(())
}

/// Opens the settings window of the running instance, or on its own when there is none.
pub fn open_settings() -> Result<(), String> {
    if ipc::running() {
        return ipc::request("msg settings-open").map(drop);
    }
    let mtm = MainThreadMarker::new().ok_or("must start on the main thread")?;
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    settings::open_alone(mtm);
    app.run();
    Ok(())
}

/// Starts managing windows. Needs the Accessibility permission.
fn start(mtm: MainThreadMarker) -> Result<(), String> {
    let config = Config::load().unwrap_or_else(|e| {
        complain(&format!("Using the default configuration. {e}"));
        Config::default()
    });
    let displays = displays(mtm);
    input::start(&config, displays.iter().map(|d| d.frame).collect())?;
    let runtime = Runtime {
        manager: Manager::new(config),
        apps: HashMap::new(),
        owners: HashMap::new(),
        started: Instant::now(),
        ticker: Ticker::new(mtm),
        swiping: false,
        travel: (0.0, 0.0),
    };
    RUNTIME.set(Some(runtime));
    // Before the first event, which adds the workspace to it.
    menu::show(menu::Status::Running, mtm);
    handle(Event::Displays(displays), mtm);
    observe_everything();
    for running in NSWorkspace::sharedWorkspace().runningApplications().iter() {
        if running.activationPolicy() == NSApplicationActivationPolicy::Regular {
            watch_app(&running);
        }
    }
    watch_config();
    Ok(())
}
