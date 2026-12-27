//! Color in GTK dialogs: boxes of color, sliders whose track shows what
//! they mix, and the palette that opens under a color box.

use super::{ACROSS, DOWN, POPOUT_CLOSED, Sender};
use crate::dialog::{PopItem, Popout};
use crate::dialog_fit::{Need, Stretch};
use gtk::prelude::*;
use quill_base::canvas::Rect;
use std::cell::Cell;
use std::rc::Rc;

/// A box of one color, or an empty one for no color.
#[derive(Clone)]
pub struct ColorBox {
    pub area: gtk::DrawingArea,
    rgb: Rc<Cell<Option<u32>>>,
    marked: Rc<Cell<bool>>,
}

impl ColorBox {
    pub fn new(rgb: Option<u32>) -> ColorBox {
        let made = ColorBox {
            area: gtk::DrawingArea::new(),
            rgb: Rc::new(Cell::new(rgb)),
            marked: Rc::default(),
        };
        let (rgb, marked) = (made.rgb.clone(), made.marked.clone());
        made.area.connect_draw(move |area, c| {
            // A picture that cannot be drawn only leaves the box empty.
            let _ = draw_box(area, c, rgb.get(), marked.get());
            gtk::glib::Propagation::Proceed
        });
        made
    }

    pub fn set(&self, rgb: Option<u32>, marked: bool) {
        let before = (self.rgb.replace(rgb), self.marked.replace(marked));
        if before != (rgb, marked) {
            self.area.queue_draw();
        }
    }
}

fn draw_box(
    area: &gtk::DrawingArea,
    c: &gtk::cairo::Context,
    rgb: Option<u32>,
    marked: bool,
) -> Result<(), gtk::cairo::Error> {
    let (w, h) = (
        f64::from(area.allocated_width()),
        f64::from(area.allocated_height()),
    );
    let inset = if marked { 3.5 } else { 0.5 };
    c.rectangle(inset, inset, w - 2.0 * inset, h - 2.0 * inset);
    if let Some(rgb) = rgb {
        let part = |shift: u32| f64::from((rgb >> shift) & 0xFF) / 255.0;
        c.set_source_rgb(part(16), part(8), part(0));
        c.fill_preserve()?;
    }
    c.set_source_rgba(0.5, 0.5, 0.5, if rgb.is_some() { 1.0 } else { 0.4 });
    c.set_line_width(1.0);
    c.stroke()?;
    if marked {
        let accent = area.style_context().lookup_color("theme_selected_bg_color");
        let (r, g, b) = accent.map_or((0.2, 0.5, 0.9), |a| (a.red(), a.green(), a.blue()));
        c.set_source_rgb(r, g, b);
        c.set_line_width(2.0);
        c.rectangle(1.0, 1.0, w - 2.0, h - 2.0);
        c.stroke()?;
    }
    Ok(())
}

/// A slider with its track shading from one color to another.
pub struct Slider {
    pub scale: gtk::Scale,
    look: gtk::CssProvider,
    track: Cell<(u32, u32)>,
}

impl Slider {
    pub fn new(id: &'static str, max: i32, sender: Sender) -> Slider {
        let scale = gtk::Scale::with_range(
            gtk::Orientation::Horizontal,
            0.0,
            f64::from(max.max(1)),
            1.0,
        );
        scale.set_draw_value(false);
        let look = gtk::CssProvider::new();
        scale
            .style_context()
            .add_provider(&look, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        scale.connect_value_changed(move |_| sender.send(id));
        Slider {
            scale,
            look,
            // No color, so the first real track differs.
            track: Cell::new((u32::MAX, u32::MAX)),
        }
    }

    pub fn sync(&self, value: i32, (from, to): (u32, u32)) {
        self.scale.set_value(f64::from(value));
        if self.track.replace((from, to)) != (from, to) {
            let css = format!(
                "scale trough {{ background-image: linear-gradient(to right, #{from:06x}, \
                 #{to:06x}); min-height: 8px; }} \
                 scale highlight {{ background: none; border-color: transparent; }}"
            );
            // A track that cannot be colored keeps the theme's.
            let _ = self.look.load_from_data(css.as_bytes());
        }
    }

    pub fn value(&self) -> i32 {
        self.scale.value().round() as i32
    }
}

enum Part {
    Color(ColorBox),
    Button(gtk::Button),
    Text(gtk::Label),
}

impl Part {
    fn widget(&self) -> &gtk::Widget {
        match self {
            Part::Color(c) => c.area.upcast_ref(),
            Part::Button(b) => b.upcast_ref(),
            Part::Text(l) => l.upcast_ref(),
        }
    }
}

/// The palette open under a color box: a small window that closes at a
/// press anywhere else, as a combo box's list does.
pub struct Palette {
    window: gtk::Window,
    parts: Vec<Part>,
    shown: Popout,
    /// Whether the last press on a color was the second of a double-click.
    pub double: Rc<Cell<bool>>,
}

impl Drop for Palette {
    fn drop(&mut self) {
        self.window.grab_remove();
        if let Some(seat) = self.window.display().default_seat() {
            seat.ungrab();
        }
        // SAFETY: GTK objects are made and destroyed on winit's main thread,
        // and nothing uses the window or its parts after this.
        unsafe { self.window.destroy() };
    }
}

impl Palette {
    /// Open `popout` under `anchor`, a control of the dialog `parent`.
    pub fn open(
        parent: &gtk::Window,
        anchor: &gtk::Widget,
        popout: &Popout,
        sender: &Sender,
    ) -> Palette {
        let window = gtk::Window::new(gtk::WindowType::Popup);
        window.set_type_hint(gtk::gdk::WindowTypeHint::Combo);
        window.set_transient_for(Some(parent));
        window.set_attached_to(Some(anchor));
        window.set_resizable(false);
        let frame = gtk::Frame::new(None);
        frame.set_shadow_type(gtk::ShadowType::Out);
        let fixed = gtk::Fixed::new();
        frame.add(&fixed);
        window.add(&frame);
        let double = Rc::new(Cell::new(false));
        let parts: Vec<Part> = popout
            .items
            .iter()
            .map(|item| part(item, sender, &double))
            .collect();
        for part in &parts {
            fixed.put(part.widget(), 0, 0);
        }
        frame.show_all();
        place(&fixed, popout, &parts);
        let palette = Palette {
            window,
            parts,
            shown: popout.clone(),
            double,
        };
        palette.fill(popout);
        palette.close_outside(sender);
        palette.show_under(parent, anchor);
        palette
    }

    /// Show `popout` in this window. False when it has other parts, as when
    /// a color is added or deleted, and needs a new window.
    pub fn sync(&mut self, popout: &Popout) -> bool {
        if self.shown == *popout {
            return true;
        }
        let same = |(a, b): (&PopItem, &PopItem)| a.id == b.id && a.rect == b.rect;
        if self.shown.anchor != popout.anchor
            || self.shown.items.len() != popout.items.len()
            || !self.shown.items.iter().zip(&popout.items).all(same)
        {
            return false;
        }
        self.fill(popout);
        self.shown = popout.clone();
        true
    }

    fn fill(&self, popout: &Popout) {
        for (part, item) in self.parts.iter().zip(&popout.items) {
            match part {
                Part::Color(color) => color.set(item.rgb, item.selected),
                Part::Button(button) => button.set_sensitive(item.enabled),
                Part::Text(_) => {}
            }
            part.widget().set_tooltip_text(item.tip.as_deref());
        }
    }

    /// Close at Escape or a press outside the window.
    fn close_outside(&self, sender: &Sender) {
        self.window
            .add_events(gtk::gdk::EventMask::BUTTON_PRESS_MASK);
        let close = sender.clone();
        self.window
            .connect_button_press_event(move |window, press| {
                let (x, y) = press.root();
                let (left, top) = window.position();
                let (w, h) = window.size();
                let inside = (f64::from(left)..f64::from(left + w)).contains(&x)
                    && (f64::from(top)..f64::from(top + h)).contains(&y);
                if !inside {
                    close.send(POPOUT_CLOSED);
                }
                gtk::glib::Propagation::Stop
            });
        let close = sender.clone();
        self.window.connect_key_press_event(move |_, key| {
            if key.keyval() == gtk::gdk::keys::constants::Escape {
                close.send(POPOUT_CLOSED);
            }
            gtk::glib::Propagation::Stop
        });
    }

    fn show_under(&self, parent: &gtk::Window, anchor: &gtk::Widget) {
        let below = anchor.translate_coordinates(parent, 0, anchor.allocated_height() + 2);
        if let (Some((x, y)), Some(under)) = (below, parent.window()) {
            let (_, left, top) = under.origin();
            let (mut x, mut y) = (left + x, top + y);
            let (_, size) = self.window.preferred_size();
            if let Some(monitor) = under.display().monitor_at_window(&under) {
                let room = monitor.workarea();
                x = x.min(room.x() + room.width() - size.width).max(room.x());
                if y + size.height > room.y() + room.height() {
                    y = (y - anchor.allocated_height() - 4 - size.height).max(room.y());
                }
            }
            self.window.move_(x, y);
        }
        self.window.show();
        self.window.grab_add();
        if let (Some(own), Some(seat)) =
            (self.window.window(), self.window.display().default_seat())
        {
            // Without the grab, a press outside Quill leaves it open.
            let _ = seat.grab(
                &own,
                gtk::gdk::SeatCapabilities::ALL_POINTING,
                true,
                None,
                None,
                None,
            );
        }
    }
}

fn part(item: &PopItem, sender: &Sender, double: &Rc<Cell<bool>>) -> Part {
    let (id, sender) = (item.id, sender.clone());
    if item.framed {
        let button = gtk::Button::with_label(item.label);
        button.connect_clicked(move |_| sender.send(id));
        return Part::Button(button);
    }
    if !item.label.is_empty() {
        let label = gtk::Label::new(Some(item.label));
        label.set_xalign(0.0);
        return Part::Text(label);
    }
    let color = ColorBox::new(item.rgb);
    color
        .area
        .add_events(gtk::gdk::EventMask::BUTTON_PRESS_MASK);
    let double = double.clone();
    color.area.connect_button_press_event(move |_, press| {
        use gtk::gdk::EventType;
        if press.event_type() != EventType::TripleButtonPress {
            double.set(press.event_type() == EventType::DoubleButtonPress);
            sender.send(id);
        }
        gtk::glib::Propagation::Stop
    });
    Part::Color(color)
}

/// Put the parts where the palette has them, with room for the theme's
/// buttons and font.
fn place(fixed: &gtk::Fixed, popout: &Popout, parts: &[Part]) {
    let sizes: Vec<(f32, f32)> = parts
        .iter()
        .map(|part| {
            let (_, size) = part.widget().preferred_size();
            (size.width as f32, size.height as f32)
        })
        .collect();
    let needs = |side: fn(&Rect) -> (f32, f32), size: fn(&(f32, f32)) -> f32| -> Vec<Need> {
        let items = popout.items.iter().zip(&sizes);
        items
            .map(|(item, natural)| {
                let (start, end) = side(&item.rect);
                let size = size(natural);
                Need { start, end, size }
            })
            .collect()
    };
    let across = needs(|r| (r.x, r.right()), |s| s.0);
    let down = needs(|r| (r.y, r.bottom()), |s| s.1);
    let across = Stretch::new(&across, ACROSS, popout.size.0);
    let down = Stretch::new(&down, DOWN, popout.size.1);
    for (item, part) in popout.items.iter().zip(parts) {
        let r = item.rect;
        part.widget().set_size_request(
            across.span(r.x, r.right()).round() as i32,
            down.span(r.y, r.bottom()).round() as i32,
        );
        fixed.move_(
            part.widget(),
            across.at(r.x).round() as i32,
            down.at(r.y).round() as i32,
        );
    }
    fixed.set_size_request(
        across.at(popout.size.0).round() as i32,
        down.at(popout.size.1).round() as i32,
    );
}
