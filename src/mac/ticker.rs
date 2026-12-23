//! Calls back once per frame of the display while something moves.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::NSScreen;
use objc2_foundation::{NSObject, NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes, NSTimer};
use objc2_quartz_core::{CACurrentMediaTime, CADisplayLink, CAFrameRateRange};

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and the class does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "BelindaTicker"]
    struct Target;

    unsafe impl NSObjectProtocol for Target {}

    impl Target {
        #[unsafe(method(frame:))]
        fn frame(&self, link: &CADisplayLink) {
            // Frames are evenly spaced, but this call comes a little late, and not always equally late.
            super::tick(CACurrentMediaTime() - link.timestamp(), self.mtm());
        }

        #[unsafe(method(fire:))]
        fn fire(&self, _timer: &NSTimer) {
            super::tick(0.0, self.mtm());
        }
    }
);

enum Source {
    Link(Retained<CADisplayLink>),
    /// Before macOS 14: a plain timer that knows nothing of the display. Exists only while running.
    Timer(Option<Retained<NSTimer>>),
}

pub struct Ticker {
    target: Retained<Target>,
    source: Source,
    rate: f32,
}

impl Ticker {
    /// Paused at first. Follows the fastest display; make a new one when the displays change.
    pub fn new(mtm: MainThreadMarker) -> Ticker {
        let target = Target::alloc(mtm).set_ivars(());
        // SAFETY: NSObject's init takes no arguments and returns the object.
        let target: Retained<Target> = unsafe { msg_send![super(target), init] };
        let screen = NSScreen::screens(mtm).iter().max_by_key(|s| s.maximumFramesPerSecond());
        let rate = screen.as_ref().map_or(60, |s| s.maximumFramesPerSecond()).max(60) as f32;
        let supported = |s: &Retained<NSScreen>| s.respondsToSelector(sel!(displayLinkWithTarget:selector:));
        let source = match screen.filter(supported) {
            Some(screen) => {
                let object: &AnyObject = target.as_ref();
                // SAFETY: the target implements the selector with the matching signature, on the main thread.
                let link = unsafe { screen.displayLinkWithTarget_selector(object, sel!(frame:)) };
                // Left a choice, a display with a variable rate slows down in the middle of a movement.
                link.setPreferredFrameRateRange(CAFrameRateRange::new(rate, rate, rate));
                link.setPaused(true);
                // SAFETY: this is the main thread's own run loop, and the mode a framework constant.
                unsafe { link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes) };
                Source::Link(link)
            }
            None => Source::Timer(None),
        };
        Ticker { target, source, rate }
    }

    pub fn run(&mut self, on: bool) {
        match &mut self.source {
            Source::Link(link) => {
                if link.isPaused() == on {
                    link.setPaused(!on);
                }
            }
            Source::Timer(timer) if on => {
                if timer.is_none() {
                    let object: &AnyObject = self.target.as_ref();
                    // SAFETY: the target implements the selector with the matching signature, on the main thread.
                    *timer = Some(unsafe {
                        NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                            1.0 / self.rate.min(120.0) as f64,
                            object,
                            sel!(fire:),
                            None,
                            true,
                        )
                    });
                }
            }
            Source::Timer(timer) => {
                if let Some(timer) = timer.take() {
                    timer.invalidate();
                }
            }
        }
    }
}

impl Drop for Ticker {
    fn drop(&mut self) {
        self.run(false);
        if let Source::Link(link) = &self.source {
            link.invalidate();
        }
    }
}
