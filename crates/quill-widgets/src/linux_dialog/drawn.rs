//! The parts of a dialog that Quill draws itself, such as the samples of
//! lists in Bullets and Numbering, as a picture in a GTK window.

use super::{ACROSS, Sender};
use gtk::prelude::*;
use quill_base::canvas::{Canvas, Rect};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Points left clear around the picture, for a ring drawn just outside it.
const MARGIN: f32 = 4.0;

pub struct Drawn {
    pub area: gtk::DrawingArea,
    size: (f32, f32),
    picture: Rc<RefCell<Option<gtk::cairo::ImageSurface>>>,
    /// The pixels in `picture`, to see when they change.
    shown: RefCell<Vec<u32>>,
    /// Where it was last pressed, in points, and whether Shift was down.
    pub press: Rc<Cell<(f32, f32, bool)>>,
}

impl Drawn {
    pub fn new(id: &'static str, r: Rect, sender: Sender) -> Drawn {
        let size = (r.w, r.h);
        let area = gtk::DrawingArea::new();
        let pixels = |points: f32| ((points + 2.0 * MARGIN) * ACROSS).ceil() as i32;
        area.set_size_request(pixels(r.w), pixels(r.h));
        area.add_events(gtk::gdk::EventMask::BUTTON_PRESS_MASK);
        let press: Rc<Cell<(f32, f32, bool)>> = Rc::default();
        let at = press.clone();
        area.connect_button_press_event(move |_, event| {
            let (x, y) = event.position();
            let points = |pixels: f64| pixels as f32 / ACROSS - MARGIN;
            let shift = event.state().contains(gtk::gdk::ModifierType::SHIFT_MASK);
            at.set((points(x), points(y), shift));
            sender.send(id);
            gtk::glib::Propagation::Stop
        });
        let picture: Rc<RefCell<Option<gtk::cairo::ImageSurface>>> = Rc::default();
        let drawn = picture.clone();
        area.connect_draw(move |_, c| {
            if let Some(picture) = &*drawn.borrow()
                && c.set_source_surface(picture, 0.0, 0.0).is_ok()
            {
                // A picture that cannot be drawn leaves its place empty.
                let _ = c.paint();
            }
            gtk::glib::Propagation::Proceed
        });
        Drawn {
            area,
            size,
            picture,
            shown: RefCell::default(),
            press,
        }
    }

    /// Have `draw` make the picture again, on the window's own color.
    pub fn paint(&self, draw: &mut dyn FnMut(&mut Canvas, Rect)) {
        let density = self.area.scale_factor().max(1);
        let scale = ACROSS * density as f32;
        let pixels = |points: f32| ((points + 2.0 * MARGIN) * scale).ceil() as u32;
        let (w, h) = (pixels(self.size.0), pixels(self.size.1));
        let ground = self
            .area
            .style_context()
            .lookup_color("theme_bg_color")
            .map_or(0xF6F5F4, |c| {
                let part = |v: f64| (v * 255.0).round() as u32;
                part(c.red()) << 16 | part(c.green()) << 8 | part(c.blue())
            });
        let mut pixels = vec![ground; w as usize * h as usize];
        let mut canvas = Canvas::new(&mut pixels, w, h, scale);
        draw(
            &mut canvas,
            Rect::new(MARGIN, MARGIN, self.size.0, self.size.1),
        );
        if *self.shown.borrow() == pixels {
            return;
        }
        let bytes: Vec<u8> = pixels.iter().flat_map(|p| p.to_ne_bytes()).collect();
        let picture = gtk::cairo::ImageSurface::create_for_data(
            bytes,
            gtk::cairo::Format::Rgb24,
            w as i32,
            h as i32,
            w as i32 * 4,
        );
        if let Ok(picture) = picture {
            picture.set_device_scale(f64::from(density), f64::from(density));
            *self.picture.borrow_mut() = Some(picture);
            *self.shown.borrow_mut() = pixels;
            self.area.queue_draw();
        }
    }
}
