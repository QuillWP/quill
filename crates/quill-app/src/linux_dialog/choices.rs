//! The dialog's pop-ups that a GTK combo box cannot be: menus of fonts with
//! their faces, menus behind a title or an arrow, and rows of segments.

use super::Sender;
use crate::dialog::{Item, Kind};
use crate::linux_menu;
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// A pop-up narrower than this is only an arrow beside its field.
const ARROW_ONLY: f32 = 30.0;

/// Whether a pop-up is only an arrow.
pub fn arrow_only(item: &Item) -> bool {
    item.rect.w < ARROW_ONLY
}

/// Whether pop-up `item` needs a menu of its own here: GTK's combo box has
/// no submenus, no title that stays, and no choice it shows but does not
/// offer.
pub fn needs_menu(item: &Item) -> bool {
    let fonts = matches!(
        item.kind,
        Kind::Popup {
            font_families: Some(_),
            ..
        }
    );
    fonts || arrow_only(item) || !item.label.is_empty() || item.mixed_last
}

/// A button that opens a menu, made when it is opened: a list of every font
/// is long, and some dialogs have many.
pub struct Choice {
    pub button: gtk::Button,
    /// What the button reads. An arrow alone has none.
    label: Option<gtk::Label>,
    /// The item as last shown, for its menu.
    item: Rc<RefCell<Item>>,
    /// The id of the menu item last picked.
    pub picked: Rc<Cell<u32>>,
}

impl Choice {
    pub fn new(item: &Item, sender: Sender) -> Choice {
        let button = gtk::Button::new();
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let label = (!arrow_only(item)).then(|| {
            let label = gtk::Label::new(None);
            label.set_xalign(0.0);
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            row.pack_start(&label, true, true, 0);
            label
        });
        let arrow = gtk::Image::from_icon_name(Some("pan-down-symbolic"), gtk::IconSize::Button);
        row.pack_end(&arrow, label.is_none(), true, 0);
        button.add(&row);
        let choice = Choice {
            button,
            label,
            item: Rc::new(RefCell::new(item.clone())),
            picked: Rc::new(Cell::new(0)),
        };
        choice.open_when_clicked(sender);
        choice
    }

    fn open_when_clicked(&self, sender: Sender) {
        let id = self.item.borrow().id;
        let picked = self.picked.clone();
        let choose: Rc<dyn Fn(u32)> = Rc::new(move |choice| {
            picked.set(choice);
            sender.send(id);
        });
        let item = self.item.clone();
        let opened: Rc<RefCell<Option<gtk::Menu>>> = Rc::default();
        let last = opened.clone();
        self.button.connect_clicked(move |button| {
            destroy(&opened);
            let menu = linux_menu::choices(&menu_of(&item.borrow()), &choose);
            menu.set_attach_widget(Some(button));
            menu.popup_at_widget(
                button,
                gtk::gdk::Gravity::SouthWest,
                gtk::gdk::Gravity::NorthWest,
                None,
            );
            // Bring the choice now made into view.
            if let Some(now) = menu.active() {
                menu.select_item(&now);
            }
            *opened.borrow_mut() = Some(menu);
        });
        self.button.connect_destroy(move |_| destroy(&last));
    }

    /// Show what `item` has chosen.
    pub fn sync(&self, item: &Item) {
        let Kind::Popup {
            options, selected, ..
        } = &item.kind
        else {
            return;
        };
        if let Some(label) = &self.label {
            let text = if item.label.is_empty() {
                options.get(*selected).map_or("", String::as_str)
            } else {
                &item.label
            };
            label.set_text(text);
        }
        let same = matches!(
            &self.item.borrow().kind,
            Kind::Popup { options: o, selected: s, .. } if o == options && s == selected
        );
        if !same {
            *self.item.borrow_mut() = item.clone();
        }
    }
}

fn destroy(menu: &RefCell<Option<gtk::Menu>>) {
    if let Some(old) = menu.borrow_mut().take() {
        // SAFETY: GTK objects are made and destroyed on winit's main thread,
        // and this was the last use of the menu.
        unsafe { old.destroy() };
    }
}

/// The menu for pop-up `item`. One that only starts something, behind an
/// arrow or a title, has no choice to mark.
fn menu_of(item: &Item) -> crate::menu::Menu {
    let mut menu = item.popup_menu().0;
    if arrow_only(item) || !item.label.is_empty() {
        for row in &mut menu.items {
            row.checked = false;
            row.checkable = false;
        }
    }
    menu
}

/// A few short choices side by side, one of them pressed in.
pub struct Segments {
    pub row: gtk::Box,
    buttons: Vec<gtk::ToggleButton>,
    pub picked: Rc<Cell<usize>>,
}

impl Segments {
    pub fn new(id: &'static str, options: &[String], sender: &Sender) -> Segments {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        row.set_homogeneous(true);
        row.style_context().add_class("linked");
        let picked = Rc::new(Cell::new(0));
        let buttons = options
            .iter()
            .enumerate()
            .map(|(index, option)| {
                let button = gtk::ToggleButton::with_label(option);
                let (picked, sender) = (picked.clone(), sender.clone());
                button.connect_clicked(move |_| {
                    if !sender.syncing.get() {
                        picked.set(index);
                        sender.send(id);
                    }
                });
                row.pack_start(&button, true, true, 0);
                button
            })
            .collect();
        Segments {
            row,
            buttons,
            picked,
        }
    }

    pub fn sync(&self, selected: usize) {
        for (index, button) in self.buttons.iter().enumerate() {
            button.set_active(index == selected);
        }
    }
}
