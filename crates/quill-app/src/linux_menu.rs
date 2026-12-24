//! GTK menus made from Quill's own menu data. The menu bar and the pop-ups
//! in dialogs are both built here, so a list of fonts looks and scrolls the
//! same in either.

use crate::menu::{Item, Menu, WHEEL_NOTCH, wheel_rows};
use gtk::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

/// An empty menu that scrolls with the wheel like Quill's own menus.
pub fn new_menu() -> gtk::Menu {
    let menu = gtk::Menu::new();
    scroll_by_rows(&menu);
    menu
}

thread_local! {
    /// Whether a scroll event is Quill's own, on its way to GTK.
    static PASSING: Cell<bool> = const { Cell::new(false) };
    /// Whether Quill, and not the person, is changing a check mark.
    static CHECKING: Cell<bool> = const { Cell::new(false) };
}

/// GTK moves a menu by this many pixels for one notch of the wheel.
const GTK_NOTCH: f64 = 15.0;

/// Have the wheel move `menu` by whole rows, as many as in Quill's own
/// menus. GTK alone falls short in three ways. It moves 15 pixels a notch,
/// about half a row. It misses the first notch after the pointer arrives,
/// which is reported as no movement and then again as a button press. And
/// once a submenu opens, as it does by itself under a resting pointer, every
/// notch goes to the submenu, so a list of fonts with faces stops moving.
fn scroll_by_rows(menu: &gtk::Menu) {
    use gtk::gdk::ScrollDirection;
    let rest = Cell::new(0.0);
    let unmoved = Cell::new(false);
    menu.connect_scroll_event(move |menu, event| {
        // Ours, on its way to GTK.
        if PASSING.get() {
            return gtk::glib::Propagation::Proceed;
        }
        // The second report counts only when the first had no movement.
        if event.is_pointer_emulated() && !unmoved.replace(false) {
            return gtk::glib::Propagation::Stop;
        }
        let notches = match event.direction() {
            ScrollDirection::Up => -1.0,
            ScrollDirection::Down => 1.0,
            ScrollDirection::Smooth => {
                unmoved.set(event.delta() == (0.0, 0.0));
                event.delta().1
            }
            _ => return gtk::glib::Propagation::Proceed,
        };
        let mut left = rest.get();
        let rows = wheel_rows(&mut left, notches as f32 * WHEEL_NOTCH);
        rest.set(left);
        if rows != 0 {
            let under = menu_under(menu, event.root());
            if let Some(event) = scroll_event(&under, rows * row_height(&under)) {
                PASSING.set(true);
                under.event(&event);
                PASSING.set(false);
            }
        }
        gtk::glib::Propagation::Stop
    });
}

/// The menu at a place on the screen: `menu`, which was sent the event, or
/// the nearest of those it opened from. `menu` when the pointer is on none.
fn menu_under(menu: &gtk::Menu, at: (f64, f64)) -> gtk::Menu {
    let mut now = menu.clone();
    while !holds(&now, at) {
        let from = now.attach_widget().and_then(|item| item.parent());
        let Some(parent) = from.and_then(|w| w.downcast::<gtk::Menu>().ok()) else {
            return menu.clone();
        };
        now = parent;
    }
    now
}

fn holds(menu: &gtk::Menu, (x, y): (f64, f64)) -> bool {
    let Some(window) = menu.window() else {
        return false;
    };
    let (_, left, top) = window.origin();
    let inside =
        |at: f64, start: i32, size: i32| (f64::from(start)..f64::from(start + size)).contains(&at);
    inside(x, left, window.width()) && inside(y, top, window.height())
}

/// The height of the menu's rows, from its first.
fn row_height(menu: &gtk::Menu) -> i32 {
    menu.children()
        .first()
        .map_or(0, |row| row.allocated_height())
}

/// A turn of the wheel that has GTK move `menu` by `pixels`.
fn scroll_event(menu: &gtk::Menu, pixels: i32) -> Option<gtk::gdk::Event> {
    use gtk::gdk::ffi::{GDK_SCROLL_SMOOTH, GdkEvent, GdkEventScroll};
    use gtk::glib::translate::{IntoGlibPtr, ToGlibPtr};
    let window = menu.window()?;
    let event = gtk::gdk::Event::new(gtk::gdk::EventType::Scroll);
    let raw: *const GdkEvent = event.to_glib_none().0;
    let raw = raw.cast_mut().cast::<GdkEventScroll>();
    // SAFETY: the event is new, of the scroll type, and nothing else has it
    // yet. Its window starts as null, and the event frees the one it is given.
    unsafe {
        (*raw).window = window.into_glib_ptr();
        (*raw).direction = GDK_SCROLL_SMOOTH;
        (*raw).delta_y = f64::from(pixels) / GTK_NOTCH;
    }
    Some(event)
}

/// Check or clear an item, without doing what choosing it does.
pub fn set_checked(item: &gtk::CheckMenuItem, on: bool) {
    let before = CHECKING.replace(true);
    item.set_active(on);
    CHECKING.set(before);
}

/// Keep the check mark of an item with a submenu. GTK activates such an item
/// whenever its submenu opens, which turns the mark on or off.
fn hold_check(item: &gtk::CheckMenuItem) {
    item.connect_activate(|item| {
        if !CHECKING.get() {
            set_checked(item, !item.is_active());
        }
    });
}

/// The GTK item for `item`: its label in its own font, with a check mark
/// when it can have one. The caller gives it a submenu or something to do.
pub fn new_item(item: &Item) -> gtk::MenuItem {
    let node: gtk::MenuItem = if item.checkable {
        let check = gtk::CheckMenuItem::with_label(&item.label);
        if item.submenu.is_some() {
            hold_check(&check);
        }
        check.upcast()
    } else {
        gtk::MenuItem::with_label(&item.label)
    };
    if let Some(label) = node.child().and_then(|w| w.downcast::<gtk::Label>().ok())
        && (item.font.is_some() || item.style != Default::default())
    {
        label.set_attributes(Some(&label_look(item)));
    }
    node
}

fn label_look(item: &Item) -> gtk::pango::AttrList {
    use gtk::pango::{AttrFontDesc, AttrInt, AttrList, FontDescription, Style, Underline, Weight};
    let mut font = FontDescription::new();
    if let Some(family) = &item.font {
        font.set_family(family);
    }
    if item.style.bold {
        font.set_weight(Weight::Bold);
    }
    if item.style.italic {
        font.set_style(Style::Italic);
    }
    let look = AttrList::new();
    look.insert(AttrFontDesc::new(&font));
    if item.style.underline {
        look.insert(AttrInt::new_underline(Underline::Single));
    }
    look
}

/// A menu that calls `choose` with the id of the item picked, and opens at
/// the checked one.
pub fn choices(menu: &Menu, choose: &Rc<dyn Fn(u32)>) -> gtk::Menu {
    let native = new_menu();
    for item in &menu.items {
        if item.separator {
            native.append(&gtk::SeparatorMenuItem::new());
            continue;
        }
        let node = new_item(item);
        node.set_sensitive(item.enabled);
        if let Some(check) = node.downcast_ref::<gtk::CheckMenuItem>() {
            check.set_draw_as_radio(true);
            set_checked(check, item.checked);
        }
        if let Some(sub) = &item.submenu {
            node.set_submenu(Some(&choices(sub, choose)));
        } else {
            let (choose, id) = (choose.clone(), item.id);
            node.connect_activate(move |_| choose(id));
        }
        native.append(&node);
        if item.checked {
            native.set_active(native.children().len() as u32 - 1);
        }
    }
    native.show_all();
    native
}
