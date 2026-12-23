//! A pretend Mac: applies the manager's effects the way macOS would and feeds the consequences back.
#![allow(dead_code)]

use belinda::action::Action;
use belinda::config::Config;
use belinda::geometry::{Rect, WindowId};
use belinda::manager::{Display, Effect, Event, Manager, WindowInfo};
use std::collections::BTreeMap;

pub struct Mac {
    pub manager: Manager,
    pub now: f64,
    pub displays: Vec<Display>,
    pub frames: BTreeMap<WindowId, Rect>,
    pub minimums: BTreeMap<WindowId, (f64, f64)>,
    pub focused: Option<WindowId>,
    /// Every effect since the last `clear`.
    pub log: Vec<Effect>,
    /// Deliver focus confirmations; off to test how the manager copes.
    pub confirm_focus: bool,
}

pub fn display(id: u32, x: f64, y: f64, w: f64, h: f64) -> Display {
    let frame = Rect::new(x, y, w, h);
    Display { id, key: format!("display-{id}"), frame, usable: Rect::new(x, y + 25.0, w, h - 25.0) }
}

impl Mac {
    /// One 1616 x 925 display. With the default gap of 8 the viewport is 1600 x 884, a slot 1608 and a half column 796.
    pub fn new(config: &str) -> Mac {
        Mac::with_displays(config, vec![display(1, 0.0, 0.0, 1616.0, 925.0)])
    }

    pub fn with_displays(config: &str, displays: Vec<Display>) -> Mac {
        let mut mac = Mac {
            manager: Manager::new(Config::parse(config).unwrap()),
            now: 100.0,
            displays,
            frames: BTreeMap::new(),
            minimums: BTreeMap::new(),
            focused: None,
            log: Vec::new(),
            confirm_focus: true,
        };
        mac.set_displays(mac.displays.clone());
        mac
    }

    pub fn set_displays(&mut self, displays: Vec<Display>) {
        self.displays = displays.clone();
        self.send(Event::Displays(displays));
    }

    /// Sends one event without letting time pass.
    pub fn send(&mut self, event: Event) {
        let effects = self.manager.handle(event, self.now);
        self.apply(effects);
    }

    pub fn apply(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            self.log.push(effect.clone());
            match effect {
                Effect::Place { id, frame, settled, .. } => {
                    let (min_w, min_h) = self.minimums.get(&id).copied().unwrap_or_default();
                    let actual = Rect { w: frame.w.max(min_w), h: frame.h.max(min_h), ..frame };
                    self.frames.insert(id, actual);
                    if settled && actual != frame {
                        self.send(Event::Refused { id, requested: frame, actual });
                    }
                }
                Effect::Focus(id) => {
                    self.focused = Some(id);
                    if self.confirm_focus {
                        self.send(Event::Focused(id));
                    }
                }
                Effect::FocusNone => self.focused = None,
                _ => {}
            }
        }
        self.manager.check();
    }

    /// Runs the clock at 120 Hz.
    pub fn run(&mut self, seconds: f64) {
        let end = self.now + seconds;
        while self.now < end {
            self.now += 1.0 / 120.0;
            let effects = self.manager.tick(self.now);
            self.apply(effects);
        }
    }

    pub fn settle(&mut self) {
        self.run(1.5);
        assert_eq!(self.manager.next_tick(), None, "still busy after 1.5 seconds");
    }

    pub fn open_as(&mut self, id: WindowId, app: &str, title: &str, frame: Rect, floating: bool) {
        let (min_w, min_h) = self.minimums.get(&id).copied().unwrap_or_default();
        let frame = Rect { w: frame.w.max(min_w), h: frame.h.max(min_h), ..frame };
        self.frames.insert(id, frame);
        let info = WindowInfo { id, pid: id as i32, app_id: app.into(), title: title.into(), frame, floating };
        self.send(Event::Opened(info));
    }

    /// Opens windows one after another, each taking focus as on a real Mac.
    pub fn open(&mut self, ids: impl IntoIterator<Item = WindowId>) {
        for id in ids {
            self.open_as(id, "app", "window", Rect::new(300.0, 200.0, 700.0, 500.0), false);
            self.user_focus(id);
            self.settle();
        }
    }

    /// Focus moved by something other than the manager.
    pub fn user_focus(&mut self, id: WindowId) {
        self.focused = Some(id);
        self.send(Event::Focused(id));
    }

    pub fn act(&mut self, action: &str) {
        self.send(Event::Action(Action::parse(action).unwrap()));
        self.settle();
    }

    pub fn close(&mut self, id: WindowId) {
        self.frames.remove(&id);
        self.send(Event::Closed(id));
        self.settle();
    }

    pub fn x(&self, id: WindowId) -> f64 {
        self.frames[&id].x
    }

    /// Whether the whole window is on some display.
    pub fn on_screen(&self, id: WindowId) -> bool {
        let f = self.frames[&id];
        self.displays.iter().any(|d| d.frame.intersection_area(&f) >= f.w * f.h - 0.5)
    }

    /// How much of the window shows on any display, in square points.
    pub fn showing(&self, id: WindowId) -> f64 {
        self.displays.iter().map(|d| d.frame.intersection_area(&self.frames[&id])).sum()
    }
}
