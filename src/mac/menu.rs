//! The menu bar item: shows the current workspace, or what Belinda is waiting for, opens the settings and
//! quits it.

use super::{handle, settings};
use crate::action::Action;
use crate::manager::Event;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSCellImagePosition, NSImage, NSMenu, NSMenuItem, NSStatusBar, NSStatusItem, NSVariableStatusItemLength,
    NSWorkspace,
};
use objc2_foundation::{NSString, NSURL};
use std::cell::RefCell;

const SETTINGS: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility";

#[derive(Clone, Copy, PartialEq)]
pub enum Status {
    NeedsPermission,
    Running,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and the class does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "BelindaMenuTarget"]
    struct Target;

    impl Target {
        #[unsafe(method(quit:))]
        fn quit(&self, _sender: Option<&AnyObject>) {
            handle(Event::Action(Action::Quit), self.mtm());
        }

        #[unsafe(method(showSettings:))]
        fn show_settings(&self, _sender: Option<&AnyObject>) {
            settings::open(self.mtm());
        }

        #[unsafe(method(openSettings:))]
        fn open_settings(&self, _sender: Option<&AnyObject>) {
            if let Some(url) = NSURL::URLWithString(&NSString::from_str(SETTINGS)) {
                NSWorkspace::sharedWorkspace().openURL(&url);
            }
        }
    }
);

impl Target {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        // SAFETY: NSObject's init takes no arguments and returns the object.
        unsafe { msg_send![super(this), init] }
    }
}

struct Item {
    item: Retained<NSStatusItem>,
    // Menu items do not retain their target.
    target: Retained<Target>,
    /// The workspace and count on display.
    workspace: Option<(usize, usize)>,
}

thread_local! {
    static ITEM: RefCell<Option<Item>> = const { RefCell::new(None) };
}

/// Shows `status` in the menu bar, adding the item on the first call.
pub fn show(status: Status, mtm: MainThreadMarker) {
    ITEM.with_borrow_mut(|slot| {
        let Item { item, target, .. } = slot.get_or_insert_with(|| Item {
            item: NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength),
            target: Target::new(mtm),
            workspace: None,
        });
        let (symbol, text) = match status {
            Status::NeedsPermission => ("exclamationmark.triangle", "Belinda needs the Accessibility permission"),
            Status::Running => ("rectangle.split.3x1", "Belinda is running"),
        };
        let text = NSString::from_str(text);
        if let Some(button) = item.button(mtm) {
            let image =
                NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(symbol), Some(&text));
            if image.is_none() {
                button.setTitle(&NSString::from_str("Belinda"));
            }
            button.setImage(image.as_deref());
            button.setImagePosition(NSCellImagePosition::ImageLeading);
            button.setToolTip(Some(&text));
        }
        let menu = NSMenu::new(mtm);
        // Without an action, AppKit shows it greyed out.
        menu.addItem(&entry(&text, None, target, mtm));
        if status == Status::NeedsPermission {
            let title = NSString::from_str("Open Accessibility Settings…");
            menu.addItem(&entry(&title, Some(sel!(openSettings:)), target, mtm));
        }
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        let settings = entry(&NSString::from_str("Settings…"), Some(sel!(showSettings:)), target, mtm);
        settings.setKeyEquivalent(&NSString::from_str(","));
        menu.addItem(&settings);
        menu.addItem(&entry(&NSString::from_str("Quit Belinda"), Some(sel!(quit:)), target, mtm));
        item.setMenu(Some(&menu));
    });
}

/// Shows the current workspace and the number of workspaces next to the icon. Cheap when neither changed.
pub fn show_workspace(position: (usize, usize), mtm: MainThreadMarker) {
    ITEM.with_borrow_mut(|slot| {
        let Some(slot) = slot.as_mut().filter(|s| s.workspace != Some(position)) else { return };
        slot.workspace = Some(position);
        let (current, count) = position;
        if let Some(button) = slot.item.button(mtm) {
            button.setTitle(&NSString::from_str(&format!("{current}/{count}")));
            button.setToolTip(Some(&NSString::from_str(&format!("Belinda: workspace {current} of {count}"))));
        }
    });
}

fn entry(title: &NSString, action: Option<Sel>, target: &Target, mtm: MainThreadMarker) -> Retained<NSMenuItem> {
    // SAFETY: `Target` implements every action passed here, and lives as long as the process.
    unsafe {
        let item = NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            title,
            action,
            &NSString::from_str(""),
        );
        item.setTarget(Some(target));
        item
    }
}
