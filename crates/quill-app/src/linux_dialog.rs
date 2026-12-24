//! GTK controls for the platform-neutral dialog model.
//!
//! The dialog still owns its values and what they mean. This module shows
//! it as a GTK window in the desktop's theme and sends each change back
//! through winit.

mod choices;
mod color;
mod drawn;

use crate::app::UserEvent;
use crate::canvas::{Canvas, Rect};
use crate::dialog::{Dialog, Heading, Item, Kind, Outcome};
use crate::dialog_fit::{Need, Stretch};
use choices::{Choice, Segments};
use color::{ColorBox, Palette, Slider};
use drawn::Drawn;
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use winit::event_loop::EventLoopProxy;

/// GTK pixels for a point across a dialog, as the Mac and Windows use.
const ACROSS: f32 = 1.25;
/// The same down it. Rows get the height their controls ask for, so only
/// the gaps between them grow by this.
const DOWN: f32 = 1.1;
/// Pixels left on the screen for a window's title bar, which the desktop
/// draws, and a little space around it.
const TITLE_BAR: i32 = 64;
/// The height a sidebar starts with, for each point it was given. It is
/// enough for the fullest page of Settings in the usual themes, so the
/// window keeps its size, and its buttons their place, from page to page.
const SIDEBAR: f32 = 1.4;
/// The least room after a label, before the control beside it.
const LABEL_GAP: f32 = 8.0;
/// What the color palette sends when it is put away without a choice.
pub const POPOUT_CLOSED: &str = "popout_closed";

/// Whether this is one of the message boxes `Dialog::alert` makes.
fn is_alert(d: &Dialog) -> bool {
    d.plain && d.items.iter().any(|i| i.id == "alert_icon")
}

/// What a control sends when it is used.
#[derive(Clone)]
struct Sender {
    proxy: EventLoopProxy<UserEvent>,
    panel: usize,
    /// Set while Quill itself changes the controls.
    syncing: Rc<Cell<bool>>,
    /// Changes sent and not yet read into the dialog. Until they are, the
    /// controls are newer than the dialog and must not be set from it.
    pending: Rc<Cell<usize>>,
}

impl Sender {
    fn send(&self, id: &'static str) {
        if self.syncing.get() {
            return;
        }
        let event = UserEvent::LinuxDialog {
            panel: self.panel,
            id,
        };
        if self.proxy.send_event(event).is_ok() {
            self.pending.set(self.pending.get() + 1);
        }
    }
}

/// The GTK control for one dialog item.
enum Control {
    Button(gtk::Button),
    Check(gtk::CheckButton),
    Switch {
        row: gtk::Box,
        label: gtk::Label,
        switch: gtk::Switch,
    },
    Radio(gtk::RadioButton),
    Field(gtk::Entry),
    /// A field several lines tall, for long text.
    Lines {
        frame: gtk::ScrolledWindow,
        text: gtk::TextBuffer,
    },
    /// Buttons that move a field's number down and up, and whether it was
    /// the one for up that was pressed.
    Stepper {
        row: gtk::Box,
        up: Rc<Cell<bool>>,
    },
    Popup(gtk::ComboBoxText),
    Choice(Choice),
    Segments(Segments),
    Slider(Slider),
    /// A color box that opens the palette.
    Well {
        button: gtk::Button,
        color: ColorBox,
    },
    Swatch(ColorBox),
    Drawn(Drawn),
    Text(gtk::Label),
    /// Text in the look of a style.
    Sample(gtk::Label),
    Group(gtk::Frame),
    Rule(gtk::Separator),
    List(List),
}

struct List {
    frame: gtk::ScrolledWindow,
    rows: gtk::ListBox,
    shown: RefCell<Vec<String>>,
    swatches: bool,
}

impl Control {
    fn new(item: &Item, sender: &Sender, radios: &mut Vec<(u8, gtk::RadioButton)>) -> Control {
        let id = item.id;
        let sender = sender.clone();
        match &item.kind {
            Kind::Button { default } => {
                let button = gtk::Button::with_label(&item.label);
                if *default {
                    button.set_can_default(true);
                    button.style_context().add_class("suggested-action");
                }
                button.connect_clicked(move |_| sender.send(id));
                Control::Button(button)
            }
            Kind::Check { switch: true, .. } => switch_row(item, sender),
            Kind::Check { .. } => {
                let check = gtk::CheckButton::with_label(&item.label);
                check.connect_toggled(move |_| sender.send(id));
                Control::Check(check)
            }
            Kind::Radio { group, .. } => {
                let radio = gtk::RadioButton::with_label(&item.label);
                if let Some((_, first)) = radios.iter().find(|(g, _)| g == group) {
                    radio.join_group(Some(first));
                } else {
                    radios.push((*group, radio.clone()));
                }
                radio.connect_toggled(move |radio| {
                    if radio.is_active() {
                        sender.send(id);
                    }
                });
                Control::Radio(radio)
            }
            Kind::Field { .. } if item.wrapped => lines_field(id, sender),
            Kind::Field { .. } => {
                let entry = gtk::Entry::new();
                entry.set_width_chars(1);
                entry.set_activates_default(true);
                entry.connect_changed(move |_| sender.send(id));
                Control::Field(entry)
            }
            Kind::Stepper { .. } => stepper(id, &sender),
            Kind::Popup { options, .. } if item.segmented && !item.mixed_last => {
                Control::Segments(Segments::new(id, options, &sender))
            }
            Kind::Popup { .. } if choices::needs_menu(item) => {
                Control::Choice(Choice::new(item, sender))
            }
            Kind::Popup { options, .. } => {
                let combo = gtk::ComboBoxText::new();
                for option in options {
                    combo.append_text(option);
                }
                // A long choice is cut short in the box, not in its list.
                for cell in combo.cells() {
                    cell.set_property("ellipsize", gtk::pango::EllipsizeMode::End);
                }
                combo.connect_changed(move |_| sender.send(id));
                Control::Popup(combo)
            }
            Kind::List { state, double, .. } => Control::List(List::new(
                id,
                *double,
                (state.sidebar, state.swatches),
                sender,
            )),
            Kind::Group if item.label.is_empty() => {
                Control::Rule(gtk::Separator::new(gtk::Orientation::Horizontal))
            }
            Kind::Group => Control::Group(gtk::Frame::new(Some(&item.label))),
            Kind::Slider { max, .. } => Control::Slider(Slider::new(id, *max, sender)),
            Kind::Swatch { button: true, .. } => {
                let button = gtk::Button::new();
                let color = ColorBox::new(None);
                button.add(&color.area);
                button.connect_clicked(move |_| sender.send(id));
                Control::Well { button, color }
            }
            Kind::Swatch { .. } => Control::Swatch(ColorBox::new(None)),
            Kind::Custom => Control::Drawn(Drawn::new(id, item.rect, sender)),
            Kind::Text if item.sample.is_some() => Control::Sample(text_label(item)),
            Kind::Text | Kind::Note => Control::Text(text_label(item)),
        }
    }

    fn widget(&self) -> &gtk::Widget {
        match self {
            Control::Button(w) => w.upcast_ref(),
            Control::Check(w) => w.upcast_ref(),
            Control::Switch { row, .. } => row.upcast_ref(),
            Control::Radio(w) => w.upcast_ref(),
            Control::Field(w) => w.upcast_ref(),
            Control::Popup(w) => w.upcast_ref(),
            Control::Lines { frame, .. } => frame.upcast_ref(),
            Control::Stepper { row, .. } => row.upcast_ref(),
            Control::Choice(choice) => choice.button.upcast_ref(),
            Control::Segments(segments) => segments.row.upcast_ref(),
            Control::Slider(slider) => slider.scale.upcast_ref(),
            Control::Well { button, .. } => button.upcast_ref(),
            Control::Swatch(color) => color.area.upcast_ref(),
            Control::Drawn(drawn) => drawn.area.upcast_ref(),
            Control::Text(w) | Control::Sample(w) => w.upcast_ref(),
            Control::Group(w) => w.upcast_ref(),
            Control::Rule(w) => w.upcast_ref(),
            Control::List(list) => list.frame.upcast_ref(),
        }
    }

    /// Give this control the keyboard.
    fn focus(&self) {
        match self {
            Control::Switch { switch, .. } => switch.grab_focus(),
            Control::Lines { frame, .. } => {
                if let Some(view) = frame.child() {
                    view.grab_focus();
                }
            }
            Control::List(list) => match list.rows.selected_row() {
                Some(row) => row.grab_focus(),
                None => list.rows.grab_focus(),
            },
            _ => self.widget().grab_focus(),
        }
    }

    /// Show what the item holds.
    fn sync(&self, item: &Item) {
        self.widget().set_sensitive(item.enabled);
        self.widget().set_visible(!item.hidden);
        match (self, &item.kind) {
            (Control::Button(button), _) => button.set_label(&item.label),
            (Control::Check(check), Kind::Check { on, mixed, .. }) => {
                check.set_active(*on);
                check.set_inconsistent(*mixed);
            }
            (Control::Switch { label, switch, .. }, Kind::Check { on, .. }) => {
                label.set_text(&item.label);
                switch.set_active(*on);
            }
            (Control::Radio(radio), Kind::Radio { on, .. }) => radio.set_active(*on),
            (Control::Field(entry), Kind::Field { text, .. }) => {
                if entry.text() != text.as_str() {
                    entry.set_text(text);
                }
            }
            (Control::Popup(combo), Kind::Popup { selected, .. }) => {
                combo.set_active(Some(*selected as u32));
            }
            (Control::Lines { text, .. }, Kind::Field { text: now, .. }) => {
                if buffer_text(text) != *now {
                    text.set_text(now);
                }
            }
            (Control::Choice(choice), _) => choice.sync(item),
            (Control::Segments(segments), Kind::Popup { selected, .. }) => {
                segments.sync(*selected);
            }
            (
                Control::Slider(slider),
                Kind::Slider {
                    value, from, to, ..
                },
            ) => slider.sync(*value, (*from, *to)),
            (Control::Well { color, .. } | Control::Swatch(color), Kind::Swatch { rgb, .. }) => {
                color.set((!item.unset).then_some(*rgb), false);
            }
            (Control::Text(label) | Control::Sample(label), _) => {
                label.set_text(&item.label);
                label.set_attributes(Some(&text_look(item)));
            }
            (Control::List(list), Kind::List { rows, state, .. }) => {
                list.sync(rows, state.selected);
            }
            _ => {}
        }
    }

    /// Read what the person did into the item.
    fn read(&self, item: &mut Item) {
        let rect = item.rect;
        match (self, &mut item.kind) {
            // `use_item` turns a three-state box, which GTK does not know.
            (Control::Check(check), Kind::Check { on, tri: false, .. }) => {
                *on = check.is_active();
            }
            (Control::Switch { switch, .. }, Kind::Check { on, .. }) => *on = switch.is_active(),
            (Control::Radio(radio), Kind::Radio { on, .. }) => *on = radio.is_active(),
            (Control::Field(entry), Kind::Field { text, sel }) => {
                *text = entry.text().into();
                *sel = (text.len(), text.len());
            }
            (Control::Popup(combo), Kind::Popup { selected, .. }) => {
                if let Some(active) = combo.active() {
                    *selected = active as usize;
                }
            }
            (Control::Lines { text, .. }, Kind::Field { text: now, sel }) => {
                *now = buffer_text(text);
                *sel = (now.len(), now.len());
            }
            (Control::Slider(slider), Kind::Slider { value, .. }) => *value = slider.value(),
            (Control::List(list), Kind::List { state, .. }) => {
                if let Some(row) = list.rows.selected_row() {
                    state.select(row.index().max(0) as usize, rect);
                }
            }
            _ => {}
        }
    }
}

/// Do what using `control`, for item `index`, does in the dialog, for those
/// that hold no value of their own to read. None for the others.
fn use_item(control: &Control, d: &mut Dialog, index: usize) -> Option<Outcome> {
    let id = d.items[index].id;
    match control {
        Control::Check(_) if matches!(d.items[index].kind, Kind::Check { tri: true, .. }) => {
            d.items[index].turn_check();
            Some(Outcome::Changed(id))
        }
        Control::Choice(choice) => {
            let (_, choices) = d.items[index].popup_menu();
            let picked = choices.get(choice.picked.get() as usize)?;
            Some(d.choose(index, picked))
        }
        Control::Segments(segments) => {
            d.set_selected(id, segments.picked.get());
            Some(Outcome::Changed(id))
        }
        Control::Stepper { up, .. } => Some(d.step(id, up.get())),
        Control::Drawn(drawn) => {
            let (x, y, shift) = drawn.press.get();
            Some(Outcome::Clicked(id, x, y, shift))
        }
        _ => None,
    }
}

fn buffer_text(buffer: &gtk::TextBuffer) -> String {
    let (start, end) = buffer.bounds();
    buffer
        .text(&start, &end, true)
        .map_or_else(String::new, Into::into)
}

/// A field whose text wraps onto further lines. As in the others, Return
/// presses the default button and Tab goes on to the next control.
fn lines_field(id: &'static str, sender: Sender) -> Control {
    let view = gtk::TextView::new();
    view.set_wrap_mode(gtk::WrapMode::WordChar);
    view.set_accepts_tab(false);
    for set_margin in [
        gtk::TextView::set_left_margin,
        gtk::TextView::set_right_margin,
        gtk::TextView::set_top_margin,
        gtk::TextView::set_bottom_margin,
    ] {
        set_margin(&view, 6);
    }
    view.connect_key_press_event(|view, key| {
        use gtk::gdk::keys::constants::{KP_Enter, Return};
        let window = view
            .toplevel()
            .and_then(|w| w.downcast::<gtk::Window>().ok());
        match window {
            Some(window) if [Return, KP_Enter].contains(&key.keyval()) => {
                window.activate_default();
                gtk::glib::Propagation::Stop
            }
            _ => gtk::glib::Propagation::Proceed,
        }
    });
    let text = view.buffer().unwrap_or_default();
    text.connect_changed(move |_| sender.send(id));
    let frame = gtk::ScrolledWindow::new(None::<&gtk::Adjustment>, None::<&gtk::Adjustment>);
    frame.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    frame.set_shadow_type(gtk::ShadowType::In);
    frame.add(&view);
    Control::Lines { frame, text }
}

/// The buttons beside a length field, down before up as in GTK's own number
/// fields, made narrow to fit beside it.
fn stepper(id: &'static str, sender: &Sender) -> Control {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    row.style_context().add_class("linked");
    let up = Rc::new(Cell::new(false));
    let narrow = gtk::CssProvider::new();
    // Buttons that keep the theme's width still work.
    let _ = narrow.load_from_data(b"button { min-width: 0; padding: 0 4px; }");
    for (icon, goes_up) in [("list-remove-symbolic", false), ("list-add-symbolic", true)] {
        let button = gtk::Button::from_icon_name(Some(icon), gtk::IconSize::Menu);
        button
            .style_context()
            .add_provider(&narrow, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        // The Tab key goes from field to field.
        button.set_can_focus(false);
        let (up, sender) = (up.clone(), sender.clone());
        button.connect_clicked(move |_| {
            up.set(goes_up);
            sender.send(id);
        });
        row.pack_start(&button, true, true, 0);
    }
    Control::Stepper { row, up }
}

/// An on/off switch at the right end of its row, with the label at the
/// left. Help under the label is an item of its own, so with help the label
/// stays at the top of the row.
fn switch_row(item: &Item, sender: Sender) -> Control {
    let id = item.id;
    let row = gtk::Box::new(gtk::Orientation::Horizontal, LABEL_GAP as i32);
    let label = gtk::Label::new(Some(&item.label));
    label.set_xalign(0.0);
    label.set_valign(if has_help(item) {
        gtk::Align::Start
    } else {
        gtk::Align::Center
    });
    let switch = gtk::Switch::new();
    switch.set_valign(gtk::Align::Center);
    switch.connect_active_notify(move |_| sender.send(id));
    // A screen reader reads the label as the switch's name.
    label.set_mnemonic_widget(Some(&switch));
    row.pack_start(&label, true, true, 0);
    row.pack_end(&switch, false, false, 0);
    Control::Switch { row, label, switch }
}

/// Whether a switch's row has lines of help under its label.
fn has_help(item: &Item) -> bool {
    item.rect.h > 20.0
}

fn text_label(item: &Item) -> gtk::Label {
    let label = gtk::Label::new(Some(&item.label));
    label.set_xalign(0.0);
    label.set_attributes(Some(&text_look(item)));
    if matches!(item.kind, Kind::Note) {
        label.style_context().add_class("dim-label");
    }
    label
}

/// The weight and size of static text: headings, and small help.
fn text_look(item: &Item) -> gtk::pango::AttrList {
    use gtk::pango::{AttrFloat, AttrInt, AttrList, Weight};
    if let Some(sample) = &item.sample {
        return sample_look(sample);
    }
    let look = AttrList::new();
    if item.heading.is_some() {
        look.insert(AttrInt::new_weight(Weight::Bold));
    }
    if item.heading == Some(Heading::Title) {
        look.insert(AttrFloat::new_scale(1.2));
    }
    if matches!(item.kind, Kind::Note) {
        look.insert(AttrFloat::new_scale(0.9));
    }
    if item.struck {
        look.insert(AttrInt::new_strikethrough(true));
    }
    look
}

/// The look of a sample of a style. Black text keeps the theme's color,
/// which can be read on a dark window.
fn sample_look(sample: &crate::dialog::Sample) -> gtk::pango::AttrList {
    use gtk::pango::{AttrColor, AttrInt, AttrList, AttrSize, AttrString};
    use gtk::pango::{SCALE, Style, Underline, Weight};
    let look = AttrList::new();
    if !sample.font.is_empty() {
        look.insert(AttrString::new_family(&sample.font));
    }
    let size = sample.size.clamp(8.0, 24.0);
    look.insert(AttrSize::new((size * SCALE as f32) as i32));
    if sample.bold {
        look.insert(AttrInt::new_weight(Weight::Bold));
    }
    if sample.italic {
        look.insert(AttrInt::new_style(Style::Italic));
    }
    if sample.underline != quill_core::props::Underline::None {
        look.insert(AttrInt::new_underline(Underline::Single));
    }
    if sample.strike {
        look.insert(AttrInt::new_strikethrough(true));
    }
    if sample.color != 0 {
        let part = |shift: u32| ((sample.color >> shift) & 0xFF) as u16 * 257;
        look.insert(AttrColor::new_foreground(part(16), part(8), part(0)));
    }
    look
}

impl List {
    fn new(
        id: &'static str,
        double: Option<&'static str>,
        (sidebar, swatches): (bool, bool),
        sender: Sender,
    ) -> List {
        let rows = gtk::ListBox::new();
        rows.set_selection_mode(gtk::SelectionMode::Browse);
        rows.set_activate_on_single_click(false);
        if let Some(double) = double {
            let sender = sender.clone();
            rows.connect_row_activated(move |_, _| sender.send(double));
        }
        rows.connect_row_selected(move |_, row| {
            if row.is_some() {
                sender.send(id);
            }
        });
        let frame = gtk::ScrolledWindow::new(None::<&gtk::Adjustment>, None::<&gtk::Adjustment>);
        frame.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        frame.set_shadow_type(gtk::ShadowType::In);
        if sidebar {
            frame.style_context().add_class("sidebar");
        }
        frame.add(&rows);
        List {
            frame,
            rows,
            shown: RefCell::new(Vec::new()),
            swatches,
        }
    }

    fn sync(&self, rows: &[String], selected: usize) {
        if *self.shown.borrow() != rows {
            for row in self.rows.children() {
                self.rows.remove(&row);
            }
            for row in rows {
                self.rows.add(&list_row(row, self.swatches));
            }
            self.rows.show_all();
            *self.shown.borrow_mut() = rows.to_vec();
        }
        self.rows
            .select_row(self.rows.row_at_index(selected as i32).as_ref());
    }
}

/// A list row: its name with any detail line under it, after a box of the
/// color the detail names in a list of colors.
fn list_row(text: &str, swatch: bool) -> gtk::Box {
    let (name, detail) = match text.split_once('\n') {
        Some((name, detail)) => (name, Some(detail)),
        None => (text, None),
    };
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    row.set_border_width(6);
    if let Some(rgb) = detail
        .filter(|_| swatch)
        .and_then(crate::palette::parse_hex)
    {
        let color = ColorBox::new(Some(rgb.0)).area;
        color.set_size_request(24, 24);
        color.set_valign(gtk::Align::Center);
        row.pack_start(&color, false, false, 0);
    }
    let lines = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let line = |text: &str| {
        let label = gtk::Label::new(Some(text));
        label.set_xalign(0.0);
        label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        lines.pack_start(&label, false, false, 0);
        label
    };
    line(name);
    if let Some(detail) = detail {
        line(detail).style_context().add_class("dim-label");
    }
    row.pack_start(&lines, true, true, 0);
    row
}

/// What a dialog's controls were made for. When it differs, the window needs
/// new controls and not just new values.
#[derive(PartialEq)]
struct Shape {
    items: Vec<(&'static str, std::mem::Discriminant<Kind>, Vec<String>)>,
    places: Vec<Rect>,
    alert: Option<String>,
}

impl Shape {
    fn of(d: &Dialog) -> Shape {
        let items = d
            .items
            .iter()
            .map(|item| {
                let options = match &item.kind {
                    // A menu of its own reads its choices as it opens.
                    Kind::Popup { .. } if choices::needs_menu(item) && !item.segmented => {
                        Vec::new()
                    }
                    Kind::Popup { options, .. } => options.clone(),
                    _ => Vec::new(),
                };
                (item.id, std::mem::discriminant(&item.kind), options)
            })
            .collect();
        Shape {
            items,
            places: d.items.iter().map(|item| item.rect).collect(),
            alert: is_alert(d).then(|| alert_message(d)),
        }
    }
}

/// An alert's message, which the dialog holds as lines cut to fit.
fn alert_message(d: &Dialog) -> String {
    let lines: Vec<&str> = d
        .items
        .iter()
        .filter(|i| matches!(i.kind, Kind::Text))
        .map(|i| i.label.as_str())
        .collect();
    lines.join(" ")
}

fn title(d: &Dialog) -> &str {
    d.native_title.as_deref().unwrap_or(&d.title)
}

pub struct NativeDialog {
    window: gtk::Window,
    controls: Vec<Control>,
    shape: Shape,
    sender: Sender,
    /// The tallest the sidebar has been, which later pages keep.
    sidebar: Cell<f32>,
    /// The color palette open under one of the controls.
    palette: Option<Palette>,
    /// Whether it is open, for the window's own events.
    popped: Rc<Cell<bool>>,
    /// The field the dialog last asked to have the keyboard.
    asked_focus: Option<&'static str>,
}

impl Drop for NativeDialog {
    fn drop(&mut self) {
        self.sender.syncing.set(true);
        self.palette = None;
        self.window.grab_remove();
        // SAFETY: GTK objects are made and destroyed on winit's main thread,
        // and nothing uses the window or its controls after this.
        unsafe { self.window.destroy() };
    }
}

impl NativeDialog {
    /// Open `d` over `parent`, the document window or the dialog under it.
    pub fn show(parent: &gtk::Window, d: &Dialog, proxy: EventLoopProxy<UserEvent>) -> Self {
        static PANELS: AtomicUsize = AtomicUsize::new(1);
        let sender = Sender {
            proxy,
            panel: PANELS.fetch_add(1, Ordering::Relaxed),
            syncing: Rc::new(Cell::new(true)),
            pending: Rc::new(Cell::new(0)),
        };
        let window = if is_alert(d) {
            alert_window(parent, d, &sender)
        } else {
            let window = gtk::Window::new(gtk::WindowType::Toplevel);
            window.set_type_hint(gtk::gdk::WindowTypeHint::Dialog);
            window.set_resizable(false);
            window
        };
        window.set_title(title(d));
        window.set_transient_for(Some(parent));
        window.set_position(gtk::WindowPosition::CenterOnParent);
        window.set_skip_taskbar_hint(true);
        // The dialog closes when Quill says so, not when GTK is asked to.
        let closing = sender.clone();
        window.connect_delete_event(move |_, _| {
            closing.send("cancel");
            gtk::glib::Propagation::Stop
        });
        let mut dialog = NativeDialog {
            window,
            controls: Vec::new(),
            shape: Shape::of(d),
            sender,
            sidebar: Cell::new(0.0),
            palette: None,
            popped: Rc::default(),
            asked_focus: d.focused_id(),
        };
        if !is_alert(d) {
            dialog.watch_window(parent, d.modeless);
            dialog.build(d);
            dialog.focus(d.focused_id());
        }
        dialog.sender.syncing.set(false);
        // The key or click that opened this went to winit, so GTK would give
        // the time of an older one, and GNOME would leave the keyboard with
        // the document.
        dialog.window.realize();
        if let Some(own) = dialog.window.window() {
            set_user_time(&own, server_time(&own));
        }
        dialog.window.show();
        dialog.hold_input(!d.modeless);
        dialog.raise();
        dialog
    }

    /// Escape cancels the dialog. While one lets the document be used, the
    /// menu bar's keys, such as the one to find the next match, work in it
    /// too, after any use the control with the keyboard has for them. Going
    /// to another window puts the color palette away.
    fn watch_window(&self, document: &gtk::Window, modeless: bool) {
        let sender = self.sender.clone();
        let document = document.clone();
        self.window.connect_key_press_event(move |window, key| {
            if key.keyval() == gtk::gdk::keys::constants::Escape {
                sender.send("cancel");
                return gtk::glib::Propagation::Stop;
            }
            if modeless && (window.propagate_key_event(key) || document.activate_key(key)) {
                return gtk::glib::Propagation::Stop;
            }
            gtk::glib::Propagation::Proceed
        });
        let (sender, popped) = (self.sender.clone(), self.popped.clone());
        self.window.connect_focus_out_event(move |_, _| {
            if popped.get() {
                sender.send(POPOUT_CLOSED);
            }
            gtk::glib::Propagation::Proceed
        });
    }

    /// Keep clicks and keys from Quill's other GTK windows until this one
    /// is answered, as a modal window does. The desktop is not told it is
    /// modal: GNOME fixes a modal window to its parent, so that dragging the
    /// dialog drags the document along and never uncovers it. An alert is
    /// short and is modal in the ordinary way.
    fn hold_input(&self, hold: bool) {
        if self.shape.alert.is_some() {
            return;
        }
        self.window.grab_remove();
        if hold {
            self.window.grab_add();
        }
    }

    pub fn panel_id(&self) -> usize {
        self.sender.panel
    }

    pub fn window(&self) -> &gtk::Window {
        &self.window
    }

    /// Whether the window has the keyboard.
    pub fn is_active(&self) -> bool {
        self.window.is_active()
    }

    /// Bring the window forward with the keyboard, when the person uses the
    /// document window behind it.
    pub fn raise(&self) {
        // The click went to winit, so GTK knows only the time of an older
        // one, and GNOME ignores a request that is older than the click.
        let now = self.window.window().map_or(0, |w| server_time(&w));
        self.window.present_with_time(now);
    }

    /// Whether this window can go on to show `d`. An alert is one message;
    /// any other window takes new controls.
    pub fn can_show(&self, d: &Dialog) -> bool {
        !is_alert(d) && self.shape.alert.is_none() || self.shape == Shape::of(d)
    }

    /// Make the controls for `d` and put them in the window, in place of
    /// any there.
    fn build(&mut self, d: &Dialog) {
        if let Some(old) = self.window.child() {
            self.window.remove(&old);
        }
        let fixed = gtk::Fixed::new();
        self.window.add(&fixed);
        let mut radios = Vec::new();
        self.controls = d
            .items
            .iter()
            .map(|item| Control::new(item, &self.sender, &mut radios))
            .collect();
        // Frames go in first, to be behind what they hold.
        let frame = |c: &&Control| matches!(c, Control::Group(_));
        let frames = self.controls.iter().filter(frame);
        for control in frames.chain(self.controls.iter().filter(|c| !frame(c))) {
            fixed.put(control.widget(), 0, 0);
        }
        fixed.show_all();
        for (control, item) in self.controls.iter().zip(&d.items) {
            control.sync(item);
            if let Control::Popup(_) | Control::Slider(_) = control {
                keep_from_wheel(control.widget());
            }
        }
        self.place(&fixed, d);
        self.fit_screen(&fixed);
        for (control, item) in self.controls.iter().zip(&d.items) {
            if let (Control::Button(button), Kind::Button { default: true }) = (control, &item.kind)
            {
                self.window.set_default(Some(button));
            }
        }
    }

    /// Have what the window holds scroll when it is taller than the screen,
    /// which would leave the buttons at the bottom out of reach.
    fn fit_screen(&self, fixed: &gtk::Fixed) {
        let parent = self.window.transient_for().and_then(|w| w.window());
        let monitor = parent.and_then(|w| w.display().monitor_at_window(&w));
        let room = monitor.map_or(i32::MAX, |m| m.workarea().height() - TITLE_BAR);
        let (_, size) = fixed.preferred_size();
        if size.height <= room {
            return;
        }
        self.window.remove(fixed);
        let scroll = gtk::ScrolledWindow::new(None::<&gtk::Adjustment>, None::<&gtk::Adjustment>);
        scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroll.set_overlay_scrolling(false);
        scroll.set_min_content_height(room);
        // Tab brings the control it goes to into view.
        fixed.set_focus_vadjustment(&scroll.vadjustment());
        scroll.add(fixed);
        self.window.add(&scroll);
        if let Some(viewport) = scroll.child() {
            viewport.show();
        }
        scroll.show();
    }

    /// Put each control where the dialog has it, with room for its size in
    /// the desktop's theme and font.
    fn place(&self, fixed: &gtk::Fixed, d: &Dialog) {
        let sizes: Vec<(f32, f32)> = self
            .controls
            .iter()
            .map(|c| {
                let (_, natural) = c.widget().preferred_size();
                (natural.width as f32, natural.height as f32)
            })
            .collect();
        let across: Vec<Need> = d
            .items
            .iter()
            .zip(&sizes)
            .filter_map(|(item, size)| need_across(d, item, size.0))
            .collect();
        let mut down: Vec<Need> = d
            .items
            .iter()
            .zip(&self.controls)
            .zip(&sizes)
            .flat_map(|((item, control), size)| needs_down(d, item, control, size.1))
            .collect();
        let sidebar = d
            .items
            .iter()
            .find(|i| matches!(&i.kind, Kind::List { state, .. } if state.sidebar))
            .map(|i| i.rect);
        down.extend(sidebar.map(|r| Need {
            start: r.y,
            end: r.bottom(),
            size: self.sidebar.get().max(r.h * SIDEBAR),
        }));
        let across = Stretch::new(&across, ACROSS, d.width);
        let down = Stretch::new(&down, DOWN, used_height(d));
        if let Some(r) = sidebar {
            self.sidebar.set(down.span(r.y, r.bottom()));
        }
        for ((item, control), size) in d.items.iter().zip(&self.controls).zip(&sizes) {
            let r = item.rect;
            let (x, width) = (across.at(r.x), across.span(r.x, r.right()));
            let (mut y, mut height) = (down.at(r.y), down.span(r.y, clear_bottom(d, r)));
            if matches!(control, Control::Text(_)) {
                // Level with the control beside it, or in its own line.
                let beside = control_beside(d, item).map(|b| (b.y, b.bottom()));
                let (top, bottom) = beside.unwrap_or((r.y, r.bottom()));
                y = down.at(top) + (down.span(top, bottom) - size.1) / 2.0;
                height = size.1;
            }
            // A line stays thin where the room around it has grown.
            if matches!(control, Control::Rule(_)) {
                y += height - size.1;
                height = size.1;
            }
            let width = match control {
                // A label's box is only as wide as its words.
                Control::Text(_) | Control::Check(_) | Control::Radio(_) => size.0,
                _ => width,
            };
            let widget = control.widget();
            widget.set_size_request(width.round() as i32, height.round() as i32);
            fixed.move_(widget, x.round() as i32, y.round() as i32);
        }
        fixed.set_size_request(
            across.at(d.width).round() as i32,
            down.at(used_height(d)).round() as i32,
        );
    }

    fn focus(&self, id: Option<&str>) {
        let index = self.shape.items.iter().position(|i| Some(i.0) == id);
        if let Some(control) = index.and_then(|i| self.controls.get(i)) {
            control.focus();
        }
    }

    /// The item whose control has the keyboard.
    fn focused(&self) -> Option<&'static str> {
        let focus = gtk::prelude::GtkWindowExt::focused_widget(&self.window)?;
        let index = self
            .controls
            .iter()
            .position(|c| focus == *c.widget() || focus.is_ancestor(c.widget()))?;
        Some(self.shape.items[index].0)
    }

    /// Show the dialog's values, with new controls if it has other items
    /// than before (another page of Settings).
    pub fn sync_from_model(&mut self, d: &Dialog) {
        if self.sender.pending.get() > 0 || self.shape.alert.is_some() {
            return;
        }
        self.sender.syncing.set(true);
        let shape = Shape::of(d);
        if self.shape == shape {
            for (control, item) in self.controls.iter().zip(&d.items) {
                control.sync(item);
            }
            if d.focused_id() != self.asked_focus {
                self.focus(d.focused_id());
            }
        } else {
            // The list of pages keeps the keyboard as the arrow keys move
            // through it.
            let kept = self
                .focused()
                .filter(|id| shape.items.iter().any(|i| i.0 == *id));
            self.shape = shape;
            self.window.set_title(title(d));
            self.hold_input(!d.modeless);
            self.build(d);
            self.focus(kept.or(d.focused_id()));
        }
        self.asked_focus = d.focused_id();
        self.sync_palette(d);
        self.sender.syncing.set(false);
    }

    /// Open, change or close the color palette to match the dialog.
    fn sync_palette(&mut self, d: &Dialog) {
        let current = match (&mut self.palette, &d.popout) {
            (Some(palette), Some(popout)) => palette.sync(popout),
            (palette, popout) => palette.is_none() && popout.is_none(),
        };
        if current {
            return;
        }
        // The old one's hold on the pointer goes before a new one's begins.
        self.palette = None;
        self.palette = d.popout.as_ref().and_then(|popout| {
            let anchor = d.items.iter().position(|i| i.id == popout.anchor)?;
            let anchor = self.controls.get(anchor)?.widget();
            Some(Palette::open(&self.window, anchor, popout, &self.sender))
        });
        self.popped.set(self.palette.is_some());
    }

    /// Whether the last press in the palette was a double-click's second.
    pub fn palette_double(&self) -> bool {
        self.palette.as_ref().is_some_and(|p| p.double.get())
    }

    /// Draw the parts Quill draws itself; `draw` draws the item with an id.
    pub fn paint_drawn(&self, draw: &mut dyn FnMut(&str, Rect, &mut Canvas)) {
        if self.shape.alert.is_some() {
            return;
        }
        for (control, item) in self.controls.iter().zip(&self.shape.items) {
            if let Control::Drawn(drawn) = control {
                drawn.paint(&mut |c, r| draw(item.0, r, c));
            }
        }
    }

    /// A change the controls sent has arrived. Read them into the dialog and
    /// say what the change means, or None when it is for an item the dialog
    /// no longer has.
    pub fn apply_to_model(&self, d: &mut Dialog, id: &'static str) -> Option<Outcome> {
        self.change_arrived();
        // An earlier change may have given the dialog other items already.
        if self.shape.alert.is_none() && self.shape == Shape::of(d) {
            for (control, item) in self.controls.iter().zip(&mut d.items) {
                control.read(item);
            }
            let used = d.items.iter().position(|i| i.id == id);
            if let Some(used) = used
                && let Some(outcome) = use_item(&self.controls[used], d, used)
            {
                return Some(outcome);
            }
        }
        outcome(d, id)
    }

    /// Count a change as arrived without reading it.
    pub fn change_arrived(&self) {
        let pending = &self.sender.pending;
        pending.set(pending.get().saturating_sub(1));
    }
}

/// The X server's time now. `window` is the GDK window of a GTK top-level.
fn server_time(window: &gtk::gdk::Window) -> u32 {
    use gtk::glib::translate::ToGlibPtr;
    unsafe extern "C" {
        fn gdk_x11_get_server_time(window: *mut gtk::gdk::ffi::GdkWindow) -> u32;
    }
    // SAFETY: Quill allows GTK only its X11 backend, so this is a live X11
    // window, and GDK listens for property changes, which the call waits
    // for, on every top-level window.
    unsafe { gdk_x11_get_server_time(window.to_glib_none().0) }
}

/// Have a turn of the wheel over `control` scroll the dialog, if it scrolls,
/// and not change the control's value as GTK would.
fn keep_from_wheel(control: &gtk::Widget) {
    control.connect_scroll_event(|control, event| {
        if let Some(scroll) = control.ancestor(gtk::ScrolledWindow::static_type()) {
            scroll.event(event);
        }
        gtk::glib::Propagation::Stop
    });
}

/// Tell the desktop when the person last used `window`, the GDK window of a
/// GTK top-level.
fn set_user_time(window: &gtk::gdk::Window, time: u32) {
    use gtk::glib::translate::ToGlibPtr;
    unsafe extern "C" {
        fn gdk_x11_window_set_user_time(window: *mut gtk::gdk::ffi::GdkWindow, time: u32);
    }
    // SAFETY: Quill allows GTK only its X11 backend, so this is a live X11
    // window, and the call only sets a property on it.
    unsafe { gdk_x11_window_set_user_time(window.to_glib_none().0, time) }
}

/// What using item `id` means to the dialog's owner.
fn outcome(d: &Dialog, id: &'static str) -> Option<Outcome> {
    let item = d.item(id);
    match id {
        "ok" => Some(Outcome::Ok),
        "cancel" => Some(Outcome::Cancel),
        "apply" => Some(Outcome::Apply),
        _ if matches!(
            item?.kind,
            Kind::Button { .. } | Kind::Swatch { button: true, .. }
        ) =>
        {
            Some(Outcome::Button(id))
        }
        _ => Some(Outcome::Changed(id)),
    }
}

/// GTK's own message box for an alert.
fn alert_window(parent: &gtk::Window, d: &Dialog, sender: &Sender) -> gtk::Window {
    let buttons: Vec<(&'static str, &str)> = d
        .items
        .iter()
        .filter(|i| matches!(i.kind, Kind::Button { .. }))
        .map(|i| (i.id, i.label.as_str()))
        .collect();
    let kind = if buttons.len() > 1 {
        gtk::MessageType::Question
    } else {
        gtk::MessageType::Info
    };
    let alert = gtk::MessageDialog::new(
        Some(parent),
        gtk::DialogFlags::MODAL,
        kind,
        gtk::ButtonsType::None,
        &alert_message(d),
    );
    // The dialog lists its default button first; GNOME puts it last.
    for (index, (_, label)) in buttons.iter().enumerate().rev() {
        let button = alert.add_button(label, gtk::ResponseType::Other(index as u16));
        if index == 0 {
            button.style_context().add_class("suggested-action");
        }
    }
    alert.set_default_response(gtk::ResponseType::Other(0));
    let ids: Vec<&'static str> = buttons.iter().map(|b| b.0).collect();
    let sender = sender.clone();
    alert.connect_response(move |_, response| {
        // Escape and the close button arrive as a delete event instead.
        if let gtk::ResponseType::Other(index) = response
            && let Some(id) = ids.get(usize::from(index))
        {
            sender.send(id);
        }
    });
    alert.upcast()
}

/// Whether two items share a line of the dialog.
fn same_line(a: &Item, b: &Item) -> bool {
    a.rect.y < b.rect.bottom() && b.rect.y < a.rect.bottom()
}

/// The width an item needs. A label may use the room up to the next item on
/// its line; its own rectangle is only a guess at its width.
fn need_across(d: &Dialog, item: &Item, width: f32) -> Option<Need> {
    let r = item.rect;
    let labeled = matches!(item.kind, Kind::Text | Kind::Note | Kind::Radio { .. })
        || matches!(item.kind, Kind::Check { switch: false, .. });
    let (end, size) = if labeled {
        let next = d
            .items
            .iter()
            .filter(|other| other.rect.x > r.x && same_line(item, other))
            .map(|other| other.rect.x)
            .min_by(f32::total_cmp);
        (next.unwrap_or(d.width - 12.0), width + LABEL_GAP)
    } else {
        // A pop-up with one very long choice cuts it short.
        let most = match item.kind {
            Kind::Popup { .. } if !choices::arrow_only(item) && !item.segmented => {
                r.w * ACROSS * 1.4
            }
            _ => f32::INFINITY,
        };
        (r.right(), width.min(most))
    };
    (end > r.x).then_some(Need {
        start: r.x,
        end,
        size,
    })
}

/// The height an item needs, in the parts of its rectangle that need it.
fn needs_down(d: &Dialog, item: &Item, control: &Control, height: f32) -> Vec<Need> {
    let r = item.rect;
    let bottom = clear_bottom(d, r);
    let need = |end: f32, size: f32| Need {
        start: r.y,
        end,
        size,
    };
    match control {
        Control::Switch { label, .. } if has_help(item) => {
            let words = label.preferred_size().1.height as f32;
            vec![need(bottom, height), need(r.y + 16.0, words)]
        }
        // A list scrolls in the height it is given.
        Control::List(_) | Control::Lines { .. } => Vec::new(),
        // A frame needs room for its title, above what it holds.
        Control::Group(frame) => {
            let title = frame
                .label_widget()
                .map_or(0.0, |w| w.preferred_size().1.height as f32);
            let first = d
                .items
                .iter()
                .map(|i| i.rect)
                .filter(|i| i.y > r.y && i.y < bottom && i.x >= r.x && i.x < r.right());
            let first = first.map(|i| i.y).fold(r.y + 16.0, f32::min);
            vec![need(first, title + 2.0)]
        }
        _ => vec![need(bottom, height)],
    }
}

/// Where an item at `r` ends: its bottom, or the top of the next row when
/// they overlap by a point or two. That does not show in Quill's drawing, but
/// it would here, where both grow.
fn clear_bottom(d: &Dialog, r: Rect) -> f32 {
    d.items
        .iter()
        .map(|i| i.rect.y)
        .filter(|y| *y > r.bottom() - 3.0)
        .fold(r.bottom(), f32::min)
}

/// The height of the dialog without the room some leave empty at the bottom.
fn used_height(d: &Dialog) -> f32 {
    let last = d.items.iter().map(|i| i.rect.bottom()).fold(0.0, f32::max);
    d.height.min(last + 12.0)
}

/// The control a label names: the nearest on its line. None when there is
/// more text under the label beside the same control, since then the label
/// is the first line of several.
fn control_beside(d: &Dialog, label: &Item) -> Option<Rect> {
    let middle = label.rect.y + label.rect.h / 2.0;
    let control = d
        .items
        .iter()
        .filter(|i| {
            matches!(
                i.kind,
                Kind::Field { .. }
                    | Kind::Popup { .. }
                    | Kind::Button { .. }
                    | Kind::Slider { .. }
                    | Kind::Swatch { button: true, .. }
            ) && !i.wrapped
                && (i.rect.y..i.rect.bottom()).contains(&middle)
        })
        .min_by(|a, b| {
            let away = |i: &Item| (i.rect.x - label.rect.x).abs();
            away(a).total_cmp(&away(b))
        })?
        .rect;
    let first_of_several = d.items.iter().any(|i| {
        matches!(i.kind, Kind::Text | Kind::Note)
            && i.rect.x == label.rect.x
            && i.rect.y != label.rect.y
            && i.rect.y < control.bottom()
            && i.rect.bottom() > control.y
    });
    (!first_of_several).then_some(control)
}
