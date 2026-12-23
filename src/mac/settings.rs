//! The settings window. It edits the configuration file, which stays the only place where settings are kept.
//!
//! AppKit calls back into this module while it is being told things, so nothing here stays borrowed across a call to it.

use super::{input, reload};
use crate::action::{Action, describe};
use crate::anim::Curve;
use crate::config::{Config, Rule};
use crate::keys::{Chord, Mods};
use crate::settings::{self as model, Document, Kind, Pane, Row, SETTINGS, Setting, Value};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::{
    NSArray, NSBundle, NSFileManager, NSInteger, NSNotification, NSPoint, NSRect, NSSize, NSString, NSURL,
};
use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::rc::Rc;

const WIDTH: f64 = 640.0;
const LIST_HEIGHT: f64 = 520.0;
const MODS: [(Mods, &str); 4] =
    [(Mods::CTRL, "⌃ Control"), (Mods::ALT, "⌥ Option"), (Mods::SHIFT, "⇧ Shift"), (Mods::CMD, "⌘ Command")];

const OPENS: [&str; 4] = ["Automatic", "Tiled", "Floating", "Not managed"];
const RULE_WIDTHS: [f64; 5] = [0.333, 0.5, 0.667, 0.8, 1.0];
/// Columns of the application list.
const OPENS_COLUMN: isize = 1;
const WORKSPACE_COLUMN: isize = 2;
const WIDTH_COLUMN: isize = 3;

fn s(text: &str) -> Retained<NSString> {
    NSString::from_str(text)
}

enum Control {
    Flag(Retained<NSButton>),
    Number(Retained<NSTextField>, Retained<NSStepper>),
    Text(Retained<NSTextField>),
    Choice(Retained<NSPopUpButton>),
}

/// A shortcut being typed.
#[derive(Clone, PartialEq)]
struct Recording {
    action: String,
    /// The shortcut it replaces.
    old: Option<String>,
    /// What was typed cannot be used.
    refused: bool,
}

struct Ui {
    window: Retained<NSWindow>,
    // Controls, tables and the window do not retain it.
    target: Retained<Target>,
    /// In the order of `SETTINGS`.
    controls: Vec<Control>,
    mods: Vec<Retained<NSButton>>,
    search: Retained<NSSearchField>,
    shortcuts: Retained<NSTableView>,
    rules: Retained<NSTableView>,
    /// Quit when the window closes.
    alone: bool,

    /// The file as shown. Nothing is written if it has changed since.
    document: RefCell<Document>,
    config: RefCell<Config>,
    /// The file has a mistake, so there is nothing to change yet.
    broken: Cell<bool>,
    rows: RefCell<Vec<Row>>,
    recording: RefCell<Option<Recording>>,
    monitor: RefCell<Option<Retained<AnyObject>>>,
}

thread_local! {
    static UI: RefCell<Option<Rc<Ui>>> = const { RefCell::new(None) };
}

fn ui() -> Option<Rc<Ui>> {
    UI.with_borrow(Clone::clone)
}

/// Shows the window, or brings it to the front.
pub fn open(mtm: MainThreadMarker) {
    show(false, mtm);
}

/// Shows the window without a window manager running, until it is closed.
pub fn open_alone(mtm: MainThreadMarker) {
    show(true, mtm);
}

fn show(alone: bool, mtm: MainThreadMarker) {
    let ui = ui().unwrap_or_else(|| {
        let ui = Rc::new(Ui::new(alone, mtm));
        UI.set(Some(ui.clone()));
        ui.window.center();
        ui
    });
    #[allow(deprecated)] // The replacement needs macOS 14 and may be declined.
    NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
    ui.window.makeKeyAndOrderFront(None);
    ui.refresh();
}

/// Shows the configuration as it is now, if the window is open.
pub fn refresh(_mtm: MainThreadMarker) {
    if let Some(ui) = ui().filter(|ui| ui.window.isVisible()) {
        ui.refresh();
    }
}

/// A key was pressed while a shortcut was being recorded.
pub fn typed(mods: Mods, code: u16, _mtm: MainThreadMarker) {
    if let Some(ui) = ui() {
        ui.typed(mods, code);
    }
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and the class does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "BelindaSettingsTarget"]
    #[ivars = ()]
    struct Target;

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for Target {}

    impl Target {
        #[unsafe(method(changed:))]
        fn changed(&self, sender: &NSControl) {
            with_ui(|ui| ui.changed(sender.tag() as usize));
        }

        #[unsafe(method(stepped:))]
        fn stepped(&self, sender: &NSStepper) {
            with_ui(|ui| ui.stepped(sender.tag() as usize));
        }

        #[unsafe(method(modsChanged:))]
        fn mods_changed(&self, _sender: &NSControl) {
            with_ui(Ui::mods_changed);
        }

        #[unsafe(method(search:))]
        fn search(&self, _sender: &NSControl) {
            with_ui(|ui| {
                ui.stop_recording();
                ui.show_shortcuts();
            });
        }

        #[unsafe(method(record:))]
        fn record(&self, sender: &NSView) {
            with_ui(|ui| ui.record_row(sender, false));
        }

        #[unsafe(method(addShortcut:))]
        fn add_shortcut(&self, sender: &NSView) {
            with_ui(|ui| ui.record_row(sender, true));
        }

        #[unsafe(method(removeShortcut:))]
        fn remove_shortcut(&self, sender: &NSView) {
            with_ui(|ui| ui.remove_shortcut(sender));
        }

        #[unsafe(method(openApplication:))]
        fn open_application(&self, _sender: &NSControl) {
            with_ui(|ui| {
                ui.choose_app("Choose an application to open with a shortcut.", |ui, path| {
                    let name = path.file_stem().unwrap_or_default().to_string_lossy();
                    ui.search.setStringValue(&s(""));
                    ui.record(model::open_app(&name), None);
                });
            });
        }

        #[unsafe(method(resetShortcuts:))]
        fn reset_shortcuts(&self, _sender: &NSControl) {
            with_ui(|ui| {
                ui.stop_recording();
                ui.ask(
                    "Restore the default shortcuts?",
                    "This removes the shortcuts you have added or changed.",
                    "Restore",
                    |ui| ui.edit(Document::reset_keybinds),
                );
            });
        }

        #[unsafe(method(ruleChanged:))]
        fn rule_changed(&self, sender: &NSPopUpButton) {
            with_ui(|ui| ui.rule_changed(sender));
        }

        #[unsafe(method(addRule:))]
        fn add_rule(&self, _sender: &NSControl) {
            with_ui(|ui| ui.choose_app("Choose an application to decide how its windows open.", Ui::add_rule));
        }

        #[unsafe(method(removeRule:))]
        fn remove_rule(&self, sender: &NSView) {
            with_ui(|ui| {
                if let Ok(row) = usize::try_from(ui.rules.rowForView(sender)) {
                    ui.edit(|d| d.remove_rule(row));
                }
            });
        }

        #[unsafe(method(openFile:))]
        fn open_file(&self, _sender: Option<&AnyObject>) {
            with_ui(Ui::open_file);
        }
    }

    // SAFETY: the signatures match the protocol.
    unsafe impl NSWindowDelegate for Target {
        #[unsafe(method(windowDidResignKey:))]
        fn resigned_key(&self, _notification: &NSNotification) {
            with_ui(Ui::stop_recording);
        }

        #[unsafe(method(windowWillClose:))]
        fn will_close(&self, _notification: &NSNotification) {
            with_ui(|ui| {
                ui.stop_recording();
                // Finishes typing in a field, which saves it.
                ui.window.makeFirstResponder(None);
                if ui.alone {
                    NSApplication::sharedApplication(self.mtm()).terminate(None);
                }
            });
        }
    }

    // SAFETY: the signatures match the protocol.
    unsafe impl NSControlTextEditingDelegate for Target {}

    // SAFETY: the signatures match the protocol.
    unsafe impl NSTableViewDataSource for Target {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn number_of_rows(&self, table: &NSTableView) -> NSInteger {
            // Asked for the first time before the window is complete.
            let Some(ui) = ui() else { return 0 };
            let count = if ui.is_rules(table) { ui.config.borrow().rules.len() } else { ui.rows.borrow().len() };
            count as NSInteger
        }
    }

    // SAFETY: the signatures match the protocol.
    unsafe impl NSTableViewDelegate for Target {
        #[unsafe(method_id(tableView:viewForTableColumn:row:))]
        fn view(&self, table: &NSTableView, column: Option<&NSTableColumn>, row: NSInteger) -> Option<Retained<NSView>> {
            let column = column.map(|c| table.columnWithIdentifier(&c.identifier()));
            ui().and_then(|ui| ui.cell_view(table, usize::try_from(row).ok()?, column))
        }

        #[unsafe(method(tableView:isGroupRow:))]
        fn is_group(&self, table: &NSTableView, row: NSInteger) -> bool {
            ui().is_some_and(|ui| {
                !ui.is_rules(table) && matches!(ui.rows.borrow().get(row as usize), Some(Row::Group(_)))
            })
        }

        #[unsafe(method(tableView:shouldSelectRow:))]
        fn should_select(&self, _table: &NSTableView, _row: NSInteger) -> bool {
            false
        }
    }
);

fn with_ui(f: impl FnOnce(&Ui)) {
    if let Some(ui) = ui() {
        f(&ui);
    }
}

// ---- Building ---------------------------------------------------------------------------------------------------------

fn label(text: &str, mtm: MainThreadMarker) -> Retained<NSTextField> {
    NSTextField::labelWithString(&s(text), mtm)
}

fn note(text: &str, width: f64, mtm: MainThreadMarker) -> Retained<NSTextField> {
    let note = NSTextField::wrappingLabelWithString(&s(text), mtm);
    note.setFont(Some(&NSFont::systemFontOfSize(NSFont::smallSystemFontSize())));
    note.setTextColor(Some(&NSColor::secondaryLabelColor()));
    note.setPreferredMaxLayoutWidth(width);
    note.setSelectable(false);
    note
}

/// A view for a list cell, centered vertically.
fn cell(content: &NSView, fill: bool, mtm: MainThreadMarker) -> Retained<NSView> {
    let cell = NSView::new(mtm);
    content.setTranslatesAutoresizingMaskIntoConstraints(false);
    cell.addSubview(content);
    content.leadingAnchor().constraintEqualToAnchor(&cell.leadingAnchor()).setActive(true);
    content.centerYAnchor().constraintEqualToAnchor(&cell.centerYAnchor()).setActive(true);
    let trailing = (content.trailingAnchor(), cell.trailingAnchor());
    if fill {
        trailing.0.constraintEqualToAnchor(&trailing.1).setActive(true);
    } else {
        trailing.0.constraintLessThanOrEqualToAnchor(&trailing.1).setActive(true);
    }
    cell
}

fn stack(
    views: &[&NSView],
    orientation: NSUserInterfaceLayoutOrientation,
    spacing: f64,
    mtm: MainThreadMarker,
) -> Retained<NSStackView> {
    let stack = NSStackView::stackViewWithViews(&NSArray::from_slice(views), mtm);
    stack.setOrientation(orientation);
    stack.setSpacing(spacing);
    if orientation == NSUserInterfaceLayoutOrientation::Vertical {
        stack.setAlignment(NSLayoutAttribute::Leading);
    }
    stack
}

fn row(views: &[&NSView], mtm: MainThreadMarker) -> Retained<NSStackView> {
    stack(views, NSUserInterfaceLayoutOrientation::Horizontal, 8.0, mtm)
}

fn rect(width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height))
}

impl Target {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        // SAFETY: NSObject's init takes no arguments and returns the object.
        unsafe { msg_send![super(this), init] }
    }

    fn wire(&self, control: &NSControl, action: Sel) {
        // SAFETY: `Target` implements every action passed here with this kind of sender, and lives as long as `Ui`.
        unsafe {
            control.setTarget(Some(self));
            control.setAction(Some(action));
        }
    }

    fn button(&self, title: &str, action: Sel) -> Retained<NSButton> {
        // SAFETY: as in `wire`.
        unsafe { NSButton::buttonWithTitle_target_action(&s(title), Some(self), Some(action), self.mtm()) }
    }

    /// A small button with a symbol, described for the tooltip and for VoiceOver.
    fn symbol(&self, symbol: &str, about: &str, action: Sel) -> Retained<NSButton> {
        let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(&s(symbol), Some(&s(about)));
        let button = self.button(about, action);
        if let Some(image) = image {
            button.setImage(Some(&image));
            button.setImagePosition(NSCellImagePosition::ImageOnly);
        }
        button.setBordered(false);
        button.setToolTip(Some(&s(about)));
        button
    }

    fn control(&self, index: usize, setting: &Setting) -> Control {
        let mtm = self.mtm();
        let control = match &setting.kind {
            Kind::Flag => {
                // SAFETY: as in `wire`.
                let check = unsafe {
                    NSButton::checkboxWithTitle_target_action(&s(setting.label), Some(self), Some(sel!(changed:)), mtm)
                };
                Control::Flag(check)
            }
            Kind::Choice(choices) => {
                let popup = NSPopUpButton::initWithFrame_pullsDown(NSPopUpButton::alloc(mtm), rect(0.0, 0.0), false);
                for (title, _) in *choices {
                    popup.addItemWithTitle(&s(title));
                }
                self.wire(&popup, sel!(changed:));
                Control::Choice(popup)
            }
            kind => {
                let field = NSTextField::textFieldWithString(&s(""), mtm);
                self.wire(&field, sel!(changed:));
                if let Some(cell) = field.cell() {
                    cell.setSendsActionOnEndEditing(true);
                }
                let width = if kind.step().is_some() { 64.0 } else { 160.0 };
                field.widthAnchor().constraintEqualToConstant(width).setActive(true);
                match kind.step() {
                    Some((step, range)) => {
                        field.setAlignment(NSTextAlignment::Right);
                        let stepper = NSStepper::new(mtm);
                        stepper.setMinValue(range.start);
                        stepper.setMaxValue(range.end);
                        stepper.setIncrement(step);
                        stepper.setValueWraps(false);
                        stepper.setAccessibilityLabel(Some(&s(setting.label)));
                        stepper.setTag(index as NSInteger);
                        self.wire(&stepper, sel!(stepped:));
                        Control::Number(field, stepper)
                    }
                    None => Control::Text(field),
                }
            }
        };
        control.main().setTag(index as NSInteger);
        control.main().setAccessibilityLabel(Some(&s(setting.label)));
        control
    }

    fn table(&self, columns: &[(&str, f64)]) -> (Retained<NSTableView>, Retained<NSScrollView>) {
        let mtm = self.mtm();
        let table = NSTableView::new(mtm);
        for (title, width) in columns {
            let column = NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), &s(title));
            column.setTitle(&s(title));
            column.setWidth(*width);
            column.setMinWidth(*width);
            table.addTableColumn(&column);
        }
        table.setRowHeight(28.0);
        table.setAllowsColumnReordering(false);
        table.setAllowsColumnResizing(false);
        table.setColumnAutoresizingStyle(NSTableViewColumnAutoresizingStyle::FirstColumnOnlyAutoresizingStyle);
        table.setUsesAlternatingRowBackgroundColors(true);
        table.setFloatsGroupRows(false);
        // SAFETY: the target implements both protocols and lives as long as the table.
        unsafe {
            table.setDataSource(Some(ProtocolObject::from_ref(self)));
            table.setDelegate(Some(ProtocolObject::from_ref(self)));
        }
        let scroll = NSScrollView::new(mtm);
        scroll.setDocumentView(Some(&table));
        scroll.setHasVerticalScroller(true);
        scroll.setBorderType(NSBorderType::BezelBorder);
        (table, scroll)
    }
}

impl Control {
    fn main(&self) -> &NSControl {
        match self {
            Control::Flag(c) => c,
            Control::Number(c, _) | Control::Text(c) => c,
            Control::Choice(c) => c,
        }
    }

    fn enable(&self, on: bool) {
        self.main().setEnabled(on);
        if let Control::Number(_, stepper) = self {
            stepper.setEnabled(on);
        }
    }
}

/// Labels on the left, controls on the right.
fn form(pane: Pane, controls: &[Control], mtm: MainThreadMarker) -> Retained<NSGridView> {
    let grid = NSGridView::gridViewWithNumberOfColumns_rows(2, 0, mtm);
    grid.setRowSpacing(10.0);
    grid.setColumnSpacing(10.0);
    grid.setRowAlignment(NSGridRowAlignment::FirstBaseline);
    let empty = || NSGridCell::emptyContentView(mtm);
    let add = |left: &NSView, right: &NSView| {
        grid.addRowWithViews(&NSArray::from_slice(&[left, right]));
    };
    for (setting, control) in SETTINGS.iter().zip(controls).filter(|(s, _)| s.pane == pane) {
        let title = label(&format!("{}:", setting.label), mtm);
        match control {
            Control::Flag(check) => add(&empty(), check),
            Control::Choice(popup) => add(&title, popup),
            Control::Text(field) => add(&title, &row(&[field, &label(setting.kind.unit(), mtm)], mtm)),
            Control::Number(field, stepper) => {
                let line = row(&[field, stepper, &label(setting.kind.unit(), mtm)], mtm);
                add(&title, &line);
            }
        }
        if !setting.note.is_empty() {
            add(&empty(), &note(setting.note, 330.0, mtm));
            grid.rowAtIndex(grid.numberOfRows() - 1).setTopPadding(-5.0);
        }
    }
    grid.columnAtIndex(0).setXPlacement(NSGridCellPlacement::Trailing);
    grid.columnAtIndex(0).setWidth(260.0);
    grid
}

/// A tab with its content at the top.
fn tab(
    title: &str,
    symbol: &str,
    content: &NSView,
    height: Option<f64>,
    mtm: MainThreadMarker,
) -> Retained<NSTabViewItem> {
    let view = NSView::initWithFrame(NSView::alloc(mtm), rect(WIDTH, height.unwrap_or(100.0)));
    content.setTranslatesAutoresizingMaskIntoConstraints(false);
    view.addSubview(content);
    let edge = 20.0;
    content.topAnchor().constraintEqualToAnchor_constant(&view.topAnchor(), edge).setActive(true);
    content.leadingAnchor().constraintEqualToAnchor_constant(&view.leadingAnchor(), edge).setActive(true);
    content.trailingAnchor().constraintEqualToAnchor_constant(&view.trailingAnchor(), -edge).setActive(true);
    content.bottomAnchor().constraintEqualToAnchor_constant(&view.bottomAnchor(), -edge).setActive(true);
    view.widthAnchor().constraintEqualToConstant(WIDTH).setActive(true);
    if let Some(height) = height {
        view.heightAnchor().constraintEqualToConstant(height).setActive(true);
    }
    let controller = NSViewController::new(mtm);
    controller.setView(&view);
    controller.setTitle(Some(&s(title)));
    controller.setPreferredContentSize(view.fittingSize());
    let item = NSTabViewItem::tabViewItemWithViewController(&controller);
    item.setLabel(&s(title));
    item.setImage(NSImage::imageWithSystemSymbolName_accessibilityDescription(&s(symbol), None).as_deref());
    item
}

/// Belinda has no menu bar of its own, but the key equivalents in its menus still work.
fn add_main_menu(mtm: MainThreadMarker) {
    let app = NSApplication::sharedApplication(mtm);
    if app.mainMenu().is_some() {
        return;
    }
    let menu = NSMenu::new(mtm);
    for title in ["Undo z", "Cut x", "Copy c", "Paste v", "Select All a", "Close w"] {
        let (title, key) = title.rsplit_once(' ').unwrap_or((title, ""));
        let action = match key {
            "z" => sel!(undo:),
            "x" => sel!(cut:),
            "c" => sel!(copy:),
            "v" => sel!(paste:),
            "a" => sel!(selectAll:),
            _ => sel!(performClose:),
        };
        // SAFETY: standard actions for whatever has the keyboard.
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &s(title), Some(action), &s(key))
        };
        menu.addItem(&item);
    }
    let bar = NSMenu::new(mtm);
    let holder = NSMenuItem::new(mtm);
    holder.setSubmenu(Some(&menu));
    bar.addItem(&holder);
    app.setMainMenu(Some(&bar));
}

impl Ui {
    fn new(alone: bool, mtm: MainThreadMarker) -> Ui {
        add_main_menu(mtm);
        let vertical = NSUserInterfaceLayoutOrientation::Vertical;
        let target = Target::new(mtm);
        let controls: Vec<Control> = SETTINGS.iter().enumerate().map(|(i, s)| target.control(i, s)).collect();

        let file = row(&[&target.button("Edit Configuration File…", sel!(openFile:))], mtm);
        let about = note("Every setting is kept in this file. Changes here and there take effect at once.", 330.0, mtm);
        let general = form(Pane::General, &controls, mtm);
        general.addRowWithViews(&NSArray::from_slice(&[&*NSGridCell::emptyContentView(mtm), &**file]));
        general.rowAtIndex(general.numberOfRows() - 1).setTopPadding(16.0);
        general.addRowWithViews(&NSArray::from_slice(&[&*NSGridCell::emptyContentView(mtm), &**about]));

        // Shortcuts
        let mods: Vec<_> = MODS
            .iter()
            .map(|(_, title)| {
                // SAFETY: as in `Target::wire`.
                unsafe {
                    NSButton::checkboxWithTitle_target_action(&s(title), Some(&target), Some(sel!(modsChanged:)), mtm)
                }
            })
            .collect();
        let mod_title = label("Mod keys:", mtm);
        let mut mod_row: Vec<&NSView> = vec![&mod_title];
        mod_row.extend(mods.iter().map(|m| -> &NSView { m }));
        let mod_row = row(&mod_row, mtm);
        let mod_note = note(
            "Most shortcuts start with these. Changing them changes all of those shortcuts. To change a single one, click \
             it and press the new keys; Escape cancels.",
            WIDTH - 40.0,
            mtm,
        );
        let search = NSSearchField::new(mtm);
        search.setPlaceholderString(Some(&s("Search actions and shortcuts")));
        target.wire(&search, sel!(search:));
        let (shortcuts, shortcut_scroll) = target.table(&[("Action", 340.0), ("Shortcut", 150.0), ("", 50.0)]);
        let buttons = row(
            &[
                &target.button("Add Shortcut to Open an Application…", sel!(openApplication:)),
                &target.button("Restore Defaults…", sel!(resetShortcuts:)),
            ],
            mtm,
        );
        let shortcut_pane = stack(&[&mod_row, &mod_note, &search, &shortcut_scroll, &buttons], vertical, 10.0, mtm);

        // Applications
        let rule_note = note(
            "How the windows of an application open. Floating windows stay out of the strip; Belinda leaves windows that are \
             not managed alone. If several entries fit a window, later ones win.",
            WIDTH - 40.0,
            mtm,
        );
        let (rules, rule_scroll) = target.table(&[
            ("Application", 200.0),
            ("Windows open", 120.0),
            ("Workspace", 90.0),
            ("Width", 95.0),
            ("", 24.0),
        ]);
        let add_rule = target.button("Add Application…", sel!(addRule:));
        let rule_pane = stack(&[&rule_note, &rule_scroll, &add_rule], vertical, 10.0, mtm);
        for (view, pane) in [(&*shortcut_scroll, &shortcut_pane), (&*rule_scroll, &rule_pane)] {
            view.widthAnchor().constraintEqualToAnchor(&pane.widthAnchor()).setActive(true);
        }
        search.widthAnchor().constraintEqualToAnchor(&shortcut_pane.widthAnchor()).setActive(true);

        let tabs = NSTabViewController::new(mtm);
        tabs.setTabStyle(NSTabViewControllerTabStyle::Toolbar);
        for item in [
            tab("General", "gearshape", &general, None, mtm),
            tab("Layout", "rectangle.split.3x1", &form(Pane::Layout, &controls, mtm), None, mtm),
            tab("Trackpad", "hand.draw", &form(Pane::Trackpad, &controls, mtm), None, mtm),
            tab("Shortcuts", "keyboard", &shortcut_pane, Some(LIST_HEIGHT), mtm),
            tab("Applications", "macwindow.on.rectangle", &rule_pane, Some(LIST_HEIGHT), mtm),
        ] {
            tabs.addTabViewItem(&item);
        }
        let window = NSWindow::windowWithContentViewController(&tabs);
        window
            .setStyleMask(NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Miniaturizable);
        window.setToolbarStyle(NSWindowToolbarStyle::Preference);
        // SAFETY: `Ui` keeps the window.
        unsafe { window.setReleasedWhenClosed(false) };
        window.setDelegate(Some(ProtocolObject::from_ref(&*target)));

        Ui {
            window,
            target,
            controls,
            mods,
            search,
            shortcuts,
            rules,
            alone,
            document: RefCell::new(Document::new("")),
            config: RefCell::new(Config::default()),
            broken: Cell::new(false),
            rows: RefCell::default(),
            recording: RefCell::default(),
            monitor: RefCell::default(),
        }
    }

    fn mtm(&self) -> MainThreadMarker {
        self.target.mtm()
    }

    fn is_rules(&self, table: &NSTableView) -> bool {
        std::ptr::eq(table, &*self.rules)
    }

    // ---- Showing --------------------------------------------------------------------------------------------------

    fn refresh(&self) {
        let loaded = Document::load().and_then(|d| Ok((d.config()?, d)));
        let was_broken = self.broken.replace(loaded.is_err());
        match loaded {
            Ok((config, document)) => {
                let same = !was_broken && *self.document.borrow() == document;
                self.config.replace(config);
                self.document.replace(document);
                if same {
                    // The user may be in the middle of something.
                    return self.show_values();
                }
            }
            Err(e) if !was_broken => self.explain_broken(&e),
            Err(_) => {}
        }
        self.stop_recording();
        self.show_values();
        self.show_shortcuts();
        self.rules.reloadData();
    }

    fn explain_broken(&self, error: &str) {
        self.ask("The configuration file has a mistake", error, "Open File", Ui::open_file);
    }

    fn show_values(&self) {
        let usable = !self.broken.get();
        let config = self.config.borrow().clone();
        for (setting, control) in SETTINGS.iter().zip(&self.controls) {
            let value = (setting.get)(&config);
            match (control, &setting.kind) {
                (Control::Flag(check), _) => {
                    check.setState(if value == Value::Flag(true) {
                        NSControlStateValueOn
                    } else {
                        NSControlStateValueOff
                    });
                }
                (Control::Number(field, stepper), kind) => {
                    let text = kind.show(&value);
                    stepper.setDoubleValue(text.parse().unwrap_or(0.0));
                    set_text(field, &text);
                }
                (Control::Text(field), kind) => set_text(field, &kind.show(&value)),
                (Control::Choice(popup), kind) => {
                    let Kind::Choice(choices) = kind else { continue };
                    let known = choices.iter().position(|(_, v)| *v == value);
                    // Something only the file can say gets an entry while it lasts.
                    if popup.numberOfItems() > choices.len() as NSInteger {
                        popup.removeItemAtIndex(choices.len() as NSInteger);
                    }
                    if known.is_none() {
                        popup.addItemWithTitle(&s(&format!("Custom ({})", kind.show(&value))));
                    }
                    popup.selectItemAtIndex(known.unwrap_or(choices.len()) as NSInteger);
                }
            }
            let applies = match setting.path {
                ["animation", "curve"] => config.animate,
                ["animation", "duration_ms"] => config.animate && !matches!(config.curve, Curve::Spring { .. }),
                _ => true,
            };
            control.enable(usable && applies);
        }
        for ((held, _), check) in MODS.iter().zip(&self.mods) {
            let on = config.mod_key.contains(*held);
            check.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
            check.setEnabled(usable);
        }
    }

    fn show_shortcuts(&self) {
        let binds = self.document.borrow().keybinds().unwrap_or_default();
        let wanted = self.search.stringValue().to_string().to_lowercase();
        let mut rows = model::shortcuts(&binds);
        if let Some(Recording { action, old: None, .. }) = self.recording.borrow().as_ref() {
            // An empty place to record into: after the shortcuts the action already has, if any.
            let new = Row::Shortcut { title: describe(action), action: action.clone(), keys: None };
            if !rows.contains(&new) {
                let last = rows.iter().rposition(|r| matches!(r, Row::Shortcut { action: a, .. } if a == action));
                let group = || rows.iter().position(|r| *r == Row::Group("Applications and commands"));
                match last.or_else(group) {
                    Some(at) => rows.insert(at + 1, new),
                    None => rows.push(new),
                }
            }
        }
        if !wanted.is_empty() {
            rows.retain(|row| match row {
                Row::Group(_) => true,
                Row::Shortcut { title, action, keys } => {
                    let shown = keys.as_deref().map(|k| self.symbols(k)).unwrap_or_default();
                    let texts = [title, action, keys.as_ref().unwrap_or(&shown), &shown];
                    texts.iter().any(|t| t.to_lowercase().contains(&wanted))
                }
            });
        }
        // Groups that lost all their rows.
        let empty = |i: usize| matches!((&rows[i], rows.get(i + 1)), (Row::Group(_), None | Some(Row::Group(_))));
        let kept: Vec<Row> = (0..rows.len()).filter(|i| !empty(*i)).map(|i| rows[i].clone()).collect();
        self.rows.replace(kept);
        self.shortcuts.reloadData();
    }

    /// Keys from the file as macOS would show them.
    fn symbols(&self, keys: &str) -> String {
        let chord = Chord::parse(keys, self.config.borrow().mod_key);
        chord.map_or_else(|_| keys.to_string(), |c| c.symbols(&input::keyboard_layout()))
    }

    fn cell_view(&self, table: &NSTableView, row: usize, column: Option<isize>) -> Option<Retained<NSView>> {
        if self.is_rules(table) { self.rule_view(row, column?) } else { self.shortcut_view(row, column) }
    }

    fn shortcut_view(&self, row_index: usize, column: Option<isize>) -> Option<Retained<NSView>> {
        let mtm = self.mtm();
        let shown = self.rows.borrow().get(row_index)?.clone();
        let (title, action, keys) = match shown {
            Row::Group(title) => {
                let title = label(title, mtm);
                title.setFont(Some(&NSFont::boldSystemFontOfSize(NSFont::systemFontSize())));
                return Some(cell(&title, false, mtm));
            }
            Row::Shortcut { title, action, keys } => (title, action, keys),
        };
        Some(match column? {
            0 => {
                let text = label(&title, mtm);
                text.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
                text.setToolTip(Some(&s(&action)));
                cell(&text, true, mtm)
            }
            1 => {
                let recording = self.recording.borrow().clone().filter(|r| r.action == action && r.old == keys);
                let text = match (&recording, &keys) {
                    (Some(Recording { refused: true, .. }), _) => "Use ⌃, ⌥ or ⌘ too".to_string(),
                    (Some(_), _) => "Press keys…".to_string(),
                    (None, Some(keys)) => self.symbols(keys),
                    (None, None) => "Add…".to_string(),
                };
                let button = self.target.button(&text, sel!(record:));
                button.setEnabled(!self.broken.get());
                button.setAccessibilityLabel(Some(&s(&format!("Shortcut for {title}: {text}"))));
                if recording.is_some() {
                    button.setBezelColor(Some(&NSColor::controlAccentColor()));
                } else if keys.is_none() {
                    button.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
                    button.setBordered(false);
                }
                cell(&button, keys.is_some() || recording.is_some(), mtm)
            }
            _ if keys.is_none() || self.broken.get() => return None,
            _ => {
                let add = self.target.symbol("plus.circle", "Add another shortcut", sel!(addShortcut:));
                let remove = self.target.symbol("minus.circle", "Remove this shortcut", sel!(removeShortcut:));
                cell(&row(&[&add, &remove], mtm), false, mtm)
            }
        })
    }

    // ---- Changing -------------------------------------------------------------------------------------------------

    /// Applies a change to the file, and shows and uses the result. Changes nothing if that would not work.
    fn edit(&self, change: impl FnOnce(&mut Document) -> Result<(), String>) {
        let result = Document::load().and_then(|mut document| {
            if document != *self.document.borrow() {
                return Err("The configuration file was changed in the meantime. Please try again.".into());
            }
            change(&mut document)?;
            document.config()?;
            document.save()
        });
        if let Err(e) = &result {
            self.tell("This was not changed", e);
        }
        if self.alone || result.is_err() {
            self.refresh();
            // Also resets a control whose change was turned down.
            self.show_values();
            self.rules.reloadData();
        } else {
            reload(self.mtm());
        }
    }

    fn changed(&self, index: usize) {
        let (setting, control) = (&SETTINGS[index], &self.controls[index]);
        let old = (setting.get)(&self.config.borrow());
        let new = match (control, &setting.kind) {
            (Control::Flag(check), _) => Ok(Value::Flag(check.state() == NSControlStateValueOn)),
            (Control::Number(field, _) | Control::Text(field), kind) => {
                let text = field.stringValue().to_string();
                // Leaving a field sends its action too. What it shows is rounded, so compare that.
                if text == kind.show(&old) {
                    return;
                }
                kind.read(&text)
            }
            (Control::Choice(popup), Kind::Choice(choices)) => {
                let Some((_, value)) = choices.get(popup.indexOfSelectedItem() as usize) else { return };
                Ok(value.clone())
            }
            _ => return,
        };
        match new {
            Ok(new) if new == old => self.show_values(),
            Ok(new) => self.edit(|d| d.set(setting.path, &new)),
            Err(e) => {
                self.show_values();
                self.tell(&format!("“{}” was not changed", setting.label), &e);
            }
        }
    }

    fn stepped(&self, index: usize) {
        if let Control::Number(field, stepper) = &self.controls[index] {
            let value = (stepper.doubleValue() * 1000.0).round() / 1000.0;
            field.setStringValue(&s(&value.to_string()));
            self.changed(index);
        }
    }

    fn mods_changed(&self) {
        self.stop_recording();
        let checked = MODS.iter().zip(&self.mods).filter(|(_, c)| c.state() == NSControlStateValueOn);
        let mods = checked.fold(Mods::default(), |all, ((m, _), _)| all.with(*m));
        if mods.without(Mods::SHIFT) == Mods::default() {
            self.show_values();
            return self.tell("The Mod keys were not changed", "Choose at least one of Control, Option and Command.");
        }
        self.edit(|d| d.set(&["input", "mod"], &Value::Text(mods.name().into())));
    }

    // ---- Recording ------------------------------------------------------------------------------------------------

    fn shortcut_at(&self, view: &NSView) -> Option<(String, Option<String>)> {
        let row = usize::try_from(self.shortcuts.rowForView(view)).ok()?;
        match self.rows.borrow().get(row)? {
            Row::Shortcut { action, keys, .. } => Some((action.clone(), keys.clone())),
            Row::Group(_) => None,
        }
    }

    fn record_row(&self, sender: &NSView, another: bool) {
        let Some((action, keys)) = self.shortcut_at(sender) else { return };
        let old = keys.filter(|_| !another);
        let again = self.recording.borrow().as_ref().is_some_and(|r| r.action == action && r.old == old);
        self.stop_recording();
        // A second click on the same button cancels.
        if !again {
            self.record(action, old);
        }
    }

    fn record(&self, action: String, old: Option<String>) {
        self.stop_recording();
        self.recording.replace(Some(Recording { action: action.clone(), old: old.clone(), refused: false }));
        input::record(true);
        // For when the event tap is not there, or leaves a key to us.
        let block = RcBlock::new(|event: NonNull<NSEvent>| -> *mut NSEvent {
            // SAFETY: the event is valid for the duration of the block.
            let native = unsafe { event.as_ref() };
            if !native.isARepeat() {
                with_ui(|ui| ui.typed(held(native.modifierFlags()), native.keyCode()));
            }
            std::ptr::null_mut()
        });
        // SAFETY: the block returns null.
        let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &block) };
        self.monitor.replace(monitor);
        self.show_shortcuts();
        let here = |r: &Row| matches!(r, Row::Shortcut { action: a, keys, .. } if *a == action && *keys == old);
        let at = self.rows.borrow().iter().position(here);
        if let Some(at) = at {
            self.shortcuts.scrollRowToVisible(at as NSInteger);
        }
    }

    fn stop_recording(&self) {
        input::record(false);
        if let Some(monitor) = self.monitor.take() {
            // SAFETY: it came from adding a monitor, and is removed once.
            unsafe { NSEvent::removeMonitor(&monitor) };
        }
        if self.recording.take().is_some() {
            self.show_shortcuts();
        }
    }

    fn typed(&self, mods: Mods, code: u16) {
        const ESCAPE: u16 = 53;
        let Some(recording) = self.recording.borrow().clone() else { return };
        if code == ESCAPE && mods == Mods::default() {
            return self.stop_recording();
        }
        let layout = input::keyboard_layout();
        let Some(chord) = Chord::pressed(mods, code, &layout).filter(|c| c.usable()) else {
            self.recording.replace(Some(Recording { refused: true, ..recording }));
            return self.show_shortcuts();
        };
        self.stop_recording();
        let mod_key = self.config.borrow().mod_key;
        let keys = chord.name(mod_key);
        let Recording { action, old, .. } = recording;
        // Different names can mean the same key, depending on the keyboard layout.
        let same = |other: &str| {
            Chord::parse(other, mod_key).is_ok_and(|c| c.mods == chord.mods && c.key.code(&layout) == Some(code))
        };
        let binds = self.document.borrow().keybinds().unwrap_or_default();
        let taken = binds.into_iter().find(|b| same(&b.keys));
        match taken {
            Some(taken) if Some(&taken.keys) == old.as_ref() => {}
            Some(taken) if Action::parse(&taken.action) == Action::parse(&action) => {
                // The action has it already.
                if let Some(old) = old {
                    self.edit(|d| d.unbind(&old));
                }
            }
            Some(taken) => self.ask(
                &format!("{} is already in use", chord.symbols(&layout)),
                &format!(
                    "It is the shortcut for “{}”. Use it for “{}” instead?",
                    describe(&taken.action),
                    describe(&action)
                ),
                "Replace",
                move |ui| {
                    ui.edit(|d| {
                        d.unbind(&taken.keys)?;
                        d.bind(old.as_deref(), &keys, &action)
                    });
                },
            ),
            None => self.edit(|d| d.bind(old.as_deref(), &keys, &action)),
        }
    }

    fn remove_shortcut(&self, sender: &NSView) {
        let found = self.shortcut_at(sender);
        self.stop_recording();
        if let Some((_, Some(keys))) = found {
            self.edit(|d| d.unbind(&keys));
        }
    }

    // ---- Applications ---------------------------------------------------------------------------------------------

    fn rule_view(&self, index: usize, column: isize) -> Option<Retained<NSView>> {
        let mtm = self.mtm();
        let rule = self.config.borrow().rules.get(index)?.clone();
        let popup = |titles: Vec<String>, selected: usize, about: &str| {
            let popup = NSPopUpButton::initWithFrame_pullsDown(NSPopUpButton::alloc(mtm), rect(0.0, 0.0), false);
            for title in titles {
                popup.addItemWithTitle(&s(&title));
            }
            popup.selectItemAtIndex(selected as NSInteger);
            popup.setTag(column);
            popup.setBordered(false);
            popup.setAccessibilityLabel(Some(&s(about)));
            popup.setEnabled(!self.broken.get() && (column == OPENS_COLUMN || rule.manage != Some(false)));
            self.target.wire(&popup, sel!(ruleChanged:));
            cell(&popup, true, mtm)
        };
        Some(match column {
            0 => {
                let text = label(&rule_title(&rule), mtm);
                text.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
                text.setToolTip(Some(&text.stringValue()));
                cell(&text, true, mtm)
            }
            OPENS_COLUMN => {
                let selected = match (rule.manage, rule.floating) {
                    (Some(false), _) => 3,
                    (_, Some(true)) => 2,
                    (_, Some(false)) => 1,
                    _ => 0,
                };
                popup(OPENS.map(String::from).to_vec(), selected, "How windows open")
            }
            WORKSPACE_COLUMN => {
                let mut titles = vec!["Current".to_string()];
                titles.extend((1..=9.max(rule.workspace.unwrap_or(0))).map(|n| n.to_string()));
                popup(titles, rule.workspace.unwrap_or(0), "Workspace")
            }
            WIDTH_COLUMN => {
                let mut titles = vec!["Default".to_string()];
                titles.extend(RULE_WIDTHS.map(|w| format!("{}%", model::percent(w))));
                let selected = rule.fraction.map_or(0, |f| {
                    RULE_WIDTHS.iter().position(|w| *w == f).map_or_else(
                        || {
                            titles.push(format!("{}%", model::percent(f)));
                            titles.len() - 1
                        },
                        |i| i + 1,
                    )
                });
                popup(titles, selected, "Width")
            }
            _ if self.broken.get() => return None,
            _ => cell(&self.target.symbol("minus.circle", "Remove this entry", sel!(removeRule:)), false, mtm),
        })
    }

    fn rule_changed(&self, popup: &NSPopUpButton) {
        let (Ok(row), Ok(selected)) =
            (usize::try_from(self.rules.rowForView(popup)), usize::try_from(popup.indexOfSelectedItem()))
        else {
            return;
        };
        match popup.tag() {
            OPENS_COLUMN => {
                let floating = [None, Some(false), Some(true), None][selected.min(3)].map(Value::Flag);
                let manage = (selected == 3).then_some(Value::Flag(false));
                self.edit(|d| {
                    d.set_rule(row, "manage", manage.as_ref())?;
                    d.set_rule(row, "default_floating", floating.as_ref())
                });
            }
            WORKSPACE_COLUMN => {
                let workspace = (selected > 0).then_some(Value::Number(selected as f64));
                self.edit(|d| d.set_rule(row, "default_workspace", workspace.as_ref()));
            }
            _ => {
                // One past the end is the width from the file, which is selected already.
                if selected <= RULE_WIDTHS.len() {
                    let width = selected.checked_sub(1).map(|i| Value::Number(RULE_WIDTHS[i]));
                    self.edit(|d| d.set_rule(row, "default_scrolling_extent", width.as_ref()));
                }
            }
        }
    }

    fn add_rule(&self, path: std::path::PathBuf) {
        let url = NSURL::fileURLWithPath(&s(&path.to_string_lossy()));
        match NSBundle::bundleWithURL(&url).and_then(|b| b.bundleIdentifier()) {
            Some(app_id) => {
                self.edit(|d| {
                    d.add_rule(&app_id.to_string(), "default_floating", &Value::Flag(true));
                    Ok(())
                });
                self.rules.scrollRowToVisible(self.rules.numberOfRows() - 1);
            }
            None => self.tell("This application cannot be added", "It has no bundle identifier."),
        }
    }

    // ---- Dialogs, none of which block the main thread: windows are managed from it. -------------------------------

    fn alert(&self, title: &str, text: &str) -> Retained<NSAlert> {
        let alert = NSAlert::new(self.mtm());
        alert.setMessageText(&s(title));
        alert.setInformativeText(&s(text));
        alert
    }

    fn tell(&self, title: &str, text: &str) {
        self.alert(title, text).beginSheetModalForWindow_completionHandler(&self.window, None);
    }

    fn ask(&self, title: &str, text: &str, yes: &str, then: impl FnOnce(&Ui) + 'static) {
        let alert = self.alert(title, text);
        alert.addButtonWithTitle(&s(yes));
        alert.addButtonWithTitle(&s("Cancel"));
        let then = Cell::new(Some(then));
        let block = RcBlock::new(move |response: NSModalResponse| {
            if let Some(then) = then.take().filter(|_| response == NSAlertFirstButtonReturn) {
                with_ui(then);
            }
        });
        alert.beginSheetModalForWindow_completionHandler(&self.window, Some(&block));
    }

    fn choose_app(&self, message: &str, then: impl Fn(&Ui, std::path::PathBuf) + 'static) {
        self.stop_recording();
        let panel = NSOpenPanel::openPanel(self.mtm());
        panel.setMessage(Some(&s(message)));
        panel.setPrompt(Some(&s("Choose")));
        panel.setDirectoryURL(Some(&NSURL::fileURLWithPath(&s("/Applications"))));
        #[allow(deprecated)] // The replacement needs another framework for its one constant.
        panel.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&[s("app")])));
        let chosen = panel.retain();
        let block = RcBlock::new(move |response: NSModalResponse| {
            let path = chosen.URL().and_then(|u| u.path()).filter(|_| response == NSModalResponseOK);
            if let Some(path) = path {
                chosen.orderOut(None);
                with_ui(|ui| then(ui, path.to_string().into()));
            }
        });
        panel.beginSheetModalForWindow_completionHandler(&self.window, &block);
    }

    fn open_file(&self) {
        // Without a file yet, write the one whose values apply.
        let path = Config::path();
        let saved = if path.exists() { Ok(()) } else { Document::load().and_then(|d| d.save()) };
        let opened = saved.and_then(|()| {
            let child = std::process::Command::new("/usr/bin/open").arg("-t").arg(&path).spawn();
            child.map_err(|e| e.to_string())
        });
        match opened {
            Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
            Err(e) => self.tell("The file cannot be opened", &e),
        }
    }
}

/// Setting the text ends editing, so leave it alone when it is right already.
fn set_text(field: &NSTextField, text: &str) {
    if field.stringValue().to_string() != text {
        field.setStringValue(&s(text));
    }
}

fn held(flags: NSEventModifierFlags) -> Mods {
    [
        (NSEventModifierFlags::Control, Mods::CTRL),
        (NSEventModifierFlags::Option, Mods::ALT),
        (NSEventModifierFlags::Shift, Mods::SHIFT),
        (NSEventModifierFlags::Command, Mods::CMD),
    ]
    .into_iter()
    .filter(|(flag, _)| flags.contains(*flag))
    .fold(Mods::default(), |all, (_, m)| all.with(m))
}

/// The applications and window titles a rule is for, or its patterns when they say more than that.
fn rule_title(rule: &Rule) -> String {
    let name = |id: String| {
        let url = NSWorkspace::sharedWorkspace().URLForApplicationWithBundleIdentifier(&s(&id));
        let path = url.and_then(|u| u.path());
        let name = path.map(|p| NSFileManager::defaultManager().displayNameAtPath(&p).to_string());
        name.map_or(id, |n| n.trim_end_matches(".app").to_string())
    };
    let list = |pattern: &str, name: &dyn Fn(String) -> String| match model::exact(pattern) {
        Some(texts) => texts.into_iter().map(name).collect::<Vec<_>>().join(", "),
        None => pattern.to_string(),
    };
    let (app_id, title) = rule.patterns();
    let app = app_id.map(|p| list(p, &name));
    let title = title.map(|p| format!("“{}” windows", list(p, &|t| t)));
    match (app, title) {
        (Some(app), Some(title)) => format!("{app}: {title}"),
        (Some(one), None) | (None, Some(one)) => one,
        (None, None) => "Every window".into(),
    }
}
