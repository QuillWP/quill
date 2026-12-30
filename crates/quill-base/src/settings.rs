//! Quill's settings: what the original kept in its settings file. Preferences
//! changes them, and Use as Default in the Document and Section dialogs
//! sets the defaults for new documents.
//!
//! They live in one global so anything can read them (the units dialogs
//! show, smart quotes while typing), and are saved as plain "key = value"
//! lines in the platform's usual place for settings.

use quill_core::{APP_NAME, Document, DocumentProps, SectionProps};
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

// Shared defaults also compile in the parser-only fuzzing library.
/// Neutral light gray behind the pages, configurable in settings.
pub const DEFAULT_PAGE_SURROUND: u32 = 0xE4E4E4;
/// Slightly darker page outline, configurable in settings.
pub const DEFAULT_PAGE_BORDER: u32 = 0xBBBBBB;

/// The view documents open in (Preferences > View).
/// A message the person can turn off with "Don't show this again". Each has
/// a fixed key for the settings file, so a new one needs only a new entry
/// here, in `key` and in `ALL`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Warning {
    /// Where to deal with missing fonts, after going on without them.
    MissingFontReminder,
    /// A font link leaves Quill for another website.
    FontLink,
    /// A recovery copy could not be written.
    AutosaveFailed,
    /// A file link is shown in the Finder, not opened.
    FileLink,
}

impl Warning {
    const ALL: [Warning; 4] = [
        Warning::MissingFontReminder,
        Warning::FontLink,
        Warning::AutosaveFailed,
        Warning::FileLink,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Warning::MissingFontReminder => "missing_font_reminder",
            Warning::FontLink => "font_link",
            Warning::AutosaveFailed => "autosave_failed",
            Warning::FileLink => "file_link",
        }
    }

    pub fn from_key(key: &str) -> Option<Warning> {
        Self::ALL.into_iter().find(|w| w.key() == key)
    }

    /// Turned off only until Quill quits, so it is never saved.
    pub fn session_only(self) -> bool {
        self == Warning::AutosaveFailed
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DefaultView {
    #[default]
    Normal,
    Outline,
    PageLayout,
}

impl DefaultView {
    pub const ALL: [DefaultView; 3] = [
        DefaultView::Normal,
        DefaultView::Outline,
        DefaultView::PageLayout,
    ];

    /// The name Preferences shows.
    pub fn label(self) -> &'static str {
        match self {
            DefaultView::Normal => "Normal",
            DefaultView::Outline => "Outline",
            DefaultView::PageLayout => "Page Layout",
        }
    }

    /// The name the settings file uses.
    fn key(self) -> &'static str {
        match self {
            DefaultView::Normal => "normal",
            DefaultView::Outline => "outline",
            DefaultView::PageLayout => "page_layout",
        }
    }
}

/// Light or dark windows (Preferences > View). Auto follows the system.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Appearance {
    #[default]
    Auto,
    Light,
    Dark,
}

impl Appearance {
    pub const ALL: [Appearance; 3] = [Appearance::Auto, Appearance::Light, Appearance::Dark];

    /// The name Preferences shows.
    pub fn label(self) -> &'static str {
        match self {
            Appearance::Auto => "Auto",
            Appearance::Light => "Light",
            Appearance::Dark => "Dark",
        }
    }

    /// The name the settings file uses.
    fn key(self) -> &'static str {
        match self {
            Appearance::Auto => "auto",
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        }
    }

    /// Whether windows draw dark, given whether the system is dark now.
    pub fn is_dark(self, system_dark: bool) -> bool {
        match self {
            Appearance::Auto => system_dark,
            Appearance::Light => false,
            Appearance::Dark => true,
        }
    }
}

/// How large the ribbon's text and big icons are (Preferences > View).
/// Interface Size scales the whole window as well; this is the ribbon alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RibbonSize {
    /// Smaller text and icons, for more buttons in a narrow window.
    #[default]
    Normal,
    /// Text and icons near the sizes Word's ribbon uses.
    Large,
}

impl RibbonSize {
    pub const ALL: [RibbonSize; 2] = [RibbonSize::Normal, RibbonSize::Large];

    /// The name Preferences shows.
    pub fn label(self) -> &'static str {
        match self {
            RibbonSize::Normal => "Default",
            RibbonSize::Large => "Large",
        }
    }

    /// The name the settings file uses.
    fn key(self) -> &'static str {
        match self {
            RibbonSize::Normal => "default",
            RibbonSize::Large => "large",
        }
    }
}

/// Whether Quill opens again the documents that were open when it last quit
/// (Preferences > Open And Save).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reopen {
    Always,
    Never,
    #[default]
    Prompt,
}

impl Reopen {
    pub const ALL: [Reopen; 3] = [Reopen::Always, Reopen::Never, Reopen::Prompt];

    /// The name Preferences shows.
    pub fn label(self) -> &'static str {
        match self {
            Reopen::Always => "Always",
            Reopen::Never => "Never",
            Reopen::Prompt => "After a crash",
        }
    }

    /// The name the settings file uses.
    fn key(self) -> &'static str {
        match self {
            Reopen::Always => "always",
            Reopen::Never => "never",
            Reopen::Prompt => "prompt",
        }
    }
}

/// The format Save suggests for a new document (Settings > Open and Save).
/// The settings hold None until the person chooses one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SaveFormat {
    Quill,
    #[default]
    Word,
    OpenDocument,
}

impl SaveFormat {
    pub const ALL: [SaveFormat; 3] = [
        SaveFormat::Quill,
        SaveFormat::Word,
        SaveFormat::OpenDocument,
    ];

    /// The name Settings shows.
    pub fn label(self) -> &'static str {
        match self {
            SaveFormat::Quill => "Quill (.qwp)",
            SaveFormat::Word => "Word (.docx)",
            SaveFormat::OpenDocument => "OpenDocument (.odt)",
        }
    }

    /// The name the settings file uses.
    fn key(self) -> &'static str {
        match self {
            SaveFormat::Quill => "qwp",
            SaveFormat::Word => "docx",
            SaveFormat::OpenDocument => "odt",
        }
    }
}

/// How Quill tells the person that a recovery copy could not be saved
/// (Preferences > Advanced).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AutosaveAlert {
    /// A warning box the first time, then the status line.
    #[default]
    WarningAndStatus,
    StatusBar,
    Nothing,
}

impl AutosaveAlert {
    pub const ALL: [AutosaveAlert; 3] = [
        AutosaveAlert::WarningAndStatus,
        AutosaveAlert::StatusBar,
        AutosaveAlert::Nothing,
    ];

    /// The name Preferences shows.
    pub fn label(self) -> &'static str {
        match self {
            AutosaveAlert::WarningAndStatus => "Warning and Status Bar",
            AutosaveAlert::StatusBar => "Status Bar",
            AutosaveAlert::Nothing => "None",
        }
    }

    /// The word the settings file holds.
    pub fn key(self) -> &'static str {
        match self {
            AutosaveAlert::WarningAndStatus => "warning",
            AutosaveAlert::StatusBar => "status",
            AutosaveAlert::Nothing => "none",
        }
    }
}

/// The unit lengths are shown in (Preferences > General).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Unit {
    #[default]
    Inch,
    Cm,
    Mm,
    Point,
    Pica,
}

impl Unit {
    pub const ALL: [Unit; 5] = [Unit::Inch, Unit::Cm, Unit::Mm, Unit::Point, Unit::Pica];

    /// The name Preferences shows.
    pub fn label(self) -> &'static str {
        match self {
            Unit::Inch => "Inch",
            Unit::Cm => "Cm",
            Unit::Mm => "Mm",
            Unit::Point => "Points",
            Unit::Pica => "Picas",
        }
    }

    /// The abbreviation measurements are written with.
    pub fn abbrev(self) -> &'static str {
        match self {
            Unit::Inch => "in",
            Unit::Cm => "cm",
            Unit::Mm => "mm",
            Unit::Point => "pt",
            Unit::Pica => "pi",
        }
    }
}

/// Quill remembers this many recent documents; the menu shows `recent_count`.
pub const MAX_RECENT_DOCUMENTS: usize = 100;
/// Quill remembers this many folders the person allowed it into.
pub const MAX_ALLOWED_FOLDERS: usize = 50;
/// How many colors Preferences saves for every document.
pub const MAX_NAMED_COLORS: usize = 256;

/// How many documents' kept fonts are remembered, newest last.
pub const MAX_ACCEPTED_DOCUMENTS: usize = 200;

/// Maximum sources in Settings > Font Sources.
pub const MAX_FONT_FOLDERS: usize = 8;
pub const DEFAULT_FONT_LEVELS: u8 = 4;
pub const MAX_FONT_LEVELS: u8 = 7;
pub const DEFAULT_AUTOSAVE_SECS: u32 = 30;

/// One extra font source (a folder, an app or a single font file), which
/// can be switched on and off.
#[derive(Clone, Debug, PartialEq)]
pub struct FontFolder {
    pub path: PathBuf,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    // General
    pub name: String,
    pub initials: String,
    /// Custom paper size, or 0 for none.
    pub unit: Unit,
    pub smart_quotes: bool,
    /// Make web and mail addresses links as they are typed.
    pub auto_links: bool,
    /// Typing "* " or "- " at the start of a paragraph starts a list.
    pub auto_lists: bool,
    /// The first letter of a paragraph and of a sentence is capitalized as
    /// it is typed (English).
    pub auto_capitalize: bool,
    /// Fix typos as words are typed. The Mac only.
    pub auto_correct: bool,
    // Spelling
    pub always_suggest: bool,
    pub spelling_as_you_type: bool,
    pub custom_dictionary: Option<PathBuf>,
    pub words_to_system: bool,
    pub ignore_uppercase: bool,
    pub ignore_numbers: bool,
    pub formatted_clipboard: bool,
    // View
    pub show_hidden: bool,
    pub table_gridlines: bool,
    /// How the gridlines look: their color, and dotted or solid.
    pub table_gridline_color: u32,
    pub table_gridline_dotted: bool,
    /// The borders a new table starts with, which it then keeps.
    pub table_border_color: u32,
    pub table_border_dotted: bool,
    /// The gray round the pages in Page Layout.
    pub page_layout_color_background: u32,
    /// The line round each page in Page Layout.
    pub page_layout_color_page_border: u32,
    pub text_boundaries: bool,
    pub default_view: DefaultView,
    /// Light, dark, or as the system is.
    pub appearance: Appearance,
    pub open_with_ruler: bool,
    pub recent_files: bool,
    pub recent_count: usize,
    /// Persistent recent documents; macOS also updates NSDocumentController.
    pub recent_documents: Vec<PathBuf>,
    // Advanced
    /// Extra places to load fonts from without installing them.
    pub font_folders: Vec<FontFolder>,
    /// How many folder levels below each font folder Quill searches.
    pub font_folder_levels: u8,
    /// Seconds between recovery saves; 0 turns them off.
    pub autosave_secs: u32,
    /// What to do when a recovery copy cannot be saved.
    pub autosave_failures: AutosaveAlert,
    // Open and Save
    pub interpret_rtf: bool,
    pub make_backup: bool,
    pub save_imports_as_copies: bool,
    /// None uses the default, Word (.docx).
    pub save_format: Option<SaveFormat>,
    pub reopen: Reopen,
    /// The saved documents open now, or when Quill last quit. Kept up to
    /// date while Quill runs, so a crash leaves the list behind.
    pub last_session: Vec<PathBuf>,
    /// Whether Quill last ended through Quit, rather than crashing or being
    /// stopped. Set false while it runs. Prompt asks to reopen the last
    /// session's documents only when this is false.
    pub quit_cleanly: bool,
    /// Folders the person let Quill into from the App Sandbox, newest
    /// first, so it can keep a Markdown file's pictures beside it.
    pub allowed_folders: Vec<PathBuf>,
    // Default Font
    pub font: String,
    /// The Default Font's style: Bold and Italic choices from its menu.
    pub font_bold: bool,
    pub font_italic: bool,
    /// Half-points.
    pub size: u16,
    // Use as Default
    pub document: DocumentProps,
    pub section: SectionProps,
    /// The zoom new documents, and files that do not say theirs, open at,
    /// as a percentage (Preferences). Zooming a window does not change it.
    /// This changes only the screen presentation, never document
    /// measurements or saved font sizes.
    pub document_zoom: f64,
    /// Interface size as a percentage of the platform's usual size, for
    /// trying out sizes by editing the settings file.
    pub interface_scale: u16,
    /// The ruler's measuring scale: its paper, and its markings and numbers.
    pub ruler_background: u32,
    pub ruler_foreground: u32,
    // Ribbon
    /// View > Ribbon: whether the ribbon shows.
    pub view_toolbar: bool,
    pub ribbon_size: RibbonSize,
    /// The Zotero tab and Insert > Zotero show in every document, not only
    /// one that has Zotero's citations.
    pub use_zotero: bool,
    /// The Stylesheet palette: shown, docked at the right (not floating),
    /// and its tab (0 All, 1 Paragraph, 2 Character).
    pub show_styles_palette: bool,
    pub styles_palette_docked: bool,
    pub styles_palette_tab: u8,
    pub styles_palette_all: bool,
    /// Where the floating palette's window was last, in screen pixels, for
    /// the next time it floats.
    pub styles_palette_at: Option<(i32, i32)>,
    /// Colors saved for every document, each with its name.
    pub named_colors: Vec<(u32, String)>,
    /// Each document's missing fonts the person chose to keep: opening
    /// that document no longer warns about them. Kept here by path because
    /// .docx and RTF have no place for it, and choosing should not make the
    /// document need saving.
    pub accepted_fonts: Vec<(PathBuf, Vec<String>)>,
    /// List the system's private fonts in the font menus.
    pub show_private_fonts: bool,
    /// Draw standard ligatures (fi, fl, ff...) where the font has them.
    pub ligatures: bool,
    /// Edit > Missing Fonts > Highlight Missing Fonts.
    pub highlight_missing_fonts: bool,
    /// The messages the person turned off. Session-only ones are kept
    /// here too but not saved.
    pub suppressed: std::collections::BTreeSet<Warning>,
}

/// Text on one line, with no tabs: `%`, line feeds, returns and tabs are
/// written as `%25`, `%0A`, `%0D` and `%09`. For values that come from
/// outside, such as a document's font names, which could otherwise add
/// lines of their own to the settings file.
pub fn escape_text(text: &str) -> String {
    text.replace('%', "%25")
        .replace('\n', "%0A")
        .replace('\r', "%0D")
        .replace('\t', "%09")
}

pub fn unescape_text(v: &str) -> String {
    v.replace("%0A", "\n")
        .replace("%0D", "\r")
        .replace("%09", "\t")
        .replace("%25", "%")
}

/// A path on one line, as `escape_text` writes it.
pub fn escape_path(path: &std::path::Path) -> String {
    escape_text(&path.to_string_lossy())
}

pub fn unescape_path(v: &str) -> PathBuf {
    PathBuf::from(unescape_text(v))
}

impl Default for Settings {
    /// Quill's defaults for a new profile.
    fn default() -> Self {
        Settings {
            name: String::new(),
            initials: String::new(),
            unit: Unit::Inch,
            view_toolbar: true,
            ribbon_size: RibbonSize::Normal,
            use_zotero: false,
            document_zoom: 150.0,
            interface_scale: 100,
            ruler_background: 0xFFFFFF,
            ruler_foreground: 0x000000,
            show_styles_palette: false,
            styles_palette_docked: true,
            styles_palette_tab: 0,
            styles_palette_all: false,
            styles_palette_at: None,
            named_colors: Vec::new(),
            accepted_fonts: Vec::new(),
            show_private_fonts: false,
            ligatures: true,
            highlight_missing_fonts: false,
            suppressed: Default::default(),
            smart_quotes: true,
            auto_links: true,
            auto_lists: true,
            auto_capitalize: true,
            auto_correct: true,
            always_suggest: true,
            spelling_as_you_type: true,
            custom_dictionary: None,
            words_to_system: false,
            ignore_uppercase: true,
            ignore_numbers: true,
            formatted_clipboard: true,
            show_hidden: false,
            table_gridlines: true,
            table_gridline_color: 0x808080,
            table_gridline_dotted: false,
            table_border_color: 0x000000,
            table_border_dotted: false,
            page_layout_color_background: DEFAULT_PAGE_SURROUND,
            page_layout_color_page_border: DEFAULT_PAGE_BORDER,
            text_boundaries: false,
            default_view: DefaultView::Normal,
            appearance: Appearance::Auto,
            open_with_ruler: true,
            recent_files: true,
            recent_count: 10,
            recent_documents: Vec::new(),
            font_folders: Vec::new(),
            font_folder_levels: DEFAULT_FONT_LEVELS,
            autosave_secs: DEFAULT_AUTOSAVE_SECS,
            autosave_failures: AutosaveAlert::default(),
            interpret_rtf: true,
            make_backup: false,
            save_imports_as_copies: true,
            save_format: None,
            reopen: Reopen::Prompt,
            last_session: Vec::new(),
            allowed_folders: Vec::new(),
            quit_cleanly: true,
            font: quill_core::default_font().into(),
            font_bold: false,
            font_italic: false,
            size: 24,
            document: DocumentProps::default(),
            section: SectionProps::default(),
        }
    }
}

impl Settings {
    /// A new, empty document with these defaults.
    pub fn new_document(&self) -> Document {
        let mut d = Document::with_default_font(&self.font, self.size);
        // Store the chosen face with the document's Normal character style.
        if self.font_bold || self.font_italic {
            let normal = d.styles.normal_character();
            let mut format = d.styles.character(normal).unwrap().format;
            format.props.bold = self.font_bold;
            format.props.italic = self.font_italic;
            d.redefine_character_style(normal, format);
        }
        d.props = self.document.clone();
        d.section = self.section.clone();
        d.summary.author = self.name.clone();
        d.keep_in_bounds();
        d.forget_history();
        d
    }

    pub fn to_text(&self) -> String {
        schema::write(self)
    }

    /// Read settings written by `to_text`. Unknown or broken lines are
    /// skipped so hand-edited files can be read safely.
    pub fn from_text(text: &str) -> Settings {
        Self::from_text_with_defaults(text, Settings::default())
    }

    fn from_text_with_defaults(text: &str, mut s: Settings) -> Self {
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let (k, v) = (k.trim(), v.trim());
            schema::read(&mut s, k, v);
        }
        s.document.keep_in_bounds();
        s.section.keep_in_bounds();
        s.recent_documents.truncate(MAX_RECENT_DOCUMENTS);
        s
    }
}

mod schema;

thread_local! {
    static CURRENT: RefCell<Settings> = RefCell::new(Settings::default());
    /// The settings file as Quill last read or wrote it, so a change that
    /// leaves the text the same is not written again.
    static WRITTEN: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Whether changes are written to disk. Off for snapshots and tests.
static PERSIST: AtomicBool = AtomicBool::new(false);

/// Where the settings file lives.
/// A settings file is a few KB of text; anything past 1 MiB, or not a
/// regular file, is refused before it is read.
const MAX_SETTINGS_BYTES: u64 = 1 << 20;

pub fn read_text(path: &std::path::Path) -> Result<String, String> {
    let bytes = quill_formats::read_file_with_limit(path, MAX_SETTINGS_BYTES)?;
    String::from_utf8(bytes).map_err(|_| "The file is not UTF-8 text.".to_string())
}

/// The name this copy of Quill keeps its files under. A debug build uses its
/// own, so it never reads or overwrites the settings and recovery files of an
/// installed Quill. `QUILL_PROFILE` picks another name for a test run.
pub fn profile() -> String {
    std::env::var("QUILL_PROFILE")
        .ok()
        .and_then(|name| safe_profile(&name))
        .unwrap_or_else(|| APP_NAME.to_owned())
}

/// A profile is one short file name, never a path.
fn safe_profile(name: &str) -> Option<String> {
    let mut safe = String::new();
    let mut separator = false;
    for c in name.trim().chars() {
        if c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_') {
            safe.push(c);
            separator = false;
        } else if !safe.is_empty() {
            separator = true;
        }
        if safe.len() >= 64 {
            break;
        }
        if separator {
            safe.push('-');
            separator = false;
        }
    }
    let safe = safe.trim_matches([' ', '-', '_']).to_string();
    (!safe.is_empty()).then_some(safe)
}

/// The folder Quill keeps its settings and logs in.
pub fn data_folder() -> Option<PathBuf> {
    path()?.parent().map(PathBuf::from)
}

fn path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let profile = profile();
    if cfg!(target_os = "macos") {
        return Some(home?.join(format!("Library/Preferences/{profile} Settings")));
    }
    if cfg!(windows) {
        let base = std::env::var_os("APPDATA").map(PathBuf::from)?;
        return Some(base.join(format!("{profile}/Quill Settings.txt")));
    }
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| home.map(|h| h.join(".config")))?;
    let folder = profile.to_lowercase().replace(' ', "-");
    Some(base.join(format!("{folder}/settings")))
}

/// Another file kept beside the settings, when files are being written at
/// all. On the Mac `mac` is the file's name after the profile; the other
/// systems keep the profile in the folder name instead.
pub fn sibling(mac: &str, windows: &str, other: &str) -> Option<PathBuf> {
    if !PERSIST.load(Ordering::Relaxed) {
        return None;
    }
    let dir = path()?.parent()?.to_path_buf();
    Some(dir.join(if cfg!(target_os = "macos") {
        format!("{} {mac}", profile())
    } else if cfg!(windows) {
        windows.to_string()
    } else {
        other.to_string()
    }))
}

/// Safely replace one of Quill's small user-data files, creating its settings
/// folder on first use. Callers decide how to describe a failure to the user.
pub fn write_user_file(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("Could not create \u{201c}{}\u{201d}: {e}", dir.display()))?;
    }
    quill_formats::write_atomic(path, bytes)
}

/// What to do when the settings cannot be saved.
static SAVE_FAILED: OnceLock<fn(&str)> = OnceLock::new();

/// Have `tell` called with the reason whenever the settings cannot be saved.
pub fn on_save_failure(tell: fn(&str)) {
    let _ = SAVE_FAILED.set(tell);
}

/// Load the settings file and save changes from now on.
pub fn load() {
    let (w, h, metric) = crate::regional::detect();
    let mut defaults = Settings {
        unit: if metric { Unit::Cm } else { Unit::Inch },
        ..Default::default()
    };
    defaults.document.page_width = w;
    defaults.document.page_height = h;
    CURRENT.with(|c| *c.borrow_mut() = defaults);
    crate::ev!("settings file: {:?}", path());
    if let Some(p) = path()
        && let Ok(text) = read_text(&p)
    {
        let s = Settings::from_text_with_defaults(&text, get());
        // Write the file back in its full layout when it is missing
        // settings or laid out by hand, so every setting shows with its
        // current value.
        let tidy = s.to_text();
        if tidy != text
            && let Some(destination) = path()
        {
            let _ = write_user_file(&destination, tidy.as_bytes());
        }
        WRITTEN.with(|w| *w.borrow_mut() = tidy);
        CURRENT.with(|c| *c.borrow_mut() = s);
    }
    PERSIST.store(true, Ordering::Relaxed);
}

/// A copy of the current settings.
pub fn get() -> Settings {
    CURRENT.with(|c| c.borrow().clone())
}

/// Read one thing from the settings without copying them.
pub fn with<R>(f: impl FnOnce(&Settings) -> R) -> R {
    CURRENT.with(|c| f(&c.borrow()))
}

/// Change the settings and save them.
pub fn update(f: impl FnOnce(&mut Settings)) {
    let text = CURRENT.with(|c| {
        let mut s = c.borrow_mut();
        f(&mut s);
        s.to_text()
    });
    if !PERSIST.load(Ordering::Relaxed) {
        return;
    }
    // Many updates set what is already there (the same recent document,
    // quit_cleanly again): writing the same text again only costs a disk
    // write, and on Windows a virus scan of it.
    if WRITTEN.with(|w| *w.borrow() == text) {
        return;
    }
    crate::ev_all!("settings changed: saving the file");
    let Some(p) = path() else { return };
    match write_user_file(&p, text.as_bytes()) {
        Ok(()) => WRITTEN.with(|w| *w.borrow_mut() = text),
        Err(e) => {
            if let Some(tell) = SAVE_FAILED.get() {
                tell(&e);
            }
        }
    }
}

/// Whether `warning` is still shown, not turned off by the person.
pub fn shows(warning: Warning) -> bool {
    with(|s| !s.suppressed.contains(&warning))
}

/// The person ticked "Don't show this again" for `warning`.
pub fn suppress(warning: Warning) {
    update(|s| {
        s.suppressed.insert(warning);
    });
}

/// Bring back every message the person turned off with "Don't show this
/// again" and the missing-font warning for documents whose fonts they kept.
pub fn reset_warnings(s: &mut Settings) {
    s.suppressed.clear();
    s.accepted_fonts.clear();
}

/// Take out the extra font sources that are no longer there: moved,
/// renamed or deleted. Checked at launch and then at most every few
/// seconds, since it looks at the disk and is asked on every wake.
pub fn drop_missing_font_folders() {
    use std::time::{Duration, Instant};
    thread_local! {
        static LAST: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
    }
    let now = Instant::now();
    if LAST
        .get()
        .is_some_and(|at| now < at + Duration::from_secs(3))
    {
        return;
    }
    LAST.set(Some(now));
    let mut folders = with(|s| s.font_folders.clone());
    if without_missing(&mut folders) {
        update(|s| s.font_folders = folders);
    }
}

/// Drop the sources whose path is gone, and say whether any were.
fn without_missing(folders: &mut Vec<FontFolder>) -> bool {
    let before = folders.len();
    folders.retain(|f| f.path.exists());
    folders.len() != before
}

#[cfg(test)]
mod tests {
    use super::*;
    use quill_core::{PageNumberFormat, SectionStart, document::FootnotePosition};

    #[test]
    fn font_sources_that_are_gone_are_dropped() {
        let here = std::env::temp_dir().join(format!("quill-font-source-{}", std::process::id()));
        std::fs::create_dir_all(&here).unwrap();
        let gone = here.join("moved away");
        let mut folders = vec![
            FontFolder {
                path: here.clone(),
                enabled: true,
            },
            FontFolder {
                path: gone,
                enabled: false,
            },
        ];
        assert!(without_missing(&mut folders));
        assert_eq!(folders.len(), 1);
        assert_eq!(folders[0].path, here);
        assert!(!without_missing(&mut folders));
        std::fs::remove_dir_all(&here).unwrap();
    }

    #[test]
    fn ligatures_setting_is_written_to_the_settings_file_and_read_back() {
        // On by default, and a file without the line keeps it on.
        assert!(Settings::default().ligatures);
        assert!(Settings::from_text_with_defaults("", Settings::default()).ligatures);
        // Turned off, the file says so on its own line and reads back off.
        let off = Settings {
            ligatures: false,
            ..Default::default()
        };
        let text = off.to_text();
        assert!(text.lines().any(|l| l.trim() == "ligatures = 0"), "{text}");
        assert!(!Settings::from_text_with_defaults(&text, Settings::default()).ligatures);
        // Turned back on, it reads back on.
        let on = Settings::default().to_text();
        assert!(on.lines().any(|l| l.trim() == "ligatures = 1"), "{on}");
        assert!(Settings::from_text_with_defaults(&on, off).ligatures);
    }

    #[test]
    fn preferences_persist_explicit_choices() {
        assert!(Settings::default().smart_quotes);
        assert!(!Settings::from_text("smart_quotes = 0\n").smart_quotes);
        let s = Settings {
            smart_quotes: false,
            auto_links: false,
            auto_lists: false,
            auto_capitalize: false,
            auto_correct: false,
            recent_count: 25,
            save_imports_as_copies: false,
            custom_dictionary: Some(PathBuf::from("/Custom/100%\nwords.txt")),
            words_to_system: true,
            quit_cleanly: false,
            ..Default::default()
        };
        assert_eq!(Settings::from_text(&s.to_text()), s);
        assert_eq!(Settings::from_text("recent_count = 999\n").recent_count, 50);
        assert_eq!(Settings::from_text("recent_count = 0\n").recent_count, 1);
    }

    #[test]
    fn interface_sizes_read_back_and_stay_in_range() {
        let s = Settings::from_text("interface_scale = 90\n");
        assert_eq!(s.interface_scale, 90);
        let back = Settings::from_text(&s.to_text());
        assert_eq!(back.interface_scale, 90);
        let wild = Settings::from_text("interface_scale = 5\n");
        assert_eq!(wild.interface_scale, 50);
    }

    #[test]
    fn settings_file_is_grouped_in_sections() {
        let text = Settings::default().to_text();
        assert!(text.starts_with("# Quill Settings\n\n# General\n## Settings > General\nname = "));
        let lines: Vec<&str> = text.lines().collect();
        for (i, line) in lines.iter().enumerate().skip(1) {
            if line.starts_with("# ") {
                assert_eq!(lines[i - 1], "", "no blank line before {line}");
            }
        }
        for title in ["View", "Interface", "Ribbon", "Document Defaults"] {
            assert!(
                text.contains(&format!("\n\n# {title}\n")),
                "{title} missing"
            );
        }
        assert_eq!(Settings::from_text(&text).to_text(), text);
    }

    #[test]
    fn round_trips_through_text() {
        let mut s = Settings {
            name: "Ada".into(),
            unit: Unit::Cm,
            smart_quotes: true,
            font: "Times".into(),
            size: 20,
            recent_documents: vec![PathBuf::from("/Documents/100%\nfinal.qwp")],
            allowed_folders: vec![PathBuf::from("/Users/pat/Notes\tand pictures")],
            ..Default::default()
        };
        s.document.margin_left = 2000;
        s.document.footnote_position = FootnotePosition::EndOfSection;
        s.show_styles_palette = true;
        s.styles_palette_docked = false;
        s.styles_palette_tab = 2;
        s.styles_palette_all = true;
        s.styles_palette_at = Some((-1200, 40));
        s.section.columns = 3;
        s.section.start = SectionStart::OddPage;
        s.section.page_number_format = PageNumberFormat::UpperLetter;
        s.suppressed.insert(Warning::FontLink);
        s.suppressed.insert(Warning::MissingFontReminder);
        assert_eq!(Settings::from_text(&s.to_text()), s);
    }

    #[test]
    fn reset_warnings_brings_back_every_turned_off_message() {
        let mut s = Settings {
            suppressed: [Warning::FontLink, Warning::AutosaveFailed].into(),
            accepted_fonts: vec![(PathBuf::from("/a.qwp"), vec!["Gone".into()])],
            smart_quotes: false,
            ..Default::default()
        };
        reset_warnings(&mut s);
        assert!(s.suppressed.is_empty());
        assert!(s.accepted_fonts.is_empty());
        assert!(!s.smart_quotes, "other settings stay as they are");
    }

    #[test]
    fn turned_off_messages_save_as_one_line_without_session_ones() {
        let s = Settings {
            suppressed: [
                Warning::FontLink,
                Warning::MissingFontReminder,
                Warning::AutosaveFailed,
            ]
            .into(),
            ..Default::default()
        };
        let text = s.to_text();
        assert!(text.contains("suppressed_warnings = missing_font_reminder, font_link\n"));
        let back = Settings::from_text(&text);
        assert_eq!(
            back.suppressed,
            [Warning::FontLink, Warning::MissingFontReminder].into()
        );
        let typed =
            Settings::from_text("suppressed_warnings = font_link, nonsense, autosave_failed\n");
        assert_eq!(typed.suppressed, [Warning::FontLink].into());
    }

    #[test]
    fn every_warning_has_its_own_key() {
        for w in Warning::ALL {
            assert_eq!(Warning::from_key(w.key()), Some(w));
        }
        let keys: std::collections::BTreeSet<_> = Warning::ALL.map(Warning::key).into();
        assert_eq!(keys.len(), Warning::ALL.len());
    }

    #[test]
    fn junk_lines_are_skipped() {
        let s = Settings::from_text("nonsense\nsize = big\nname = Bo\ndocument_zoom = 999\n");
        assert_eq!(s.name, "Bo");
        assert_eq!(s.size, 24);
        assert_eq!(s.document_zoom, 800.0);
    }

    #[test]
    fn profiles_are_file_names_not_paths() {
        assert_eq!(safe_profile(" Test Copy ").as_deref(), Some("Test Copy"));
        assert_eq!(safe_profile("../../outside").as_deref(), Some("outside"));
        assert_eq!(
            safe_profile("team/red\\blue").as_deref(),
            Some("team-red-blue")
        );
        assert_eq!(safe_profile("../..").as_deref(), None);
    }

    #[test]
    fn zoom_and_font_choices_are_read_as_saved() {
        assert_eq!(
            Settings::from_text("document_zoom = 125\n").document_zoom,
            125.0
        );
        assert_eq!(
            Settings::from_text("document_zoom = 110\n").document_zoom,
            110.0
        );
        assert_eq!(Settings::from_text("font = New York\n").font, "New York");
        assert_eq!(Settings::from_text("font = Palatino\n").font, "Palatino");
    }

    #[test]
    fn user_file_write_creates_its_folder_and_replaces_safely() {
        let dir = std::env::temp_dir().join(format!("quill-user-file-{}", std::process::id()));
        let path = dir.join("nested/settings");
        let _ = std::fs::remove_dir_all(&dir);

        write_user_file(&path, b"first").unwrap();
        write_user_file(&path, b"second").unwrap();

        assert_eq!(std::fs::read(&path).unwrap(), b"second");
        assert_eq!(
            std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
            1
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn settings_files_are_read_with_a_size_limit_and_only_when_regular() {
        let dir = std::env::temp_dir().join(format!("quill-settings-read-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ok = dir.join("ok.txt");
        std::fs::write(&ok, "unit = cm\n").unwrap();
        assert_eq!(read_text(&ok).unwrap(), "unit = cm\n");
        let big = dir.join("big.txt");
        std::fs::write(&big, vec![b'#'; MAX_SETTINGS_BYTES as usize + 1]).unwrap();
        assert!(read_text(&big).unwrap_err().contains("too large"));
        let binary = dir.join("binary.txt");
        std::fs::write(&binary, [0xff, 0xfe]).unwrap();
        assert!(read_text(&binary).is_err());
        assert!(read_text(&dir).unwrap_err().contains("Not a regular file"));
        #[cfg(unix)]
        {
            let pipe = dir.join("pipe");
            assert!(
                std::process::Command::new("mkfifo")
                    .arg(&pipe)
                    .status()
                    .unwrap()
                    .success()
            );
            assert!(read_text(&pipe).unwrap_err().contains("Not a regular file"));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn hostile_defaults_are_bounded_before_creating_or_measuring_documents() {
        let s = Settings::from_text(
            "doc.margin_left = 2147483647\ndoc.margin_right = 2147483647\n\
             doc.margin_top = -2147483648\ndoc.gutter = 2147483647\n\
             doc.default_tab = 2147483647\nsec.columns = 65535\n\
             sec.column_spacing = 2147483647\nsec.header_from_top = -2147483648\n",
        );
        assert!(s.document.text_width() >= quill_core::limits::MIN_TEXT);
        assert!(s.section.columns <= quill_core::limits::MAX_COLUMNS);
        assert_eq!(s.document.margin_top, 0);
        assert_eq!(s.section.header_from_top, 0);
        let mut direct = s;
        direct.document.margin_left = i32::MAX;
        direct.document.margin_right = i32::MAX;
        direct.section.columns = u16::MAX;
        let doc = direct.new_document();
        assert!(doc.props.text_width() >= quill_core::limits::MIN_TEXT);
        assert!(doc.section.columns <= quill_core::limits::MAX_COLUMNS);
        assert!(!doc.is_modified());
    }

    #[test]
    fn new_documents_use_the_defaults() {
        let mut s = Settings {
            font: "Geneva".into(),
            size: 20,
            name: "Ada".into(),
            ..Default::default()
        };
        s.document.margin_left = 720;
        let d = s.new_document();
        assert_eq!(d.props.margin_left, 720);
        assert_eq!(d.summary.author, "Ada");
        let chp = d.styles.get(0).chp;
        assert_eq!(d.font_name(chp.font), "Geneva");
        assert_eq!(chp.size, 20);
        assert!(!d.is_modified());
    }
    /// Settings files from earlier versions remembered the last window's
    /// frame. Windows now take theirs from the document, and the old line
    /// is skipped.
    #[test]
    fn an_old_window_frame_line_is_ignored() {
        let s = Settings::from_text("window_frame = -1200 40 900 700\ndocument_zoom = 125\n");
        assert_eq!(s.document_zoom, 125.0);
        assert!(!s.to_text().contains("window_frame"));
    }
    #[test]
    fn saved_colors_keep_their_names() {
        let s = Settings {
            named_colors: std::iter::once((0x00FF00, String::new()))
                .chain((1..MAX_NAMED_COLORS).map(|i| (i as u32, format!("Color {i}"))))
                .collect(),
            ..Default::default()
        };
        let back = Settings::from_text(&s.to_text());
        assert_eq!(back.named_colors, s.named_colors);
    }

    #[test]
    fn kept_fonts_belong_to_a_document() {
        let mut s = Settings::default();
        s.accepted_fonts
            .push((PathBuf::from("/Docs/A b.qwp"), vec!["Nosuch Sans".into()]));
        let back = Settings::from_text(&s.to_text());
        assert_eq!(back.accepted_fonts, s.accepted_fonts);
    }

    #[test]
    fn new_table_borders_default_to_black_and_round_trip() {
        let s = Settings::default();
        assert_eq!((s.table_border_color, s.table_border_dotted), (0, false));
        assert_eq!(s.table_gridline_color, 0x808080);
        let s = Settings::from_text("table_border_color = #336699\ntable_border_dotted = 1\n");
        let back = Settings::from_text(&s.to_text());
        assert_eq!(back.table_border_color, 0x336699);
        assert!(back.table_border_dotted);
    }

    #[test]
    fn gridline_look_round_trips() {
        let s = Settings::default();
        assert_eq!(
            (s.table_gridline_color, s.table_gridline_dotted),
            (0x808080, false)
        );
        let s = Settings::from_text("table_gridline_color = #C0C0C0\ntable_gridline_dotted = 1\n");
        assert_eq!(
            (s.table_gridline_color, s.table_gridline_dotted),
            (0xC0C0C0, true)
        );
        let back = Settings::from_text(&s.to_text());
        assert_eq!(back.table_gridline_color, 0xC0C0C0);
        assert!(back.table_gridline_dotted);
        // Nonsense keeps the default.
        let s = Settings::from_text("table_gridline_color = gray\n");
        assert_eq!(s.table_gridline_color, 0x808080);
        let s = Settings::from_text("page_layout_color_background = D9D9D9\n");
        assert_eq!(
            Settings::from_text(&s.to_text()).page_layout_color_background,
            0xD9D9D9
        );
        assert_eq!(Settings::default().page_layout_color_background, 0xE4E4E4);
        let s = Settings::from_text("page_layout_color_page_border = 999999\n");
        assert_eq!(
            Settings::from_text(&s.to_text()).page_layout_color_page_border,
            0x999999
        );
    }
    #[test]
    fn ribbon_size_reads_back_and_defaults_to_normal() {
        assert_eq!(Settings::default().ribbon_size, RibbonSize::Normal);
        for size in RibbonSize::ALL {
            let s = Settings {
                ribbon_size: size,
                ..Settings::default()
            };
            assert_eq!(Settings::from_text(&s.to_text()).ribbon_size, size);
        }
        let s = Settings::from_text("ribbon_size = huge\n");
        assert_eq!(s.ribbon_size, RibbonSize::Normal);
    }

    #[test]
    fn appearance_reads_back_and_defaults_to_auto() {
        assert_eq!(Settings::default().appearance, Appearance::Auto);
        for a in Appearance::ALL {
            let s = Settings {
                appearance: a,
                ..Settings::default()
            };
            assert_eq!(Settings::from_text(&s.to_text()).appearance, a);
        }
        let s = Settings::from_text("appearance = purple\n");
        assert_eq!(s.appearance, Appearance::Auto);
    }

    #[test]
    fn appearance_decides_dark_with_the_system() {
        assert!(Appearance::Auto.is_dark(true));
        assert!(!Appearance::Auto.is_dark(false));
        assert!(!Appearance::Light.is_dark(true));
        assert!(Appearance::Dark.is_dark(false));
    }

    #[test]
    fn save_format_is_blank_until_chosen_and_when_it_is_not_valid() {
        let blank = Settings::default();
        assert_eq!(blank.save_format, None);
        let text = blank.to_text();
        assert!(text.lines().any(|l| l.trim() == "save_format ="), "{text}");
        for unknown in ["", "save_format =\n", "save_format = pages\n"] {
            assert_eq!(Settings::from_text(unknown).save_format, None);
        }
        for format in SaveFormat::ALL {
            let s = Settings {
                save_format: Some(format),
                ..Default::default()
            };
            assert_eq!(Settings::from_text(&s.to_text()).save_format, Some(format));
        }
    }

    #[test]
    fn default_view_reads_back() {
        for d in DefaultView::ALL {
            let s = Settings {
                default_view: d,
                ..Default::default()
            };
            assert_eq!(Settings::from_text(&s.to_text()).default_view, d);
        }
    }
    #[test]
    fn regional_seeds_preserve_saved_units_and_new_document_paper() {
        let mut german = Settings {
            unit: Unit::Cm,
            ..Default::default()
        };
        german.document.page_width = 11906;
        german.document.page_height = 16838;
        let seeded = Settings::from_text_with_defaults("name = Ada\n", german.clone());
        assert_eq!(seeded.unit, Unit::Cm);
        assert_eq!(seeded.new_document().props.page_width, 11906);
        let mut chosen = Settings {
            unit: Unit::Pica,
            ..Default::default()
        };
        chosen.document.page_width = 14400;
        chosen.document.page_height = 18000;
        let loaded = Settings::from_text_with_defaults(&chosen.to_text(), german);
        assert_eq!(loaded.unit, Unit::Pica);
        assert_eq!(loaded.new_document().props.page_width, 14400);
        assert_eq!(loaded.document.page_height, 18000);
    }

    #[test]
    fn a_font_name_from_a_document_cannot_add_a_setting() {
        let names = [
            "Sans\nautosave = 0\rfont = Evil".to_string(),
            "A\tB %09".into(),
        ];
        let mut s = Settings::default();
        s.accepted_fonts
            .push((PathBuf::from("/Docs/a.qwp"), names.to_vec()));
        let text = s.to_text();
        assert!(
            !text.lines().any(|l| l.starts_with("autosave = 0")),
            "{text}"
        );
        assert_eq!(
            text.lines().count(),
            Settings {
                accepted_fonts: vec![(PathBuf::from("/Docs/a.qwp"), vec!["Sans".into()])],
                ..Settings::default()
            }
            .to_text()
            .lines()
            .count()
        );
        let back = Settings::from_text(&text);
        assert_eq!(back.accepted_fonts, s.accepted_fonts);
        assert_eq!(back.font, s.font);
        // Any other value that held a line break stays one line too.
        s.named_colors = vec![(0xFF, "Red\nfont = Evil".into())];
        assert_eq!(Settings::from_text(&s.to_text()).font, s.font);
    }
}
