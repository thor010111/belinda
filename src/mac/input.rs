//! Keyboard shortcuts, scrolling, touchpad swipes and mouse buttons, from one event tap on the main run loop.
//!
//! The tap sits in front of all input, so the callback only looks things up and queues events.

use super::{emit, on_main, settings, touch};
use crate::action::Action;
use crate::config::{Bind, Config, Gestures};
use crate::geometry::Rect;
use crate::keys::{Key, Mods};
use crate::manager::Event;
use crate::swipe::UNITS_PER_VIEWPORT;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSEvent, NSEventPhase, NSEventType, NSTouchPhase};
use objc2_core_foundation::{CFData, CFMachPort, CFRetained, CFRunLoop, CFString, kCFRunLoopCommonModes};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventTapProxy,
    CGEventType,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::NonNull;

/// kCGEventGesture / NSEventTypeGesture: raw touches. Core Graphics has no public name for it.
const GESTURE: CGEventType = CGEventType(29);
/// Height of a touchpad relative to its width; touch positions are normalized on both axes.
const TOUCHPAD_ASPECT: f64 = 0.65;

/// Events without touches in a row before AppKit has to read the touchpads anew. A few are normal.
const PATIENCE: u32 = 10;
/// Events until the next try when that did not help.
const RETRY: u32 = 200;

const PHASE_BEGAN: i64 = 1;
const PHASE_ENDED: i64 = 4;
const PHASE_CANCELLED: i64 = 8;

#[derive(Clone, Copy, PartialEq)]
enum Source {
    Touches,
    Scroll,
}

/// What the touchpad has sent, for `belinda input`.
#[derive(Default)]
struct Seen {
    events: u64,
    without_touches: u64,
    /// Times AppKit had to read the touchpads anew, and touches seen since the last one.
    reconnects: u64,
    touches_since: u64,
    swipes: u64,
}

struct Input {
    tap: Option<CFRetained<CFMachPort>>,
    keys: HashMap<(Mods, u16), Bind>,
    wheel: HashMap<(Mods, Key), Bind>,
    mod_key: Mods,
    gestures: Gestures,
    displays: Vec<Rect>,
    /// What the swipe in progress comes from.
    swiping: Option<Source>,
    /// Average finger position of the last gesture event.
    fingers: Option<(f64, f64)>,
    /// Drop the momentum that follows a scroll we took.
    swallow_momentum: bool,
    /// The settings window waits for a shortcut to be typed.
    recording: bool,
    /// Gesture events without touches in a row.
    without_touches: u32,
    seen: Seen,
}

thread_local! {
    static INPUT: RefCell<Option<Input>> = const { RefCell::new(None) };
}

/// Starts listening. Needs the Accessibility permission.
pub fn start(config: &Config, displays: Vec<Rect>) -> Result<(), String> {
    let mut input = Input {
        tap: None,
        keys: HashMap::new(),
        wheel: HashMap::new(),
        mod_key: config.mod_key,
        gestures: config.gestures.clone(),
        displays,
        swiping: None,
        fingers: None,
        swallow_momentum: false,
        recording: false,
        without_touches: 0,
        seen: Seen::default(),
    };
    input.configure(config);
    let types =
        [CGEventType::KeyDown, CGEventType::ScrollWheel, CGEventType::LeftMouseDown, CGEventType::LeftMouseUp, GESTURE];
    let mask = types.iter().fold(0u64, |mask, t| mask | 1 << t.0);
    // SAFETY: the callback has the required signature and ignores its context.
    let tap = unsafe {
        CGEvent::tap_create(
            CGEventTapLocation::HIDEventTap,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::Default,
            mask,
            Some(callback),
            std::ptr::null_mut(),
        )
    };
    let tap = tap.ok_or("macOS refused the event tap; check the Accessibility permission")?;
    let source = CFMachPort::new_run_loop_source(None, Some(&tap), 0).ok_or("cannot listen to the event tap")?;
    let main = CFRunLoop::main().ok_or("no main run loop")?;
    // SAFETY: reading a framework constant.
    main.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
    CGEvent::tap_enable(&tap, true);
    input.tap = Some(tap);
    INPUT.set(Some(input));
    Ok(())
}

/// What the touchpad has sent, to tell why a swipe did nothing.
pub fn describe() -> Option<String> {
    INPUT.with_borrow(|input| {
        let input = input.as_ref()?;
        let Seen { events, without_touches, reconnects, touches_since, swipes } = &input.seen;
        let known = touch::devices().map_or("unknown".to_string(), |n| n.to_string());
        Some(format!(
            "Touchpads known to AppKit: {known}\nGesture events: {events}\n  without touches: {without_touches}\n  \
             without touches in a row, now: {}\nTouchpads read anew: {reconnects}\n  \
             events with touches since: {touches_since}\nSwipes begun: {swipes}\n",
            input.without_touches
        ))
    })
}

/// Applies a new configuration or keyboard layout.
pub fn configure(config: &Config) {
    INPUT.with_borrow_mut(|input| {
        if let Some(input) = input {
            input.configure(config);
        }
    });
}

/// Hands key presses to the settings window. Here, because shortcuts that Belinda or macOS already use never get there.
pub fn record(on: bool) {
    INPUT.with_borrow_mut(|input| {
        if let Some(input) = input {
            input.recording = on;
        }
    });
}

pub fn set_displays(displays: Vec<Rect>) {
    INPUT.with_borrow_mut(|input| {
        if let Some(input) = input {
            input.displays = displays;
        }
    });
}

unsafe extern "C-unwind" fn callback(
    _proxy: CGEventTapProxy,
    kind: CGEventType,
    event: NonNull<CGEvent>,
    _context: *mut c_void,
) -> *mut CGEvent {
    // SAFETY: the event is valid for the duration of the callback.
    let taken =
        INPUT.with_borrow_mut(|input| input.as_mut().is_some_and(|i| i.handle(kind, unsafe { event.as_ref() })));
    if taken { std::ptr::null_mut() } else { event.as_ptr() }
}

fn mods(event: &CGEvent) -> Mods {
    let flags = CGEvent::flags(Some(event));
    [
        (CGEventFlags::MaskControl, Mods::CTRL),
        (CGEventFlags::MaskAlternate, Mods::ALT),
        (CGEventFlags::MaskShift, Mods::SHIFT),
        (CGEventFlags::MaskCommand, Mods::CMD),
    ]
    .into_iter()
    .filter(|(flag, _)| flags.contains(*flag))
    .fold(Mods::default(), |all, (_, m)| all.with(m))
}

fn field(event: &CGEvent, field: CGEventField) -> i64 {
    CGEvent::integer_value_field(Some(event), field)
}

impl Input {
    fn configure(&mut self, config: &Config) {
        let layout = keyboard_layout();
        self.keys.clear();
        self.wheel.clear();
        for (chord, bind) in &config.binds {
            match chord.key {
                Key::Char(_) | Key::Code(_) => match chord.key.code(&layout) {
                    Some(code) => drop(self.keys.insert((chord.mods, code), bind.clone())),
                    None => eprintln!("belinda: no key types {:?} on this keyboard layout", chord.key),
                },
                wheel => drop(self.wheel.insert((chord.mods, wheel), bind.clone())),
            }
        }
        self.mod_key = config.mod_key;
        self.gestures = config.gestures.clone();
    }

    /// Returns whether the event is ours and must not reach applications.
    fn handle(&mut self, kind: CGEventType, event: &CGEvent) -> bool {
        match kind {
            CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput => {
                if let Some(tap) = &self.tap {
                    CGEvent::tap_enable(tap, true);
                }
                false
            }
            CGEventType::KeyDown => self.key(event),
            CGEventType::ScrollWheel => self.scroll(event),
            CGEventType::LeftMouseDown => {
                emit(Event::MouseDown);
                false
            }
            CGEventType::LeftMouseUp => {
                let at = CGEvent::location(Some(event));
                emit(Event::MouseUp { x: at.x, y: at.y });
                false
            }
            GESTURE => objc2::rc::autoreleasepool(|_| self.touches(event)),
            _ => false,
        }
    }

    fn key(&self, event: &CGEvent) -> bool {
        let code = field(event, CGEventField::KeyboardEventKeycode) as u16;
        // Never while another application is in front: that would leave it without a keyboard.
        if self.recording && MainThreadMarker::new().is_some_and(|m| NSApplication::sharedApplication(m).isActive()) {
            if field(event, CGEventField::KeyboardEventAutorepeat) == 0 {
                let mods = mods(event);
                on_main(move |mtm| settings::typed(mods, code, mtm));
            }
            return true;
        }
        let Some(bind) = self.keys.get(&(mods(event), code)) else { return false };
        if bind.repeat || field(event, CGEventField::KeyboardEventAutorepeat) == 0 {
            emit(Event::Action(bind.action.clone()));
        }
        true
    }

    fn begin(&mut self, source: Source, event: &CGEvent) {
        let at = CGEvent::location(Some(event));
        self.swiping = Some(source);
        emit(Event::SwipeBegin { x: at.x, y: at.y });
    }

    fn end(&mut self, cancelled: bool) {
        self.swiping = None;
        emit(Event::SwipeEnd { cancelled });
    }

    fn scroll(&mut self, event: &CGEvent) -> bool {
        if self.swiping == Some(Source::Touches) {
            return true; // macOS reads some multi-finger movement as scrolling too.
        }
        let held = mods(event);
        if field(event, CGEventField::ScrollWheelEventIsContinuous) == 0 {
            let up = field(event, CGEventField::ScrollWheelEventDeltaAxis1);
            let left = field(event, CGEventField::ScrollWheelEventDeltaAxis2);
            let key = match (up.signum(), left.signum()) {
                (1, _) => Key::WheelUp,
                (-1, _) => Key::WheelDown,
                (_, 1) => Key::WheelLeft,
                (_, -1) => Key::WheelRight,
                _ => return false,
            };
            let action: Option<Action> = self.wheel.get(&(held, key)).map(|b| b.action.clone());
            return action.map(|a| emit(Event::Action(a))).is_some();
        }

        let phase = field(event, CGEventField::ScrollWheelEventScrollPhase);
        if field(event, CGEventField::ScrollWheelEventMomentumPhase) != 0 {
            return self.swallow_momentum;
        }
        if phase == PHASE_BEGAN {
            self.swallow_momentum = false;
            // The swipe keeps going when the modifier is let go before the fingers are.
            if self.gestures.mod_scroll && held == self.mod_key && self.swiping.is_none() {
                self.begin(Source::Scroll, event);
            }
        }
        if self.swiping != Some(Source::Scroll) {
            return false;
        }
        if phase == PHASE_ENDED || phase == PHASE_CANCELLED {
            self.swallow_momentum = true;
            self.end(phase == PHASE_CANCELLED);
            return true;
        }
        // One point of scrolling moves the strip by one point.
        let at = CGEvent::location(Some(event));
        let width = self.displays.iter().find(|d| d.contains(at.x, at.y)).map_or(1600.0, |d| d.w);
        let dx = CGEvent::double_value_field(Some(event), CGEventField::ScrollWheelEventPointDeltaAxis2);
        let dy = CGEvent::double_value_field(Some(event), CGEventField::ScrollWheelEventPointDeltaAxis1);
        self.travel(dx * UNITS_PER_VIEWPORT / width, dy * UNITS_PER_VIEWPORT / width, true);
        true
    }

    fn travel(&self, dx: f64, dy: f64, directed: bool) {
        // Scroll deltas already follow the system's natural scrolling setting; undo the manager's own.
        let sign = if directed && !self.gestures.natural { -1.0 } else { 1.0 };
        let scale = self.gestures.sensitivity * sign;
        if dx != 0.0 || dy != 0.0 {
            emit(Event::SwipeMove { dx: dx * scale, dy: dy * scale });
        }
    }

    /// Follows a swipe with the configured number of fingers. Keeps it from macOS while it lasts.
    fn touches(&mut self, event: &CGEvent) -> bool {
        if self.gestures.fingers == 0 || self.swiping == Some(Source::Scroll) {
            return false;
        }
        let Some(native) = NSEvent::eventWithCGEvent(event) else { return false };
        // Pinches and rotations arrive as the same Core Graphics event type.
        if native.r#type() != NSEventType::Gesture {
            return false;
        }
        self.seen.events += 1;
        let swiping = self.swiping == Some(Source::Touches);
        if native.phase().intersects(NSEventPhase::Ended | NSEventPhase::Cancelled) {
            self.fingers = None;
            if swiping {
                self.end(false);
            }
            return swiping;
        }
        let (mut sum, mut count, mut landed, mut any) = ((0.0, 0.0), 0, false, false);
        for touch in native.allTouches().iter() {
            any = true;
            let phase = touch.phase();
            if !phase.intersects(NSTouchPhase::Ended | NSTouchPhase::Cancelled) {
                let at = touch.normalizedPosition();
                sum = (sum.0 + at.x, sum.1 + at.y);
                count += 1;
                landed |= phase == NSTouchPhase::Began;
            }
        }
        if !any {
            // Phase events without touches come in between samples. The fingers are still down.
            self.seen.without_touches += 1;
            self.without_touches = self.without_touches.wrapping_add(1);
            if self.without_touches % RETRY == PATIENCE {
                self.seen.reconnects += 1;
                self.seen.touches_since = 0;
                // Not from inside the event tap, which holds up all input.
                on_main(|_| {
                    if let Err(e) = touch::reconnect() {
                        eprintln!("belinda: cannot read the touchpads anew: {e}");
                    }
                });
            }
            return swiping;
        }
        self.without_touches = 0;
        self.seen.touches_since += 1;
        if count != self.gestures.fingers {
            self.fingers = None;
            if swiping {
                self.end(false);
            }
            return swiping;
        }
        let now = (sum.0 / count as f64, sum.1 / count as f64);
        let last = self.fingers.replace(now);
        if !swiping {
            self.seen.swipes += 1;
            self.begin(Source::Touches, event);
        } else if let Some(last) = last.filter(|_| !landed) {
            // Touch positions grow upward, swipes downward.
            let (dx, dy) = (now.0 - last.0, last.1 - now.1);
            self.travel(dx * UNITS_PER_VIEWPORT, dy * UNITS_PER_VIEWPORT * TOUCHPAD_ASPECT, false);
        }
        true
    }
}

// ---- Keyboard layout --------------------------------------------------------------------------------------------------

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    static kTISPropertyUnicodeKeyLayoutData: Option<&'static CFString>;
    fn TISCopyCurrentKeyboardLayoutInputSource() -> *mut c_void;
    fn TISGetInputSourceProperty(source: *mut c_void, key: Option<&CFString>) -> *const CFData;
    fn LMGetKbdType() -> u8;
    fn UCKeyTranslate(
        layout: *const u8,
        key_code: u16,
        action: u16,
        modifiers: u32,
        keyboard_type: u32,
        options: u32,
        dead_keys: *mut u32,
        capacity: usize,
        length: *mut usize,
        text: *mut u16,
    ) -> i32;
}

/// What every key types on its own, on the active keyboard layout. Main thread only.
pub fn keyboard_layout() -> HashMap<char, u16> {
    const ACTION_DISPLAY: u16 = 3;
    const NO_DEAD_KEYS: u32 = 1;
    let mut keys = HashMap::new();
    // SAFETY: the copied source is retained and wrapped at once, and its property stays valid while the source lives.
    // UCKeyTranslate gets the layout data, and buffers with their true capacity.
    unsafe {
        let Some(source) = NonNull::new(TISCopyCurrentKeyboardLayoutInputSource()) else { return keys };
        let source = CFRetained::from_raw(source.cast::<objc2_core_foundation::CFType>());
        let raw = CFRetained::as_ptr(&source).as_ptr().cast();
        let Some(data) = TISGetInputSourceProperty(raw, kTISPropertyUnicodeKeyLayoutData).as_ref() else {
            return keys;
        };
        let (layout, keyboard) = (data.byte_ptr(), u32::from(LMGetKbdType()));
        // Beyond 50 come the keypad and function keys.
        for code in 0..=50u16 {
            let (mut dead, mut length, mut text) = (0u32, 0usize, [0u16; 4]);
            let status = UCKeyTranslate(
                layout,
                code,
                ACTION_DISPLAY,
                0,
                keyboard,
                NO_DEAD_KEYS,
                &mut dead,
                text.len(),
                &mut length,
                text.as_mut_ptr(),
            );
            let typed = char::from_u32(text[0].into()).filter(|c| !c.is_control() && *c != ' ');
            if let Some(c) = typed.filter(|_| status == 0 && length == 1) {
                keys.entry(c).or_insert(code);
            }
        }
    }
    keys
}
