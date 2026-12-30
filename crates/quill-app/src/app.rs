//! The application: windows, the event loop, and routing input to the
//! menu bar, ribbon, ruler and text.

#[cfg(not(target_os = "macos"))]
use crate::build_info::{APP_NAME, app_text};
use crate::format_dialogs::Which;
#[cfg(target_os = "linux")]
use crate::linux_window::Window;
use crate::pane::Pane;
use quill_base::action::Action;
use quill_base::canvas::Rect;
use quill_base::commands::Cmd;
use quill_layout::{Catalog, FontFamilyInfo, Fonts, GlyphCache};
use quill_view::docview::{Clipboard, DocView, Effect};
use quill_widgets::chrome::ScrollPart;
use quill_widgets::dialog::{DKey, Dialog};
#[cfg(not(target_os = "wasi"))]
use quill_widgets::widget_event::{EventSender, WidgetEvent};
use std::path::PathBuf;
use std::time::Instant;
use winit::event_loop::EventLoopProxy;
#[cfg(not(target_os = "linux"))]
use winit::window::Window;
use winit::window::{CustomCursor, WindowId};

// Tests cannot show a message box, so some of these go unused there.
#[cfg_attr(test, allow(unused_imports))]
pub(crate) use quill_widgets::alerts::{alert, ask, message_box, warn};
mod commands;
mod dialogs;
mod doc_windows;
mod docx_guard;
mod effects;
mod event_loop;
mod files;
mod fonts;
mod format_edit;
mod format_preview;
#[cfg(any(test, target_os = "wasi"))]
mod gestures;
mod input;
mod line_edit;
#[cfg(target_os = "linux")]
mod linux_dialogs;
mod menu_track;
mod mouse;
mod page_editor;
mod paint;
mod palette_window;
mod panes;
#[cfg(target_os = "macos")]
mod platform;
#[cfg(target_os = "macos")]
mod preferences;
mod print;
#[cfg(target_os = "macos")]
mod printing;
mod redraw;
mod revisions;
mod ribbon_ui;
mod save_format;
mod scrolling;
mod sessions;
mod snapshot;
mod startup;
mod styles;
#[cfg(not(target_os = "macos"))]
mod system_preview;
mod tips;
mod toolbar_palette;
#[cfg(target_os = "wasi")]
mod touch;
mod updates;
mod window_ui;
#[cfg(not(target_os = "wasi"))]
mod zotero;
pub use files::{reads_bookmarks, reads_fields};
pub use fonts::start_font_load;
use fonts::{FontFolders, FontLoad};
use menu_track::MenuTrack;
use tips::Tip;
mod zoom;

use doc_windows::DocWindow;
#[cfg(not(target_os = "macos"))]
use event_loop::window_icon;
use mouse::{FrameDrag, ScaleDrag};
#[cfg(target_os = "macos")]
use scrolling::native_scroll_value;
use scrolling::{Split, scroll_step};

pub use snapshot::{snapshot, snapshot_pixels};

/// The split box at the top of the scroll bar, and the bar between panes.
const SPLIT_BOX: f32 = 7.0;
const DIVIDER: f32 = 7.0;
/// Panes smaller than this close when the divider is let go.
const MIN_PANE: f32 = 24.0;

/// Everything about one document window that is not the OS window itself.
/// Shared by real windows and offscreen snapshots.
/// How long the status bar says a document was autosaved.
pub(crate) const AUTOSAVE_NOTICE: std::time::Duration = std::time::Duration::from_secs(3);

pub struct WinState {
    pub view: DocView,
    menu: Option<MenuTrack>,
    scroll_press: Option<(ScrollPart, f32, f32)>,
    horizontal_press: Option<(ScrollPart, f32, f32)>,
    status_controls: quill_widgets::chrome::StatusControls,
    /// When the last autosave finished, for the status bar's brief notice.
    pub(super) autosaved: Option<Instant>,
    /// A recovery copy is being written.
    pub(super) autosaving: bool,
    selected_words: Option<(u64, quill_core::Selection, usize)>,
    /// Open dialogs and what they are for; the last is in front (Tabs can
    /// open over Paragraph, as in the original).
    pub dialogs: Vec<(Which, Dialog)>,
    vscroll: Rect,
    /// Window size in interface units (points divided by `ui`).
    width: f32,
    height: f32,
    /// How much larger than the original's 72 dpi sizes the window furniture is
    /// drawn. Text is never scaled by this.
    pub ui: f32,
    /// Drawing in dark mode (Preferences > View > Appearance, or the
    /// system's when that is Auto): the interface and the page go dark.
    pub dark: bool,
    /// The Stylesheet palette's own state; whether it shows, its tab and
    /// whether it is docked are the settings'.
    palette: crate::styles_palette::Palette,
    position_frames: bool,
    frame_drag: Option<FrameDrag>,
    /// The color palette popped out beside a dialog's color, while it is.
    /// The color pop-out's state, and the color box it came out of.
    color_pop: Option<(&'static str, quill_widgets::palette::PaletteState)>,
    /// The draft last painted while formatting is being tried.
    preview: Option<(format_preview::PreviewKey, quill_view::docview::Draft)>,
    /// The header or footer pane, if open. While it has focus its view is
    /// in `view` (so the formatting toolbar, ruler, keys and menus work on
    /// it) and the main text's view waits in the pane.
    pane: Option<Pane>,
    /// A print job the Print dialog asked for, for the application to run.
    pub pending_print: Option<crate::page_dialogs::PrintJob>,
    /// A command effect produced while accepting a dialog.
    pending_dialog_effect: Option<Effect>,
    /// Merged letters to print in place of the window's document.
    pub print_doc: Option<quill_core::Document>,
    /// A document to open in a window of its own (merged letters).
    pub pending_window: Option<(quill_core::Document, String)>,
    /// The Zotero command this window is waiting for.
    #[cfg(not(target_os = "wasi"))]
    zotero: Option<quill_view::docview::zotero::Transaction>,
    /// How many merged documents this window has made, to name them.
    form_letters: u32,
    /// The front dialog took the last mouse press, so moves and the
    /// release go to it.
    dialog_mouse: bool,
    /// Font names, for dialogs opened from other dialogs.
    font_names: Vec<String>,
    /// Installed family variants, for nested Character dialogs.
    font_families: Vec<FontFamilyInfo>,
    /// Where the pointer is, in interface units, and wheel movement not
    /// yet worth a whole row in a dialog's list.
    pointer: (f32, f32),
    wheel_rest: f32,
    review: ReviewPane,
    toolbar: ToolbarState,
    split: SplitState,
    zoom: ZoomState,
    native: NativeState,
    /// Whether fingers are being used, so the ends of a selection show.
    #[cfg(target_os = "wasi")]
    touched: bool,
    /// The on-screen keyboard changed the window's height: scroll to the
    /// insertion point once the window's parts have their new places.
    #[cfg(target_os = "wasi")]
    caret_after_resize: bool,
}

/// Sidebar selection and layout belong to the same review list.
struct ReviewPane {
    filter: revisions::Filter,
    closed: bool,
    width: Option<f32>,
    resize: Option<f32>,
    resize_text_width: Option<f32>,
    badge_hover: Option<usize>,
    badges: Vec<revisions::Badge>,
    /// The width of the strip beside the text that holds the badges, as of
    /// the last paint.
    lane: f32,
    /// The Review list's selected row, and the item the insertion point
    /// was last in: moving it into another item selects that one.
    selected: Option<revisions::Item>,
    caret: Option<revisions::Item>,
    /// How far the Review list is scrolled, and how far it can go.
    scroll: f32,
    max_scroll: f32,
    /// Scroll the list to show the selected row at the next paint.
    reveal: bool,
    /// The rows as last laid out, in window points, for clicks.
    rows: Vec<revisions::Row>,
}

/// Visibility and pointer feedback for the ribbon and ruler.
struct ToolbarState {
    pub show_ruler: bool,
    scale_drag: Option<ScaleDrag>,
    field_edit: Option<format_edit::Edit>,
    /// The ribbon's Font Color palette, while it is open.
    color_palette: Option<toolbar_palette::ToolPalette>,
    /// Where the Font Color palette opens, and whether it comes back when
    /// the color editor it started is done.
    color_anchor: Rect,
    return_to_color: bool,
    /// View > Ribbon: whether the ribbon shows.
    pub show: bool,
    ribbon: crate::ribbon::State,
    /// The ribbon button under the pointer.
    ribbon_hover: Option<usize>,
    /// The tooltip for the control under the pointer, once it has rested.
    tip: Option<Tip>,
    /// When and where the ruler was last clicked, to spot double-clicks.
    last_ruler_click: Option<(Instant, f32, f32)>,
}

/// The active split shares the main view. The other scrollbar also serves a story pane.
struct SplitState {
    panes: Option<Split>,
    /// Dragging the split box or the divider: where it is now.
    drag: Option<f32>,
    /// The other pane's scroll bar.
    other_scrollbar: Rect,
    last_click: Option<Instant>,
}

/// The applied document scale and any unfinished edit to its toolbar field.
struct ZoomState {
    /// Screen-only scale for the document. Layout and saved measurements stay
    /// in document points.
    scale: f32,
    edit: Option<line_edit::LineEdit>,
}

/// Window host capabilities and the presentation state they control.
struct NativeState {
    /// Whether the window fills the screen (View > Enter Full Screen).
    pub full_screen: bool,
    /// Draw the menu bar inside the window (where the system has none).
    pub own_menu_bar: bool,
    /// Real macOS windows use floating AppKit scrollbars. Snapshots and the
    /// portable window keep Quill's drawn controls.
    scrollbars: bool,
    /// The current dialog is being presented by AppKit. Snapshots and any
    /// dialog whose native construction failed keep the portable renderer.
    // Set everywhere, read only by the Mac's native dialogs.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    dialogs: bool,
    /// This state belongs to a window on screen, not a snapshot, so AppKit
    /// panels such as the Colors panel can be shown from it.
    // Set everywhere, read only where AppKit panels are shown.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    on_screen: bool,
}

pub fn ui_scale(_display_scale: f32) -> f32 {
    let base = if cfg!(target_os = "macos") {
        1.2375
    } else {
        1.25
    };
    base * quill_base::settings::with(|s| s.interface_scale) as f32 / 100.0
}

/// Things the window needs from the application to build menus.
pub struct Env<'a> {
    pub font_names: &'a [String],
    pub font_families: &'a [FontFamilyInfo],
    pub recent: &'a [PathBuf],
    pub windows: &'a [(String, bool)],
}

impl WinState {
    pub fn new(view: DocView) -> Self {
        let (ruler, zoom) =
            quill_base::settings::with(|s| (s.open_with_ruler, s.document_zoom as f32 / 100.0));
        let zoom = zoom::saved_zoom(&view.doc).unwrap_or(zoom);
        let mut view = view;
        view.open_in_its_view();
        WinState {
            view,
            menu: None,
            scroll_press: None,
            horizontal_press: None,
            status_controls: quill_widgets::chrome::StatusControls::default(),
            autosaved: None,
            autosaving: false,
            selected_words: None,
            dialogs: Vec::new(),
            vscroll: Rect::default(),
            width: 0.0,
            height: 0.0,
            ui: 1.0,
            dark: false,
            palette: crate::styles_palette::Palette::new(crate::styles_palette::Tab::All, true),
            position_frames: false,
            frame_drag: None,
            color_pop: None,
            preview: None,
            dialog_mouse: false,
            font_names: Vec::new(),
            font_families: Vec::new(),
            pointer: (0.0, 0.0),
            wheel_rest: 0.0,
            pane: None,
            pending_print: None,
            pending_dialog_effect: None,
            print_doc: None,
            pending_window: None,
            #[cfg(not(target_os = "wasi"))]
            zotero: None,
            form_letters: 0,
            review: ReviewPane {
                filter: revisions::Filter::All,
                closed: false,
                width: None,
                resize: None,
                resize_text_width: None,
                lane: 0.0,
                badge_hover: None,
                badges: Vec::new(),
                selected: None,
                caret: None,
                scroll: 0.0,
                max_scroll: 0.0,
                reveal: false,
                rows: Vec::new(),
            },
            toolbar: ToolbarState {
                show_ruler: ruler,
                scale_drag: None,
                field_edit: None,
                color_palette: None,
                color_anchor: Rect::default(),
                return_to_color: false,
                show: true,
                ribbon: crate::ribbon::State::default(),
                ribbon_hover: None,
                tip: None,
                last_ruler_click: None,
            },
            split: SplitState {
                panes: None,
                drag: None,
                other_scrollbar: Rect::default(),
                last_click: None,
            },
            zoom: ZoomState {
                scale: zoom,
                edit: None,
            },
            #[cfg(target_os = "wasi")]
            touched: false,
            #[cfg(target_os = "wasi")]
            caret_after_resize: false,
            native: NativeState {
                full_screen: false,
                own_menu_bar: !cfg!(target_os = "macos"),
                scrollbars: false,
                dialogs: false,
                on_screen: false,
            },
        }
    }

    /// Run a menu action. Returns what the application should do.
    pub fn act(&mut self, action: Action, clip: &mut Clipboard) -> Effect {
        quill_base::ev!("action: {action:?}");
        if self.zoom.edit.is_some() {
            match action {
                Action::Cmd(Cmd::SelectAll) => {
                    self.zoom_key(DKey::SelectAll, None);
                    return Effect::None;
                }
                Action::Cmd(Cmd::Copy | Cmd::Cut) => {
                    if let Some(text) = self.zoom_selection() {
                        clip.put_text(&text);
                        if action == Action::Cmd(Cmd::Cut) {
                            self.zoom_key(DKey::Backspace, None);
                        }
                    }
                    return Effect::None;
                }
                Action::Cmd(Cmd::Paste | Cmd::PasteText) => {
                    if let Some(text) = clip.plain_text() {
                        self.zoom_text(&text);
                    }
                    return Effect::None;
                }
                _ if !self.commit_zoom() => return Effect::None,
                _ => {}
            }
        }
        if self.toolbar.field_edit.is_some() {
            match action {
                Action::Cmd(Cmd::SelectAll) => {
                    self.format_edit_key(DKey::SelectAll, None);
                    return Effect::None;
                }
                Action::Cmd(Cmd::Copy | Cmd::Cut) => {
                    if let Some(text) = self.format_edit_selection() {
                        clip.put_text(&text);
                        if action == Action::Cmd(Cmd::Cut) {
                            self.format_edit_key(DKey::Backspace, None);
                        }
                    }
                    return Effect::None;
                }
                Action::Cmd(Cmd::Paste | Cmd::PasteText) => {
                    if let Some(text) = clip.plain_text() {
                        self.format_edit_text(&text);
                    }
                    return Effect::None;
                }
                _ if !self.commit_format_edit() => return Effect::None,
                _ => {}
            }
        }
        match action {
            Action::None | Action::Window(_) => {}
            Action::About => return Effect::About,
            Action::CheckForUpdates => return Effect::CheckForUpdates,
            Action::Licenses => return Effect::Licenses,
            Action::OpenPage(url) => open_page(url),
            #[cfg(target_os = "macos")]
            Action::ReadAloud | Action::StopReading | Action::SizeWindow | Action::MoveWindow => {}
            Action::Recent(index) => return Effect::OpenRecent(index),
            Action::RemoveRecent(index) => return Effect::RemoveRecent(index),
            Action::ClearRecent => return Effect::ClearRecent,
            Action::Zoom(choice) => self.choose_zoom(choice),
            Action::Cmd(Cmd::ZoomFillHorizontal) => {
                self.choose_zoom(quill_base::action::ZOOM_FILL_HORIZONTAL);
            }
            Action::Cmd(Cmd::ShowStylesheets) => self.toggle_palette(),
            // On while the pane is open, so choosing it again closes it.
            // (Closed, it opens on a comment: see the command itself.)
            Action::Cmd(Cmd::ViewAnnotations)
                if self.pane_shows(|s| s == quill_core::StoryId::Annotations) =>
            {
                self.close_pane();
            }
            Action::Cmd(Cmd::ViewFootnotes) => self.toggle_pane(quill_core::StoryId::Notes),
            Action::Cmd(cmd @ (Cmd::ShowChanges | Cmd::ShowComments)) => self.toggle_markup(cmd),
            Action::Cmd(Cmd::UseZotero) => {
                quill_base::settings::update(|s| s.use_zotero = !s.use_zotero);
            }
            Action::Cmd(Cmd::Header) => self.toggle_pane(quill_core::StoryId::Header),
            Action::Cmd(Cmd::Footer) => self.toggle_pane(quill_core::StoryId::Footer),
            Action::Cmd(Cmd::ZoomFillVertical) => {
                self.choose_zoom(quill_base::action::ZOOM_FILL_VERTICAL);
            }
            Action::Cmd(c) => return self.view.exec(c, false, clip),
            Action::FontVariant(name, bold, italic) => {
                let id = self.view.doc.font_id(&name);
                self.view.format_chars("Formatting", move |c| {
                    c.font = id;
                    c.bold = bold;
                    c.italic = italic;
                });
            }
            Action::Size(hp) => self.view.set_size(hp),
            Action::Highlight(color) => self.view.set_highlight(color),
            Action::CellAlign(i) => {
                if let Some(&(_, v, h)) = quill_view::docview::CELL_ALIGNMENTS.get(i) {
                    self.view.align_cells(v, h);
                }
            }
            Action::CharacterStyle(id) => self.view.set_character_style(id),
            Action::Style(id) => self.choose_style(id),
            Action::NoStyle => self.view.clear_styles(),
            Action::ClearFormatting => self.view.clear_formatting(),
            Action::Pane(story) => self.toggle_pane(story),
            Action::ToggleToolbar => {
                quill_base::settings::update(|s| s.view_toolbar = !s.view_toolbar);
                self.toolbar.show = quill_base::settings::with(|s| s.view_toolbar);
            }
            Action::ToggleRuler => self.toolbar.show_ruler = !self.toolbar.show_ruler,
            Action::ToggleMissingFonts => quill_base::settings::update(|s| {
                s.highlight_missing_fonts = !s.highlight_missing_fonts;
            }),
            Action::ToggleHidden => {
                quill_base::settings::update(|s| s.show_hidden = !s.show_hidden);
            }
            Action::ToggleFullScreen => return Effect::FullScreen,
            Action::EditSource(entry) => {
                if let Some((d, which)) = self.citation_source_dialog(entry) {
                    self.menu = None;
                    self.dialogs.push((which, d));
                }
            }
        }
        Effect::None
    }

    /// Give the paragraphs style `id`. Choosing a paragraph's own style when
    /// it has been reformatted asks whether to redefine the style or put the
    /// paragraph back.
    fn choose_style(&mut self, id: quill_core::props::StyleId) {
        if let Some(d) = crate::style_dialog::reapply(&self.view, id) {
            self.dialogs.push((Which::Reapply(id), d));
        } else {
            self.view.set_style(id);
        }
    }

    /// What the status bar says about autosave: a copy being written, one
    /// just written, or that a document with no file yet needs saving.
    fn autosave_notice(&self) -> Option<String> {
        let main = self.main_view();
        if self.autosaving {
            Some("Autosaving\u{2026}".to_owned())
        } else if self.autosaved.is_some() {
            Some("Autosaved".to_owned())
        } else if main.path.is_none() && main.doc.is_modified() {
            Some("Not saved yet. Save the file to keep it.".to_owned())
        } else {
            None
        }
    }

    fn tick(&mut self) -> bool {
        if self
            .autosaved
            .is_some_and(|t| t.elapsed() >= AUTOSAVE_NOTICE)
        {
            self.autosaved = None;
            return true;
        }
        let mut spelling_changed = self.view.check_live_spelling();
        if let Some(pane) = &mut self.pane {
            spelling_changed |= pane.other.check_live_spelling();
        }
        if let Some((part, _, _)) = self.horizontal_press
            && part != ScrollPart::Thumb
        {
            self.horizontal_step(part);
            return true;
        }
        if self.selection_scroll(true) {
            return true;
        }
        if self.toolbar.ribbon.glide() {
            return true;
        }
        if let Some(t) = &mut self.toolbar.tip
            && !t.shown
            && Instant::now() >= t.due
        {
            t.shown = true;
            return true;
        }
        if let Some((part, _, _)) = self.scroll_press
            && part != ScrollPart::Thumb
        {
            scroll_step(&mut self.view, part);
            return true;
        }
        spelling_changed
    }
}

/// Events the app sends itself.
#[derive(Debug)]
pub enum UserEvent {
    /// One of the system's own controls was used.
    #[cfg(not(target_os = "wasi"))]
    Widget(WidgetEvent),
    /// A search of the font sources finished.
    FontsFound,
    UpdateChecked(Result<Option<String>, String>),
    /// Zotero wants something of the document, or is done.
    #[cfg(not(target_os = "wasi"))]
    Zotero(zotero::Message),
    #[cfg(target_os = "linux")]
    LinuxMenu {
        window: WindowId,
        action: Action,
    },
    #[cfg(target_os = "linux")]
    LinuxClose(WindowId),
    #[cfg(target_os = "linux")]
    LinuxFocus(WindowId),
    /// A choice from the system menu bar, by item id.
    #[cfg(target_os = "macos")]
    Menu(String),
    /// The Finder sent documents to open, waiting in `mac_open::take`.
    #[cfg(target_os = "macos")]
    OpenFiles,
    /// VoiceOver pressed a start window choice, by its keyboard order.
    #[cfg(target_os = "macos")]
    StartChoice(usize),
    /// VoiceOver asked for a start window choice's menu.
    #[cfg(target_os = "macos")]
    StartMenu(usize),
    /// Quit from outside Quill (the Dock, logging out) with work unsaved.
    #[cfg(target_os = "macos")]
    Quit,
    /// A background PDF job completed another page.
    PrintProgress {
        window: WindowId,
        done: usize,
        total: usize,
    },
    /// A background PDF job finished writing or submitting its output.
    PrintFinished {
        window: WindowId,
        result: Result<(), String>,
        #[cfg(target_os = "macos")]
        native: bool,
    },
    #[cfg(target_os = "macos")]
    NativePrintReady {
        window: WindowId,
        bytes: Vec<u8>,
        title: String,
        props: quill_core::DocumentProps,
    },
    #[cfg(target_os = "macos")]
    PageSetupFinished {
        window: WindowId,
        result: Result<Option<(i32, i32)>, String>,
        document: bool,
    },
}

/// A way for the system's controls to post to the app's event queue.
#[cfg(not(target_os = "wasi"))]
pub(crate) fn widget_events(proxy: &EventLoopProxy<UserEvent>) -> EventSender {
    let proxy = proxy.clone();
    EventSender::new(move |event| proxy.send_event(UserEvent::Widget(event)).is_ok())
}

pub struct App {
    #[cfg(target_os = "macos")]
    preferences: Option<preferences::ApplicationPreferences>,
    /// AppKit permits one active print operation per thread. Also reserve
    /// this while its PDF is prepared, so repeated commands cannot queue sheets.
    #[cfg(target_os = "macos")]
    native_print_window: Option<WindowId>,
    windows: Vec<(WindowId, DocWindow)>,
    startup: Option<startup::StartupWindow>,
    checking_for_updates: bool,
    /// The command Zotero is working on, and how many there have been.
    #[cfg(not(target_os = "wasi"))]
    zotero: Option<zotero::Session>,
    #[cfg(not(target_os = "wasi"))]
    zotero_count: u64,
    /// GTK polling must not turn editor timers into continuous repainting.
    #[cfg(target_os = "linux")]
    editor_wake: Option<Instant>,
    #[cfg(target_os = "wasi")]
    touches: touch::Touches,
    /// The window in front, which menu commands act on.
    front: Option<WindowId>,
    /// The Appearance setting the windows were last given.
    appearance: Option<quill_base::settings::Appearance>,
    /// The settings the windows were last drawn with that can change in
    /// Preferences or another window: Ligatures and Use Zotero.
    drawn_with: (bool, bool),
    /// The Stylesheet palette's own window, while it shows undocked, and
    /// where it was when last closed.
    palette_window: Option<palette_window::PaletteWindow>,
    palette_at: Option<winit::dpi::PhysicalPosition<i32>>,
    /// Stands in for a document when no window is open, so the menus can
    /// still be built (File > New and Open must work).
    #[cfg(target_os = "macos")]
    blank: DocView,
    proxy: EventLoopProxy<UserEvent>,
    #[cfg(target_os = "macos")]
    native: Option<quill_widgets::native_menu::NativeMenu>,
    /// What each item of the last native context menu does.
    #[cfg(target_os = "macos")]
    context_actions: Vec<Action>,
    fonts_scan: Option<FontLoad>,
    /// A search of the font sources running after they changed, and the
    /// sources it is for. The old fonts stay in use until it is done.
    font_rescan: Option<(FontFolders, quill_base::background::Task<Catalog>)>,
    /// The window whose Locate Font… added a source: Replace Missing Fonts
    /// opens again for it once the sources have been searched.
    relist_missing: Option<WindowId>,
    /// The pointer for cropping a picture, made once.
    crop_cursor: Option<CustomCursor>,
    /// The installed fonts alone, kept so the extra font folders can be
    /// switched on and off without scanning the system again.
    system_catalog: Option<Catalog>,
    /// The font folders and search depth `font_catalog` was built with.
    font_folders_loaded: FontFolders,
    /// Cheaply cloned paths and face metadata for independent worker fonts.
    font_catalog: Option<Catalog>,
    fonts: Option<Fonts>,
    font_names: Vec<String>,
    /// Whether the font lists now include the private system fonts.
    private_fonts_shown: bool,
    font_families: Vec<FontFamilyInfo>,
    cache: GlyphCache,
    clipboard: Option<Clipboard>,
    untitled: u32,
    /// The last group number given to windows sharing a document.
    groups: u32,
    /// Files named on the command line, opened once the event loop runs.
    pending: Vec<PathBuf>,
    recent: Vec<PathBuf>,
    last_recovery: Instant,
    recovery_serial: u64,
    recovered: bool,
    /// Whether the last session's documents have been offered at startup.
    reopened: bool,
    /// Windows: Quill is quitting and leaves the event loop at its next
    /// pause, once winit has destroyed the windows it dropped.
    #[cfg(windows)]
    leaving: bool,
    /// Windows: what documents changed as they opened, told once their
    /// window has drawn.
    #[cfg(windows)]
    open_warnings: Vec<(WindowId, files::OpenWarning)>,
}

impl App {
    pub fn new(
        fonts_scan: FontLoad,
        files: Vec<PathBuf>,
        proxy: EventLoopProxy<UserEvent>,
    ) -> Self {
        let loaded = fonts_scan.folders.clone();
        App {
            #[cfg(target_os = "macos")]
            preferences: None,
            #[cfg(target_os = "macos")]
            native_print_window: None,
            #[cfg(target_os = "wasi")]
            touches: touch::Touches::default(),
            front: None,
            appearance: None,
            drawn_with: quill_base::settings::with(|s| (s.ligatures, s.use_zotero)),
            palette_window: None,
            palette_at: None,
            #[cfg(target_os = "macos")]
            blank: DocView::new(quill_base::settings::get().new_document(), String::new()),
            proxy,
            #[cfg(target_os = "macos")]
            native: None,
            #[cfg(target_os = "macos")]
            context_actions: Vec::new(),
            pending: files,
            recent: crate::recent::load(),
            windows: Vec::new(),
            startup: None,
            checking_for_updates: false,
            #[cfg(not(target_os = "wasi"))]
            zotero: None,
            #[cfg(not(target_os = "wasi"))]
            zotero_count: 0,
            #[cfg(target_os = "linux")]
            editor_wake: None,
            fonts_scan: Some(fonts_scan),
            crop_cursor: None,
            system_catalog: None,
            font_folders_loaded: loaded,
            font_rescan: None,
            relist_missing: None,
            font_catalog: None,
            fonts: None,
            font_names: Vec::new(),
            private_fonts_shown: false,
            font_families: Vec::new(),
            cache: GlyphCache::new(),
            clipboard: None,
            untitled: 0,
            groups: 0,
            last_recovery: Instant::now(),
            recovery_serial: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as u64),
            recovered: false,
            reopened: false,
            #[cfg(windows)]
            leaving: false,
            #[cfg(windows)]
            open_warnings: Vec::new(),
        }
    }
}

/// Quill's About box.
#[cfg(target_os = "macos")]
fn about() {
    crate::mac_licenses::show_about();
}

/// Help > Licenses…: the window listing every license Quill carries.
#[cfg(target_os = "macos")]
fn licenses() {
    crate::mac_licenses::show();
}

/// A stand-in until these systems have a Licenses window: the licenses, as a
/// text file opened in the system's own program for text.
#[cfg(not(target_os = "macos"))]
fn licenses() {
    if !crate::licenses::open_text_file() {
        message_box(
            rfd::MessageLevel::Info,
            "Licenses",
            app_text!(
                "",
                "'s licenses are in the files that come with it: LICENSE-MIT, \
             LICENSE-APACHE and THIRD-PARTY-NOTICES.txt."
            ),
            rfd::MessageButtons::Ok,
        );
    }
}

/// Other systems retain the portable About box until they receive their own
/// native application-shell integration.
#[cfg(not(target_os = "macos"))]
fn about() {
    message_box(
        rfd::MessageLevel::Info,
        app_text!("About ", ""),
        format!(
            "{APP_NAME} {}{}\n\nA small word processor written in Rust.\n\n{}\nhttps://quillwp.com\nSee Help > Licenses… for the full text.",
            env!("CARGO_PKG_VERSION"),
            if cfg!(debug_assertions) {
                format!("\n{}", crate::build_info::summary())
            } else {
                String::new()
            },
            crate::licenses::SUMMARY
        ),
        rfd::MessageButtons::Ok,
    );
}

/// Open a Help page in the browser, or say where it is.
fn open_page(url: &str) {
    let opened = quill_view::docview::follow_link(url);
    if !opened {
        let app = crate::build_info::APP_NAME;
        message_box(
            rfd::MessageLevel::Error,
            app,
            format!("{app} could not open your web browser. The page is at {url}"),
            rfd::MessageButtons::Ok,
        );
    }
}

#[cfg(test)]
mod dialog_tests;
#[cfg(test)]
mod pane_tests;
#[cfg(test)]
mod tests;
