//! The original's menus as Quill builds them. Items for features that have not
//! been built yet are shown disabled, so the menus already have the
//! original's shape and fill in milestone by milestone.

use crate::bars::Hit as BarHit;
use crate::build_info::{APP_NAME, app_text};
use crate::commands::{Cmd, shortcut_label};
use crate::docview::DocView;
use crate::menu::{Item, ItemStyle, Menu};
use quill_core::{StoryId, Underline};
use quill_layout::FontFamilyInfo;
use std::path::PathBuf;

pub(crate) const ZOOM_FILL_HORIZONTAL: u8 = 6;
pub(crate) const ZOOM_FILL_VERTICAL: u8 = 7;

/// What choosing a menu item does.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    None,
    /// Toolbar zoom preset, custom entry or current-page fit.
    Zoom(u8),
    /// A formatting or paragraph toolbar control chosen from overflow.
    Bar(BarHit),
    Cmd(Cmd),
    FontVariant(String, bool, bool),
    /// Font size in half-points.
    Size(u16),
    /// Text color, from the formatting toolbar's Color pop-up.
    Style(u16),
    /// The style pop-up's No Style: back to Normal, with no character styles.
    NoStyle,
    /// The style pop-up's Clear Formatting: the paragraphs go back to plain Normal.
    ClearFormatting,
    CharacterStyle(u16),
    /// Open a header or footer in the pane.
    Pane(quill_core::StoryId),
    ToggleFormattingToolbar,
    ToggleParagraphToolbar,
    ToggleToolbar,
    ToggleRuler,
    /// Show or hide the Style Sheets palette.
    ToggleStylesPalette,
    /// Edit the toolbar where it is, with a palette of controls under it.
    EditToolbar,
    /// Take the control at this place in this row off the toolbar.
    RemoveToolbarItem(u8, u8),
    ToggleMissingFonts,
    /// View > Hidden Text: show hidden text on screen and print it.
    ToggleHidden,
    ToggleFullScreen,
    About,
    CheckForUpdates,
    Licenses,
    #[cfg(target_os = "macos")]
    ReadAloud,
    #[cfg(target_os = "macos")]
    StopReading,
    #[cfg(target_os = "macos")]
    SizeWindow,
    #[cfg(target_os = "macos")]
    MoveWindow,
    /// Open an entry from File > Open Recent.
    Recent(usize),
    /// Take one entry out of the recent list (Open Recent > Remove from List).
    RemoveRecent(usize),
    ClearRecent,
    /// Bring the n-th window to the front.
    Window(usize),
    /// Line up the selected cells' text: an index into CELL_ALIGNMENTS.
    CellAlign(usize),
}

/// Installed language and math coverage families with many separate names.
fn coverage_group(name: &str) -> Option<&'static str> {
    if name == "Noto Sans" || name.starts_with("Noto Sans ") || name.starts_with("NotoSans") {
        Some("Noto Sans")
    } else if name.starts_with("STIX") {
        Some("STIX")
    } else {
        None
    }
}

fn grouped_fonts(
    b: &mut Builder,
    families: &[FontFamilyInfo],
    current: &str,
    chp: quill_core::CharProps,
) -> Vec<Item> {
    let mut items = Vec::new();
    let mut emitted = Vec::new();
    for family in families {
        let Some(group) = coverage_group(&family.name) else {
            items.push(font_item(b, family, current, chp));
            continue;
        };
        if emitted.contains(&group) {
            continue;
        }
        emitted.push(group);
        let mut children = Vec::new();
        for family in families
            .iter()
            .filter(|f| coverage_group(&f.name) == Some(group))
        {
            // Keep one submenu level for the portable font popup too.
            let item = font_item(b, family, current, chp);
            if let Some(styles) = item.submenu {
                children.extend(styles.items.into_iter().map(|mut item| {
                    item.label = format!("{} - {}", family.name, item.label);
                    item
                }));
            } else {
                children.push(item);
            }
        }
        let selected = families
            .iter()
            .any(|f| coverage_group(&f.name) == Some(group) && f.has_font(current));
        items.push(b.item(group, Action::None).checked(selected).submenu(Menu {
            title: group.into(),
            items: children,
        }));
    }
    items
}

pub struct MenuContext<'a> {
    pub view: &'a DocView,
    /// The main text's view, which is `view` unless a pane has the
    /// keyboard. The View menu's checkmarks show its view.
    pub main: &'a DocView,
    pub font_families: &'a [FontFamilyInfo],
    pub show_formatting_toolbar: bool,
    pub show_paragraph_toolbar: bool,
    pub show_ruler: bool,
    pub full_screen: bool,
    pub recent: &'a [PathBuf],
    /// Window titles, and which one is this window.
    pub windows: &'a [(String, bool)],
}

struct Builder {
    actions: Vec<Action>,
}

impl Builder {
    fn item(&mut self, label: impl Into<String>, action: Action) -> Item {
        self.actions.push(action);
        Item::new(label, (self.actions.len() - 1) as u32)
    }

    fn cmd(&mut self, label: &str, cmd: Cmd) -> Item {
        self.item(label, Action::Cmd(cmd)).key(shortcut_label(cmd))
    }

    /// Bring another menu's actions into this builder and rewrite its item
    /// ids. Overflow uses this to embed the ordinary Font, Size and Style
    /// pop-ups without maintaining second copies of those menus.
    fn absorb(&mut self, mut menu: Menu, actions: &[Action]) -> Menu {
        fn remap(items: &mut [Item], actions: &[Action], into: &mut Vec<Action>) {
            for item in items {
                if !item.separator {
                    let action = actions
                        .get(item.id as usize)
                        .cloned()
                        .unwrap_or(Action::None);
                    into.push(action);
                    item.id = (into.len() - 1) as u32;
                }
                if let Some(submenu) = &mut item.submenu {
                    remap(&mut submenu.items, actions, into);
                }
            }
        }
        remap(&mut menu.items, actions, &mut self.actions);
        menu
    }
}

fn font_item(
    b: &mut Builder,
    family: &FontFamilyInfo,
    current: &str,
    chp: quill_core::CharProps,
) -> Item {
    // The text's font is this family, or one of its faces ("Avenir Light").
    let selected = family.has_font(current);
    let face = family.face_of(current, chp.bold, chp.italic);
    let mut item = b
        .item(
            family.name.clone(),
            Action::FontVariant(family.name.clone(), false, false),
        )
        .checked(selected);
    // A symbol font's name, or one in letters the font lacks, would come
    // out as pictures or boxes: it is shown in ordinary text.
    if family.draws_name {
        item = item.font(family.name.clone());
    }
    // Each of the family's faces by its own name, drawn in that face.
    if family.faces.len() > 1 {
        let items = family
            .faces
            .iter()
            .enumerate()
            .map(|(k, f)| {
                let item = b
                    .item(
                        f.label.clone(),
                        Action::FontVariant(f.font.clone(), f.bold, f.italic),
                    )
                    .checked(face == Some(k));
                if !family.draws_name {
                    item
                } else if f.postscript.is_empty() {
                    item.font(family.name.clone()).style(ItemStyle {
                        bold: f.bold,
                        italic: f.italic,
                        ..Default::default()
                    })
                } else {
                    item.font(f.postscript.clone())
                }
            })
            .collect();
        item = item.submenu(Menu {
            title: family.name.clone(),
            items,
        });
    }
    item
}

/// The menu bar's menus and the action for each item id.
pub fn build(cx: &MenuContext) -> (Vec<Menu>, Vec<Action>) {
    let (mut menus, actions) = build_menus(cx);
    let b = Builder { actions };
    if cx.view.in_markdown_source() {
        for menu in &mut menus {
            disable_formatting(&mut menu.items, &b.actions);
        }
    }
    (menus, b.actions)
}

/// Grey out every item that would change formatting, submenus included,
/// for Markdown source, which takes none.
fn disable_formatting(items: &mut [Item], actions: &[Action]) {
    for it in items {
        if actions
            .get(it.id as usize)
            .is_some_and(Action::changes_format)
        {
            it.enabled = false;
        }
        if let Some(sub) = &mut it.submenu {
            disable_formatting(&mut sub.items, actions);
        }
    }
}

impl Action {
    /// Whether choosing this changes the document's formatting.
    pub fn changes_format(&self) -> bool {
        match self {
            Action::Cmd(c) => c.changes_format(),
            Action::Bar(_) => true,
            Action::FontVariant(..)
            | Action::Size(_)
            | Action::Style(_)
            | Action::NoStyle
            | Action::ClearFormatting
            | Action::CharacterStyle(_)
            | Action::CellAlign(_) => true,
            _ => false,
        }
    }
}

/// The original's own menus.
fn build_menus(cx: &MenuContext) -> (Vec<Menu>, Vec<Action>) {
    let mut b = Builder {
        actions: vec![Action::None],
    };
    // Each item's action id is its place in `b.actions`, so the menus are
    // built in this order whatever order they are shown in.
    let mac = cfg!(target_os = "macos");
    let app = app_menu(&mut b, mac);
    let file = file_menu(&mut b, cx, mac);
    let edit = edit_menu(&mut b, cx.view);
    let view = view_menu(&mut b, cx);
    let insert = insert_menu(&mut b, cx.view);
    let format = format_menu(&mut b, cx.view);
    let chp = cx.view.current_chp();
    let font_name = cx.view.doc.font_name(chp.font).to_string();
    let font = Menu {
        title: "Font".into(),
        items: grouped_fonts(&mut b, cx.font_families, &font_name, chp),
    };
    let tools = tools_menu(&mut b, cx.view);
    let window = window_menu(&mut b, cx);

    let mut menus = vec![file, edit, view, insert, format, font, tools, window];
    if mac {
        menus.insert(0, app);
    } else {
        menus.push(app);
    }
    (menus, b.actions)
}

/// The application menu: About and Licenses, and on the Mac Settings and
/// Quit. Elsewhere it is the Help menu.
fn app_menu(b: &mut Builder, mac: bool) -> Menu {
    let sep = Item::separator;
    let mut app_items = vec![
        b.item(app_text!("About ", "…"), Action::About),
        // (The Mac's menu bar leaves out an item titled just "Licenses…".)
        b.item(app_text!("", " Licenses…"), Action::Licenses),
    ];
    app_items.push(b.item("Check for Updates…", Action::CheckForUpdates));
    if mac {
        // Mac apps keep their settings here too, under ⌘,.
        app_items.push(sep());
        app_items.push(b.cmd("Settings…", Cmd::Preferences).key("⌘,"));
        app_items.push(b.cmd(app_text!("Quit ", ""), Cmd::Quit));
    }
    Menu {
        title: if mac { APP_NAME } else { "Help" }.into(),
        items: app_items,
    }
}

/// File, with Open Recent when it is turned on, and Settings and Quit
/// when they are not in the application menu.
fn file_menu(b: &mut Builder, cx: &MenuContext, mac: bool) -> Menu {
    let sep = Item::separator;
    let mut file_items = vec![b.cmd("New", Cmd::New), b.cmd("Open…", Cmd::Open)];
    if crate::settings::with(|settings| settings.recent_files) {
        file_items.push(open_recent(b, cx));
    }
    file_items.extend([
        b.cmd("Close", Cmd::Close),
        b.cmd("Save", Cmd::Save),
        b.cmd("Save As…", Cmd::SaveAs),
        b.cmd("Summary Info…", Cmd::SummaryInfo),
        sep(),
        b.cmd("Document Setup…", Cmd::DocumentDialog),
        sep(),
        b.cmd("Page Setup…", Cmd::PageSetup),
        b.cmd("Print…", Cmd::Print),
        b.cmd("Save as PDF…", Cmd::SavePdf),
        b.cmd("Print Merge…", Cmd::PrintMerge),
    ]);
    let file = Menu {
        title: "File".into(),
        items: file_items,
    };
    let mut file = file;
    if !mac {
        file.items.push(sep());
        file.items.push(b.cmd("Settings…", Cmd::Preferences));
        file.items.push(sep());
        file.items.push(b.cmd("Quit", Cmd::Quit));
    }
    file
}

/// Open Recent: the recent documents, and a submenu to take one off
/// the list.
fn open_recent(b: &mut Builder, cx: &MenuContext) -> Item {
    let sep = Item::separator;
    let shown = crate::settings::with(|s| s.recent_count.clamp(1, 50));
    let name_of = |path: &std::path::Path| {
        path.file_name().map_or_else(
            || path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        )
    };
    let mut items: Vec<Item> = cx
        .recent
        .iter()
        .take(shown)
        .enumerate()
        .map(|(index, path)| b.item(name_of(path), Action::Recent(index)))
        .collect();
    if items.is_empty() {
        items.push(b.item("No Recent Documents", Action::None).enabled(false));
    }
    items.push(sep());
    // Quill remembers more documents than the menu shows. Taking one out
    // here lets the next one in line move up into view.
    let removals: Vec<Item> = cx
        .recent
        .iter()
        .take(shown)
        .enumerate()
        .map(|(index, path)| b.item(name_of(path), Action::RemoveRecent(index)))
        .collect();
    items.push(
        b.item("Remove from List", Action::None)
            .enabled(!removals.is_empty())
            .submenu(Menu {
                title: "Remove from List".into(),
                items: removals,
            }),
    );
    items.push(
        b.item("Clear Menu", Action::ClearRecent)
            .enabled(!cx.recent.is_empty()),
    );
    b.item("Open Recent", Action::None).submenu(Menu {
        title: "Open Recent".into(),
        items,
    })
}

/// Edit: undo, the clipboard, finding and links.
fn edit_menu(b: &mut Builder, v: &DocView) -> Menu {
    let sep = Item::separator;
    let has_sel = !v.sel.is_empty();
    let undo = v.undo_label();
    let can_undo = v.can_undo();
    let redo = v.redo_label();
    let repeat = v.repeat_label();
    let can_repeat = !repeat.starts_with("Can't");
    Menu {
        title: "Edit".into(),
        items: vec![
            b.cmd(&undo, Cmd::Undo).enabled(can_undo),
            b.cmd(&redo, Cmd::Redo).enabled(v.can_redo()),
            b.cmd(&repeat, Cmd::Repeat).enabled(can_repeat),
            sep(),
            b.cmd("Cut", Cmd::Cut).enabled(has_sel),
            b.cmd("Copy", Cmd::Copy).enabled(has_sel),
            b.cmd("Paste", Cmd::Paste),
            b.cmd("Paste as Text", Cmd::PasteText),
            b.cmd("Clear", Cmd::Clear).enabled(has_sel),
            b.cmd("Select All", Cmd::SelectAll),
            sep(),
            b.cmd("Find…", Cmd::Find),
            b.cmd("Find Again", Cmd::FindAgain),
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            b.cmd("Find Previous", Cmd::FindPrevious),
            b.cmd("Replace…", Cmd::Replace),
            b.item("Missing Fonts", Action::None).submenu(Menu {
                title: "Missing Fonts".into(),
                items: vec![
                    b.item("Highlight Missing Fonts", Action::ToggleMissingFonts)
                        .checked(crate::settings::with(|s| s.highlight_missing_fonts)),
                    b.cmd("Replace Missing Fonts…", Cmd::ReplaceFonts),
                ],
            }),
            b.item("Advanced", Action::None).submenu(Menu {
                title: "Advanced".into(),
                items: vec![
                    b.cmd("Grep…", Cmd::Grep),
                    b.cmd("Regex Search…", Cmd::RegexSearch),
                    b.cmd("Sed…", Cmd::Sed),
                ],
            }),
            b.cmd("Go To…", Cmd::GoTo),
            b.cmd("Hyperlink…", Cmd::Hyperlink).key("⌘⌥K"),
            b.cmd("Remove Link", Cmd::RemoveHyperlink)
                .enabled(v.has_link()),
            sep(),
            b.item("Customize Toolbar…", Action::EditToolbar),
        ],
    }
}

/// The header and footer items of the View menu: Odd and Even when they
/// differ, First when the first page has its own.
fn header_footer_items(b: &mut Builder, v: &DocView) -> Vec<Item> {
    let mut hf = Vec::new();
    let even = v.doc.props.even_odd_headers;
    let (h, f) = if even {
        ("Odd Header", "Odd Footer")
    } else {
        ("Header", "Footer")
    };
    hf.push(b.item(h, Action::Pane(StoryId::Header)));
    hf.push(b.item(f, Action::Pane(StoryId::Footer)));
    if even {
        hf.push(b.item("Even Header", Action::Pane(StoryId::EvenHeader)));
        hf.push(b.item("Even Footer", Action::Pane(StoryId::EvenFooter)));
    }
    let first_pages = v
        .doc
        .sections()
        .iter()
        .any(|r| v.doc.section_props_at(*r.start()).different_first_page);
    if first_pages {
        hf.push(b.item("First Header", Action::Pane(StoryId::FirstHeader)));
        hf.push(b.item("First Footer", Action::Pane(StoryId::FirstFooter)));
    }
    hf
}

/// View: the views, toolbars, zoom, marks and panes.
fn view_menu(b: &mut Builder, cx: &MenuContext) -> Menu {
    let sep = Item::separator;
    let v = cx.view;
    // Made first, so their actions come before the rest of the menu's.
    let hf = header_footer_items(b, v);
    let view = Menu {
        title: "View".into(),
        items: vec![
            b.cmd("Normal", Cmd::NormalView)
                .checked(!cx.main.page_view && !cx.main.outline),
            b.cmd("Outline", Cmd::OutlineView).checked(cx.main.outline),
            b.cmd("Page Layout", Cmd::PageLayoutView)
                .checked(cx.main.page_view),
            b.item(
                if cx.full_screen {
                    "Exit Full Screen"
                } else {
                    "Enter Full Screen"
                },
                Action::ToggleFullScreen,
            )
            .key(if cfg!(windows) { "" } else { "⌃⌘F" }),
            // No View > Markdown (Source and WYSIWYG) while Markdown is on
            // hold: see Format::SAVE_AS. The commands still exist.
            sep(),
            b.item(
                if crate::settings::ribbon_enabled() {
                    "Ribbon"
                } else {
                    "Standard Toolbar"
                },
                Action::ToggleToolbar,
            )
            .checked(crate::settings::with(|s| s.view_toolbar)),
            b.item("Formatting Toolbar", Action::ToggleFormattingToolbar)
                .key("⌘⌥R")
                .enabled(!crate::settings::ribbon_enabled())
                .checked(!crate::settings::ribbon_enabled() && cx.show_formatting_toolbar),
            b.item("Paragraph Toolbar", Action::ToggleParagraphToolbar)
                .enabled(!crate::settings::ribbon_enabled())
                .checked(!crate::settings::ribbon_enabled() && cx.show_paragraph_toolbar),
            b.item("Stylesheets", Action::ToggleStylesPalette)
                .checked(crate::settings::with(|s| s.show_styles_palette)),
            b.item("Ruler", Action::ToggleRuler)
                .key(if cfg!(target_os = "macos") {
                    "⌃⌘R"
                } else if cfg!(target_os = "windows") {
                    ""
                } else {
                    "⌘R"
                })
                .checked(cx.show_ruler),
            b.cmd("Print Merge Helper…", Cmd::PrintMergeHelper),
            sep(),
            b.cmd("Zoom In", Cmd::ZoomIn),
            b.cmd("Zoom Out", Cmd::ZoomOut),
            b.cmd("Zoom 100%", Cmd::Zoom100),
            b.item("Fill Vertically", Action::Zoom(ZOOM_FILL_VERTICAL)),
            b.item("Fill Horizontally", Action::Zoom(ZOOM_FILL_HORIZONTAL)),
            sep(),
            b.cmd(
                if v.show_marks { "Hide ¶" } else { "Show ¶" },
                Cmd::ShowMarks,
            ),
            b.cmd("Show Changes", Cmd::ShowChanges)
                .checked(v.show_changes),
            b.item("Hidden Text", Action::ToggleHidden)
                .checked(crate::settings::with(|s| s.show_hidden)),
            sep(),
            b.cmd("Footnotes", Cmd::ViewFootnotes).key("⌘⇧⌥S"),
            b.cmd("Comments", Cmd::ViewAnnotations),
        ],
    };
    let mut view = view;
    let at = view.items.len() - 2;
    view.items.splice(at..at, hf);
    view
}

/// Insert: breaks, notes and annotations, lists, indexes, citations and
/// objects.
fn insert_menu(b: &mut Builder, v: &DocView) -> Menu {
    let sep = Item::separator;
    Menu {
        title: "Insert".into(),
        items: vec![
            b.item("Break", Action::None).submenu(Menu {
                title: "Break".into(),
                items: vec![
                    b.cmd("Page Break", Cmd::PageBreak).key("⇧⌅"),
                    b.cmd("Column Break", Cmd::ColumnBreak).key("⌘⇧↩"),
                    sep(),
                    b.cmd("Section Break (Next Page)", Cmd::SectionBreakNextPage),
                    b.cmd("Section Break (Continuous)", Cmd::SectionBreakContinuous),
                    b.cmd("Section Break (Odd Page)", Cmd::SectionBreakOddPage),
                    b.cmd("Section Break (Even Page)", Cmd::SectionBreakEvenPage),
                ],
            }),
            b.cmd("Table…", Cmd::InsertTable),
            b.cmd("Footnote…", Cmd::InsertFootnote),
            b.item("Comments", Action::None).submenu(Menu {
                title: "Comments".into(),
                items: vec![
                    b.cmd("Add Comment", Cmd::InsertAnnotation),
                    b.cmd("Reply to Comment", Cmd::ReplyToAnnotation)
                        .enabled(v.annotation_here().is_some()),
                    b.cmd(v.resolve_comment_label(), Cmd::ResolveAnnotation)
                        .enabled(v.annotation_here().is_some()),
                    b.cmd("Delete Comment", Cmd::DeleteAnnotation)
                        .enabled(v.annotation_here().is_some()),
                ],
            }),
            sep(),
            b.cmd("Date", Cmd::InsertDate),
            b.cmd("Page Number", Cmd::InsertPageNumber),
            b.cmd("Page Count", Cmd::InsertPageCount),
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            b.cmd("Nonbreaking Space", Cmd::NonbreakingSpace),
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            b.cmd("Nonbreaking Hyphen", Cmd::NonbreakingHyphen),
            sep(),
            b.cmd("Index Entry", Cmd::IndexEntry),
            b.cmd("Index…", Cmd::InsertIndex),
            b.cmd("Table of Contents Entry", Cmd::TocEntry),
            b.cmd("Table of Contents…", Cmd::InsertToc),
            sep(),
            b.cmd("Citation…", Cmd::InsertCitation),
            b.cmd("Manage Sources…", Cmd::ManageSources),
            b.cmd("Bibliography…", Cmd::InsertBibliography),
            b.cmd("Update Bibliography", Cmd::UpdateBibliography)
                .enabled(v.can_update_bibliography()),
            b.cmd("Convert Citations to Text", Cmd::ConvertCitationsToText)
                .enabled(v.doc.has_citations()),
            sep(),
            b.cmd("Frame", Cmd::InsertFrame)
                .enabled(v.can_insert_frame()),
            b.cmd("Picture…", Cmd::InsertPicture),
            b.cmd("Drop Cap…", Cmd::DropCap),
        ],
    }
}

/// Format: character, paragraph and document formatting, and tables.
fn format_menu(b: &mut Builder, v: &DocView) -> Menu {
    let sep = Item::separator;
    let has_sel = !v.sel.is_empty();
    let chp = v.current_chp();
    let in_table = v.current_pap().in_table;
    let mut plain = chp;
    plain.clear_styles();
    Menu {
        title: "Format".into(),
        items: vec![
            b.cmd("Character…", Cmd::CharacterDialog),
            b.cmd("Paragraph…", Cmd::ParagraphDialog),
            b.cmd("Bullets and Numbering…", Cmd::BulletsAndNumbering),
            b.cmd("Stylesheets…", Cmd::StyleDialog),
            b.cmd("Columns…", Cmd::ColumnsDialog),
            b.cmd("Section…", Cmd::SectionDialog),
            b.cmd("Borders and Shading…", Cmd::BorderDialog),
            sep(),
            b.cmd("Table Properties…", Cmd::TableProperties)
                .enabled(in_table),
            b.cmd("Table Layout…", Cmd::TableLayout).enabled(in_table),
            b.cmd("Select Table", Cmd::SelectTable).enabled(in_table),
            table_insert_menu(b).enabled(in_table),
            table_delete_menu(b).enabled(in_table),
            b.cmd("Merge Cells", Cmd::MergeCells)
                .enabled(cells_to_merge(v)),
            b.cmd("Split Cell", Cmd::SplitCell).enabled(in_table),
            b.cmd("Frame…", Cmd::FrameDialog),
            b.cmd("Picture…", Cmd::PictureProperties)
                .enabled(v.selected_picture().is_some()),
            sep(),
            b.cmd("Revert To Style", Cmd::RevertToStyle),
            b.cmd("Clear Formatting", Cmd::ClearFormatting),
            sep(),
            b.cmd("Change Case…", Cmd::ChangeCase).enabled(has_sel),
        ],
    }
}

/// Tools: proofing, tracked changes, and Renumber, Sort and Calculate.
fn tools_menu(b: &mut Builder, v: &DocView) -> Menu {
    let sep = Item::separator;
    let has_sel = !v.sel.is_empty();
    Menu {
        title: "Tools".into(),
        items: vec![
            b.cmd("Spelling…", Cmd::Spelling),
            #[cfg(target_os = "macos")]
            b.cmd("Check Grammar…", Cmd::Grammar),
            #[cfg(not(target_os = "macos"))]
            b.item("Grammar…", Action::None).enabled(false),
            #[cfg(not(target_os = "macos"))]
            b.cmd("Thesaurus…", Cmd::Thesaurus),
            #[cfg(target_os = "macos")]
            b.cmd("Thesaurus (Look Up)", Cmd::Thesaurus),
            b.cmd("Hyphenation…", Cmd::Hyphenation),
            b.cmd("Word Count…", Cmd::WordCount),
            #[cfg(target_os = "macos")]
            b.item("Read Aloud", Action::ReadAloud),
            #[cfg(target_os = "macos")]
            b.item("Stop Reading", Action::StopReading),
            sep(),
            b.cmd("Track Changes", Cmd::TrackChanges)
                .checked(v.doc.props.track_changes),
            b.cmd("Review Changes…", Cmd::ReviewChanges),
            b.cmd("Accept All Changes", Cmd::AcceptAllChanges)
                .enabled(v.doc.has_changes()),
            b.cmd("Reject All Changes", Cmd::RejectAllChanges)
                .enabled(v.doc.has_changes()),
            sep(),
            b.cmd("Renumber…", Cmd::Renumber),
            b.cmd("Sort", Cmd::Sort).enabled(has_sel),
            b.cmd("Calculate", Cmd::Calculate).enabled(has_sel),
        ],
    }
}

/// Window: the clipboard, window commands and the open windows.
fn window_menu(b: &mut Builder, cx: &MenuContext) -> Menu {
    let sep = Item::separator;
    let mut window_items = vec![
        b.cmd("Show Clipboard", Cmd::ShowClipboard),
        #[cfg(target_os = "macos")]
        b.item("Size To…", Action::SizeWindow),
        #[cfg(target_os = "macos")]
        b.item("Move To…", Action::MoveWindow),
        b.cmd("Split Window", Cmd::SplitWindow),
        b.cmd("New Window", Cmd::NewWindow),
        sep(),
    ];
    for (i, (title, current)) in cx.windows.iter().enumerate() {
        window_items.push(b.item(title.clone(), Action::Window(i)).checked(*current));
    }
    Menu {
        title: "Window".into(),
        items: window_items,
    }
}

/// Insert, with what a table can gain.
fn table_insert_menu(b: &mut Builder) -> Item {
    let items = vec![
        b.cmd("Row Above", Cmd::InsertRowAbove),
        b.cmd("Row Below", Cmd::InsertRowBelow),
        b.cmd("Column Left", Cmd::InsertColumnLeft),
        b.cmd("Column Right", Cmd::InsertColumnRight),
        b.cmd("Cell Before", Cmd::InsertCellBefore),
        b.cmd("Cell After", Cmd::InsertCellAfter),
    ];
    let menu = Menu {
        title: "Insert".into(),
        items,
    };
    b.item("Insert", Action::None).submenu(menu)
}

/// Delete, with what a table can lose.
fn table_delete_menu(b: &mut Builder) -> Item {
    let items = vec![
        b.cmd("Row", Cmd::DeleteRows),
        b.cmd("Column", Cmd::DeleteColumns),
        b.cmd("Cell", Cmd::DeleteCells),
    ];
    let menu = Menu {
        title: "Delete".into(),
        items,
    };
    b.item("Delete", Action::None).submenu(menu)
}

/// Whether more than one cell of a row is selected, which Merge Cells needs.
fn cells_to_merge(v: &DocView) -> bool {
    v.selected_cells()
        .is_some_and(|block| block.from < block.to || block.rows.len() > 1)
}

/// Editing actions at the current selection/insertion point.
pub fn context_menu(view: &DocView, can_paste: bool, can_paste_text: bool) -> (Menu, Vec<Action>) {
    let mut b = Builder {
        actions: vec![Action::None],
    };
    let selected = !view.sel.is_empty();
    let picture = view.selected_picture().is_some();
    // Breaks can't go inside a table, so a table cell's menu leaves them out.
    let in_table = view.current_pap().in_table;
    let insert = Menu {
        title: "Insert".into(),
        items: vec![
            b.cmd("Table\u{2026}", Cmd::InsertTable),
            Item::separator(),
            b.cmd("Picture\u{2026}", Cmd::InsertPicture),
            Item::separator(),
            b.cmd("Page Break", Cmd::PageBreak),
            b.cmd("Column Break", Cmd::ColumnBreak),
            Item::separator(),
            b.cmd("Section Break (Next Page)", Cmd::SectionBreakNextPage),
            b.cmd("Section Break (Continuous)", Cmd::SectionBreakContinuous),
            b.cmd("Section Break (Odd Page)", Cmd::SectionBreakOddPage),
            b.cmd("Section Break (Even Page)", Cmd::SectionBreakEvenPage),
        ],
    };
    // In a table of contents: update it, or turn it into ordinary text.
    let toc = view
        .doc
        .existing_toc()
        .filter(|range| range.contains(&view.sel.start().para))
        .map(|_| view.doc.props.live_toc.is_some());
    let mut toc_items = Vec::new();
    if let Some(live) = toc {
        toc_items.push(b.cmd("Update Table of Contents", Cmd::UpdateToc));
        if live {
            toc_items.push(b.cmd("Make Editable", Cmd::MakeTocEditable));
        }
        toc_items.push(Item::separator());
    }
    // On a citation: change it or its source, or make it plain text.
    if view.citation_here().is_some() {
        toc_items.push(b.cmd("Edit Citation…", Cmd::InsertCitation));
        toc_items.push(b.cmd("Edit Source…", Cmd::EditCitationSource));
        toc_items.push(b.cmd("Convert Citation to Text", Cmd::ConvertCitationToText));
        toc_items.push(Item::separator());
    }
    // By an annotation or in the text it is about.
    if view.annotation_here().is_some() {
        toc_items.push(b.cmd("Reply to Comment", Cmd::ReplyToAnnotation));
        toc_items.push(b.cmd(view.resolve_comment_label(), Cmd::ResolveAnnotation));
        toc_items.push(b.cmd("Delete Comment", Cmd::DeleteAnnotation));
        toc_items.push(Item::separator());
    }
    // On a picture: its size and crop.
    if picture {
        let cropping = view.cropping_in_place();
        toc_items.push(b.cmd("Crop in Place", Cmd::CropInPlace).checked(cropping));
        toc_items.push(
            b.cmd("Resize in Place", Cmd::ResizeInPlace)
                .checked(!cropping),
        );
        toc_items.push(Item::separator());
    }
    // On a link: change it or take it off. On other selected text: make one.
    // A selection that runs past a link is new text for the dialog, but
    // Remove Link still takes off what it holds.
    if view.link_target().link != 0 {
        toc_items.push(b.cmd("Edit Hyperlink\u{2026}", Cmd::Hyperlink));
        toc_items.push(b.cmd("Remove Link", Cmd::RemoveHyperlink));
        toc_items.push(Item::separator());
    } else if selected && view.selected_cells().is_none() {
        toc_items.push(b.cmd("Hyperlink\u{2026}", Cmd::Hyperlink));
        if view.has_link() {
            toc_items.push(b.cmd("Remove Link", Cmd::RemoveHyperlink));
        }
        toc_items.push(Item::separator());
    }
    // The system's Look Up for the word here, first, as Mac apps put it.
    #[cfg(target_os = "macos")]
    if let Some((s, e)) = view.word_at_caret() {
        let word = &view.doc.main.paras[s.para].text[s.offset..e.offset];
        let short: String = word.chars().take(30).collect();
        toc_items.insert(
            0,
            b.cmd(&format!("Look Up \u{201c}{short}\u{201d}"), Cmd::LookUp),
        );
        toc_items.insert(1, Item::separator());
    }
    // In a table: add a row or a column next to the selected cells.
    if in_table {
        toc_items.push(table_insert_menu(&mut b));
        toc_items.push(table_delete_menu(&mut b));
        if cells_to_merge(view) {
            toc_items.push(b.cmd("Merge Cells", Cmd::MergeCells));
        }
        toc_items.push(b.cmd("Split Cell", Cmd::SplitCell));
        toc_items.push(b.cmd("Borders and Shading\u{2026}", Cmd::BorderCells));
        toc_items.push(b.cmd("Table Properties\u{2026}", Cmd::TableProperties));
        toc_items.push(Item::separator());
        let now = view.cell_alignment();
        let items = crate::docview::CELL_ALIGNMENTS
            .iter()
            .enumerate()
            .map(|(i, &(name, v, h))| {
                b.item(name, Action::CellAlign(i))
                    .checked(now == Some((v, h)))
            })
            .collect();
        let align = Menu {
            title: "Cell Alignment".into(),
            items,
        };
        toc_items.push(b.item("Cell Alignment", Action::None).submenu(align));
        toc_items.push(Item::separator());
    }
    // Selected tab or comma separated lines can become a table.
    if crate::table_dialogs::convert_plan(view).is_some() {
        toc_items.push(b.cmd("Convert to Table", Cmd::ConvertToTable));
        toc_items.push(Item::separator());
    }
    // On a section break mark: the kinds it can be, the current one checked.
    if view.break_menu {
        let now = view.doc.section_props_at(view.sel.focus.para).start;
        use quill_core::SectionStart::*;
        let kinds = [
            ("Next Page", Cmd::ChangeBreakNextPage, NewPage),
            ("Continuous", Cmd::ChangeBreakContinuous, NoBreak),
            ("Odd Page", Cmd::ChangeBreakOddPage, OddPage),
            ("Even Page", Cmd::ChangeBreakEvenPage, EvenPage),
        ];
        let mut items: Vec<Item> = kinds
            .iter()
            .map(|&(label, cmd, start)| b.cmd(label, cmd).checked(now == start))
            .collect();
        items.push(Item::separator());
        toc_items.splice(0..0, items);
    }
    if view.in_list() {
        let mut list = vec![
            b.cmd("Bullets and Numbering…", Cmd::BulletsAndNumbering),
            Item::separator(),
        ];
        if view.in_numbered_list() {
            list.push(b.cmd("Restart Numbering", Cmd::RestartNumbering));
            list.push(b.cmd("Continue Numbering", Cmd::ContinueNumbering));
            list.push(b.cmd("Set Numbering Value…", Cmd::SetNumberingValue));
        }
        let (label, command) = if view.list_is_numbered() {
            ("Change to Bulleted List", Cmd::ListToBulleted)
        } else {
            ("Change to Numbered List", Cmd::ListToNumbered)
        };
        list.push(b.cmd(label, command));
        list.push(Item::separator());
        toc_items.splice(0..0, list);
    }
    let mut menu = Menu {
        title: String::new(),
        items: toc_items
            .into_iter()
            .chain([
                b.cmd("Cut", Cmd::Cut).enabled(selected),
                b.cmd("Copy", Cmd::Copy).enabled(selected),
                b.cmd("Paste", Cmd::Paste).enabled(can_paste),
                b.cmd("Paste as Text", Cmd::PasteText)
                    .enabled(can_paste_text),
                Item::separator(),
            ])
            .chain(
                (!in_table)
                    .then(|| {
                        [
                            b.item("Insert", Action::None).submenu(insert),
                            Item::separator(),
                        ]
                    })
                    .into_iter()
                    .flatten(),
            )
            .chain([
                b.cmd("Character…", Cmd::CharacterDialog),
                b.cmd("Paragraph…", Cmd::ParagraphDialog),
            ])
            .collect(),
    };
    if picture {
        menu.items.push(Item::separator());
        menu.items
            .push(b.cmd("Properties\u{2026}", Cmd::PictureProperties));
        menu.items
            .push(b.cmd("Edit Metadata\u{2026}", Cmd::PictureMetadata));
    }
    (menu, b.actions)
}

/// The formatting toolbar's font popup: every font, current one checked.
pub fn font_popup(cx: &MenuContext) -> (Menu, Vec<Action>) {
    let mut b = Builder {
        actions: vec![Action::None],
    };
    let current = cx
        .view
        .doc
        .font_name(cx.view.current_chp().font)
        .to_string();
    let chp = cx.view.current_chp();
    let items = grouped_fonts(&mut b, cx.font_families, &current, chp);
    (
        Menu {
            title: String::new(),
            items,
        },
        b.actions,
    )
}

/// The formatting toolbar's size popup: the original's standard sizes.
pub fn size_popup(cx: &MenuContext) -> (Menu, Vec<Action>) {
    let mut b = Builder {
        actions: vec![Action::None],
    };
    let current = cx.view.current_chp().size;
    let items = [7u16, 9, 10, 12, 14, 18, 24, 36, 48, 60, 72]
        .iter()
        .map(|&pt| {
            b.item(pt.to_string(), Action::Size(pt * 2))
                .checked(current == pt * 2)
        })
        .collect();
    (
        Menu {
            title: String::new(),
            items,
        },
        b.actions,
    )
}

/// Commands clipped from the standard toolbar in a narrow window.
pub fn toolbar_overflow(items: &[(String, Option<Cmd>, bool, bool)]) -> (Menu, Vec<Action>) {
    let mut b = Builder {
        actions: vec![Action::None],
    };
    let mut menu_items = Vec::new();
    for (label, command, enabled, checked) in items {
        menu_items.push(match command {
            Some(command) => {
                let item = b.cmd(label, *command).enabled(*enabled);
                if *command == Cmd::ShowMarks {
                    item.checked(*checked)
                } else {
                    item
                }
            }
            None => b.item(label, Action::None).enabled(false),
        });
    }
    (
        Menu {
            title: String::new(),
            items: menu_items,
        },
        b.actions,
    )
}

fn bar_command(hit: BarHit) -> Option<Cmd> {
    Some(match hit {
        BarHit::Bold => Cmd::Bold,
        BarHit::Italic => Cmd::Italic,
        BarHit::Underline => Cmd::Underline,
        BarHit::Superscript => Cmd::Superscript,
        BarHit::Subscript => Cmd::Subscript,
        BarHit::Align(quill_core::Align::Left) => Cmd::AlignLeft,
        BarHit::Align(quill_core::Align::Center) => Cmd::AlignCenter,
        BarHit::Align(quill_core::Align::Right) => Cmd::AlignRight,
        BarHit::Align(quill_core::Align::Justify) => Cmd::Justify,
        BarHit::Tool(name) => crate::bars::tool_command(name)?,
        _ => return None,
    })
}

fn bar_label(hit: BarHit) -> &'static str {
    match hit {
        BarHit::FontPopup => "Font",
        BarHit::SizePopup => "Font Size",
        BarHit::ColorPopup => "Font Color...",
        BarHit::StylePopup => "Style",
        BarHit::Bold => "Bold",
        BarHit::Italic => "Italic",
        BarHit::Underline => "Underline",
        BarHit::Superscript => "Superscript",
        BarHit::Subscript => "Subscript",
        BarHit::Columns(1) => "One Column",
        BarHit::Columns(2) => "Two Columns",
        BarHit::Columns(_) => "Three Columns",
        BarHit::Align(quill_core::Align::Left) => "Align Left",
        BarHit::Align(quill_core::Align::Center) => "Centered",
        BarHit::Align(quill_core::Align::Right) => "Align Right",
        BarHit::Align(quill_core::Align::Justify) => "Justified",
        BarHit::Spacing(0) => "Single Spacing",
        BarHit::Spacing(1) => "1.5 Line Spacing",
        BarHit::Spacing(_) => "Double Spacing",
        BarHit::SpaceBefore(false) => "No Space Before",
        BarHit::SpaceBefore(true) => "12 pt Space Before",
        BarHit::TabType(quill_core::TabAlign::Left) => "Left Tab",
        BarHit::TabType(quill_core::TabAlign::Center) => "Center Tab",
        BarHit::TabType(quill_core::TabAlign::Right) => "Right Tab",
        BarHit::TabType(quill_core::TabAlign::Decimal) => "Decimal Tab",
        BarHit::TabType(quill_core::TabAlign::Bar) => "Vertical Line Tab",
        BarHit::Scale => "Normal Scale",
        BarHit::Tool(name) => name,
        BarHit::FormattingOverflow | BarHit::ParagraphOverflow => "More Toolbar Items",
    }
}

fn bar_checked(cx: &MenuContext, hit: BarHit, tab_type: quill_core::TabAlign) -> bool {
    let chp = cx.view.current_chp();
    let pap = cx.view.current_pap();
    match hit {
        BarHit::Bold => chp.bold,
        BarHit::Italic => chp.italic,
        BarHit::Underline => chp.underline != Underline::None,
        BarHit::Superscript => chp.script == quill_core::Script::Super,
        BarHit::Subscript => chp.script == quill_core::Script::Sub,
        BarHit::Columns(n) => cx.view.current_section().columns == n as u16,
        BarHit::Align(align) => pap.align == align,
        BarHit::Spacing(0) => pap.line == quill_core::LineSpacing::Auto,
        BarHit::Spacing(1) => pap.line == quill_core::LineSpacing::AtLeast(360),
        BarHit::Spacing(_) => pap.line == quill_core::LineSpacing::AtLeast(480),
        BarHit::SpaceBefore(open) => (pap.before > 0) == open,
        BarHit::TabType(kind) => tab_type == kind,
        BarHit::Scale => true,
        BarHit::Tool("Show/Hide ¶") => cx.view.show_marks,
        _ => false,
    }
}

fn bar_checkable(hit: BarHit) -> bool {
    matches!(
        hit,
        BarHit::Bold
            | BarHit::Italic
            | BarHit::Underline
            | BarHit::Superscript
            | BarHit::Subscript
            | BarHit::Columns(_)
            | BarHit::Align(_)
            | BarHit::Spacing(_)
            | BarHit::SpaceBefore(_)
            | BarHit::TabType(_)
            | BarHit::Scale
            | BarHit::Tool("Show/Hide ¶")
    )
}

/// Controls clipped from a formatting or paragraph toolbar. Font, Size and
/// Style keep their ordinary checked submenus; every other item invokes the
/// same operation as its toolbar button.
pub fn bar_overflow(
    cx: &MenuContext,
    hits: &[BarHit],
    tab_type: quill_core::TabAlign,
) -> (Menu, Vec<Action>) {
    let mut b = Builder {
        actions: vec![Action::None],
    };
    let mut items = Vec::new();
    for &hit in hits {
        let popup = match hit {
            BarHit::FontPopup => Some(font_popup(cx)),
            BarHit::SizePopup => Some(size_popup(cx)),
            BarHit::StylePopup => Some(style_popup(cx)),
            _ => None,
        };
        if let Some((menu, actions)) = popup {
            let submenu = b.absorb(menu, &actions);
            items.push(b.item(bar_label(hit), Action::None).submenu(submenu));
            continue;
        }
        let (action, enabled) = if let BarHit::Tool(name) = hit {
            let command = crate::bars::tool_command(name);
            let enabled = crate::toolbar::enabled(
                command,
                &crate::toolbar::ToolState {
                    has_selection: !cx.view.sel.is_empty(),
                    can_undo: cx.view.can_undo(),
                    can_redo: cx.view.can_redo(),
                    show_marks: cx.view.show_marks,
                },
            );
            (command.map_or(Action::None, Action::Cmd), enabled)
        } else {
            (Action::Bar(hit), true)
        };
        let mut item = b.item(bar_label(hit), action).enabled(enabled);
        if bar_checkable(hit) {
            item = item.checked(bar_checked(cx, hit, tab_type));
        }
        if let Some(command) = bar_command(hit) {
            item = item.key(shortcut_label(command));
        }
        items.push(item);
    }
    if cx.view.in_markdown_source() {
        disable_formatting(&mut items, &b.actions);
    }
    (
        Menu {
            title: String::new(),
            items,
        },
        b.actions,
    )
}

/// The ruler's style popup: styles in use in the document plus Normal and
/// the headings, as the original lists "document styles".
pub fn style_popup(cx: &MenuContext) -> (Menu, Vec<Action>) {
    let mut b = Builder {
        actions: vec![Action::None],
    };
    let doc = &cx.view.doc;
    let current = cx.view.current_pap().style;
    // The same styles the Stylesheets palette lists for this document.
    let mut used = crate::document_styles::paragraph_styles(doc, Some(current));
    // No Style first, Normal next, then the rest by name.
    used.retain(|&id| id != 0);
    used.sort_by_key(|&id| doc.styles.get(id).display_name().to_lowercase());
    used.dedup();
    used.insert(0, 0);
    let mut items = vec![
        b.item("No Style", Action::NoStyle),
        b.item("Clear Formatting", Action::ClearFormatting),
    ];
    items.extend(used.iter().map(|&id| {
        b.item(doc.styles.get(id).display_name(), Action::Style(id))
            .checked(id == current)
    }));
    (
        Menu {
            title: String::new(),
            items,
        },
        b.actions,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_menu_offers_table_changes_and_merge_with_cells_selected() {
        use quill_core::{Position, Selection};
        let mut view = DocView::new(quill_core::Document::new(), String::new());
        view.doc.begin("t", view.sel);
        view.doc
            .insert_table(quill_core::StoryId::Main, Position::new(0, 0), 2, 2, 2000);
        let sel = view.sel;
        view.doc.commit(sel);
        view.sel = Selection::caret(Position::new(0, 0));
        let label = |view: &DocView, name: &str| {
            let (menu, _) = context_menu(view, false, false);
            menu.items.iter().any(|i| i.label == name)
        };
        assert!(label(&view, "Delete"));
        assert!(label(&view, "Split Cell"));
        assert!(!label(&view, "Merge Cells"));
        view.sel = Selection::new(Position::new(0, 0), Position::new(1, 0));
        assert!(label(&view, "Merge Cells"));
        let (menu, actions) = context_menu(&view, false, false);
        let delete = menu.items.iter().find(|i| i.label == "Delete").unwrap();
        let items = &delete.submenu.as_ref().unwrap().items;
        assert_eq!(
            actions[items[1].id as usize],
            Action::Cmd(Cmd::DeleteColumns)
        );
    }

    #[test]
    fn context_menu_offers_link_items_on_links_and_selections() {
        use quill_core::{Link, Position, Selection};
        let labels = |view: &DocView| -> Vec<String> {
            let (menu, _) = context_menu(view, false, false);
            let links = ["Edit Hyperlink\u{2026}", "Hyperlink\u{2026}", "Remove Link"];
            menu.items
                .iter()
                .filter(|i| links.contains(&i.label.as_str()))
                .map(|i| i.label.clone())
                .collect()
        };
        let mut view = DocView::new(quill_core::Document::new(), String::new());
        view.type_text("plain linked plain");
        // Nothing selected and no link: nothing to offer.
        view.sel = Selection::caret(Position::new(0, 2));
        assert!(labels(&view).is_empty());
        view.sel = Selection::new(Position::new(0, 0), Position::new(0, 5));
        assert_eq!(labels(&view), ["Hyperlink\u{2026}"]);
        let target = crate::docview::LinkTarget {
            start: Position::new(0, 6),
            end: Position::new(0, 12),
            text: "linked".into(),
            link: 0,
            within: 0,
            color: quill_core::link::BROWSER_BLUE,
        };
        view.apply_link(
            &target,
            "linked",
            Link::new("https://example.com"),
            quill_core::link::BROWSER_BLUE,
        );
        // The insertion point in the link, and a selection inside it.
        let on_link = ["Edit Hyperlink\u{2026}", "Remove Link"];
        view.sel = Selection::caret(Position::new(0, 8));
        assert_eq!(labels(&view), on_link);
        view.sel = Selection::new(Position::new(0, 7), Position::new(0, 9));
        assert_eq!(labels(&view), on_link);
        // A selection running past the link.
        view.sel = Selection::new(Position::new(0, 2), Position::new(0, 15));
        assert_eq!(labels(&view), ["Hyperlink\u{2026}", "Remove Link"]);
    }

    #[test]
    fn list_context_menus_start_with_bullets_and_numbering() {
        let mut view = DocView::new(
            quill_core::text::from_plain_text("List item"),
            String::new(),
        );
        let mut clip = crate::docview::Clipboard::without_system();
        view.exec(Cmd::NumberedList, false, &mut clip);
        let (menu, actions) = context_menu(&view, false, false);
        assert_eq!(
            actions[menu.items[0].id as usize],
            Action::Cmd(Cmd::BulletsAndNumbering)
        );
        assert!(menu.items[1].separator);
        assert_eq!(menu.items[2].label, "Restart Numbering");
        assert_eq!(menu.items[3].label, "Continue Numbering");
        assert_eq!(menu.items[4].label, "Set Numbering Value…");
        view.exec(Cmd::ListToBulleted, false, &mut clip);
        let (menu, actions) = context_menu(&view, false, false);
        assert_eq!(
            actions[menu.items[0].id as usize],
            Action::Cmd(Cmd::BulletsAndNumbering)
        );
        assert!(menu.items[1].separator);
        assert_eq!(menu.items[2].label, "Change to Numbered List");
        view.exec(Cmd::ListToNumbered, false, &mut clip);
        let (menu, _) = context_menu(&view, false, false);
        assert_eq!(menu.items[0].label, "Bullets and Numbering…");
        assert_eq!(menu.items[2].label, "Restart Numbering");
    }

    #[test]
    fn context_actions_follow_selection_and_clipboard_formats() {
        let mut view = DocView::new(quill_core::Document::new(), String::new());
        view.type_text("selected text");
        // Cut, Copy, Paste and Paste as Text follow Look Up, on the Mac.
        let cut = |m: &Menu| m.items.iter().position(|i| i.label == "Cut").unwrap();
        let (menu, _) = context_menu(&view, false, false);
        let at = cut(&menu);
        assert!(menu.items[at..at + 4].iter().all(|i| !i.enabled));
        view.sel = quill_core::Selection::new(
            quill_core::Position::new(0, 0),
            quill_core::Position::new(0, 8),
        );
        let (menu, actions) = context_menu(&view, true, false);
        #[cfg(target_os = "macos")]
        assert_eq!(menu.items[0].label, "Look Up \u{201c}selected\u{201d}");
        let at = cut(&menu);
        assert!(menu.items[at..at + 3].iter().all(|i| i.enabled));
        assert!(!menu.items[at + 3].enabled); // A picture cannot be pasted as text.
        assert_eq!(actions[menu.items[at].id as usize], Action::Cmd(Cmd::Cut));
        let insert = menu
            .items
            .iter()
            .find(|i| i.label == "Insert")
            .unwrap()
            .submenu
            .as_ref()
            .unwrap();
        // Table first, then a divider, Picture, a divider, Page Break, Column
        // Break, a divider and the section breaks.
        let labels: Vec<&str> = insert.items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels[0], "Table\u{2026}");
        assert_eq!(labels[2], "Picture\u{2026}");
        assert!([1, 3, 6].iter().all(|&i| insert.items[i].separator));
        for (at, cmd) in [
            (0, Cmd::InsertTable),
            (2, Cmd::InsertPicture),
            (4, Cmd::PageBreak),
            (5, Cmd::ColumnBreak),
            (7, Cmd::SectionBreakNextPage),
        ] {
            assert_eq!(actions[insert.items[at].id as usize], Action::Cmd(cmd));
        }
        assert!(
            menu.items
                .iter()
                .filter(|i| !i.separator)
                .all(|i| !i.checkable)
        );
    }

    #[test]
    fn the_style_popup_lists_no_style_then_normal_then_styles_by_name() {
        let mut doc = quill_core::Document::new();
        for name in ["Zebra", "Apple", "Mango"] {
            doc.add_style(
                name,
                0,
                None,
                doc.styles.get(0).pap.clone(),
                doc.styles.get(0).chp,
            );
        }
        let view = DocView::new(doc, String::new());
        let cx = MenuContext {
            view: &view,
            main: &view,
            font_families: &[],
            show_formatting_toolbar: true,
            show_paragraph_toolbar: true,
            show_ruler: true,
            full_screen: false,
            recent: &[],
            windows: &[],
        };
        let (menu, _) = style_popup(&cx);
        let labels: Vec<&str> = menu.items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(
            &labels[..6],
            [
                "No Style",
                "Clear Formatting",
                "Normal",
                "Apple",
                "Heading 1",
                "Heading 2"
            ]
        );
        let at = |n: &str| labels.iter().position(|l| *l == n).unwrap();
        assert!(at("Mango") < at("Zebra"));
        assert!(
            labels[3..]
                .windows(2)
                .all(|w| w[0].to_lowercase() <= w[1].to_lowercase())
        );
    }

    #[test]
    fn the_style_popup_hides_unused_built_in_styles_like_the_palette() {
        let view = DocView::new(quill_core::Document::new(), String::new());
        let cx = MenuContext {
            view: &view,
            main: &view,
            font_families: &[],
            show_formatting_toolbar: true,
            show_paragraph_toolbar: true,
            show_ruler: true,
            full_screen: false,
            recent: &[],
            windows: &[],
        };
        let (menu, _) = style_popup(&cx);
        let labels: Vec<&str> = menu.items.iter().map(|i| i.label.as_str()).collect();
        assert!(!labels.contains(&"Footer") && !labels.contains(&"Heading 8"));
    }

    #[test]
    fn settings_and_application_menus_follow_the_host_platform() {
        let view = DocView::new(quill_core::Document::new(), String::new());
        let cx = MenuContext {
            view: &view,
            main: &view,
            font_families: &[],
            show_formatting_toolbar: true,
            show_paragraph_toolbar: true,
            show_ruler: true,
            full_screen: false,
            recent: &[],
            windows: &[],
        };
        let (menus, actions) = build_menus(&cx);
        let settings: Vec<_> = menus
            .iter()
            .flat_map(|m| {
                m.items.iter().filter_map(|i| {
                    (actions[i.id as usize] == Action::Cmd(Cmd::Preferences))
                        .then_some(m.title.as_str())
                })
            })
            .collect();
        if cfg!(target_os = "macos") {
            assert_eq!(menus[0].title, APP_NAME);
            assert_eq!(settings, [APP_NAME]);
        } else {
            assert_eq!(menus[0].title, "File");
            assert_eq!(menus.last().unwrap().title, "Help");
            assert!(menus.iter().all(|m| m.title != APP_NAME));
            assert_eq!(settings, ["File"]);
        }
    }

    #[test]
    fn the_licenses_item_sits_under_about_in_the_help_or_application_menu() {
        let view = DocView::new(quill_core::Document::new(), String::new());
        let cx = MenuContext {
            view: &view,
            main: &view,
            font_families: &[],
            show_formatting_toolbar: true,
            show_paragraph_toolbar: true,
            show_ruler: true,
            full_screen: false,
            recent: &[],
            windows: &[],
        };
        let (menus, actions) = build_menus(&cx);
        let menu = if cfg!(target_os = "macos") {
            &menus[0]
        } else {
            menus.last().unwrap()
        };
        let actions_in_menu: Vec<_> = menu
            .items
            .iter()
            .map(|i| actions[i.id as usize].clone())
            .collect();
        assert_eq!(actions_in_menu[0], Action::About);
        assert_eq!(actions_in_menu[1], Action::Licenses);
    }

    fn face(
        label: &str,
        font: &str,
        bold: bool,
        italic: bool,
        ps: &str,
    ) -> quill_layout::FaceChoice {
        quill_layout::FaceChoice {
            label: label.into(),
            font: font.into(),
            bold,
            italic,
            postscript: ps.into(),
        }
    }

    #[test]
    fn a_font_submenu_names_each_face_and_draws_it_in_that_face() {
        let avenir = FontFamilyInfo {
            name: "Avenir".into(),
            draws_name: true,
            faces: vec![
                face("Book", "Avenir Book", false, false, "Avenir-Book"),
                face(
                    "Light Oblique",
                    "Avenir Light",
                    false,
                    true,
                    "Avenir-LightOblique",
                ),
            ],
        };
        let mut b = Builder { actions: vec![] };
        let chp = quill_core::CharProps {
            italic: true,
            ..Default::default()
        };
        let item = font_item(&mut b, &avenir, "Avenir Light", chp);
        assert!(item.checked, "Avenir Light is a face of Avenir");
        let faces = &item.submenu.as_ref().unwrap().items;
        let labels: Vec<&str> = faces.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["Book", "Light Oblique"]);
        assert_eq!(faces[1].font.as_deref(), Some("Avenir-LightOblique"));
        assert!(!faces[1].style.bold && !faces[1].style.italic);
        assert!(faces[1].checked && !faces[0].checked);
        assert_eq!(
            b.actions[faces[1].id as usize],
            Action::FontVariant("Avenir Light".into(), false, true)
        );
    }

    #[test]
    fn coverage_groups_preserve_exact_font_and_style_actions() {
        let families = [
            "Arial",
            "Noto Sans Armenian",
            "NotoSansBamum",
            "STIXGeneral",
            "STIXIntegralsD",
            "Noto Serif",
        ]
        .map(|name| FontFamilyInfo {
            name: name.into(),
            draws_name: false,
            faces: vec![
                face("Regular", name, false, false, ""),
                face("Bold", name, true, false, ""),
            ],
        });
        let mut b = Builder { actions: vec![] };
        let items = grouped_fonts(
            &mut b,
            &families,
            "NotoSansBamum",
            quill_core::CharProps::default(),
        );
        assert_eq!(
            items.iter().map(|i| i.label.as_str()).collect::<Vec<_>>(),
            ["Arial", "Noto Sans", "STIX", "Noto Serif"]
        );
        let noto = &items[1];
        assert!(noto.checked);
        let children = &noto.submenu.as_ref().unwrap().items;
        assert_eq!(children.len(), 4);
        assert!(children.iter().all(|i| i.submenu.is_none()));
        assert_eq!(
            b.actions[children[3].id as usize],
            Action::FontVariant("NotoSansBamum".into(), true, false)
        );
        let single = grouped_fonts(
            &mut b,
            &families[..1],
            "Arial",
            quill_core::CharProps::default(),
        );
        assert_eq!(single.len(), 1);
        assert_eq!(single[0].label, "Arial");
    }

    #[test]
    fn font_families_list_their_own_faces() {
        let view = DocView::new(quill_core::Document::new(), String::new());
        let families = vec![
            FontFamilyInfo {
                name: "Arial".into(),
                draws_name: true,
                faces: vec![
                    face("Regular", "Arial", false, false, ""),
                    face("Bold", "Arial", true, false, ""),
                    face("Italic", "Arial", false, true, ""),
                ],
            },
            FontFamilyInfo::missing("Wingdings"),
        ];
        let cx = MenuContext {
            view: &view,
            main: &view,
            font_families: &families,
            show_formatting_toolbar: true,
            show_paragraph_toolbar: true,
            show_ruler: true,
            full_screen: false,
            recent: &[],
            windows: &[],
        };
        let (menu, actions) = font_popup(&cx);
        let arial = &menu.items[0];
        let variants = arial.submenu.as_ref().unwrap();
        assert_eq!(
            variants
                .items
                .iter()
                .map(|i| i.label.as_str())
                .collect::<Vec<_>>(),
            ["Regular", "Bold", "Italic"]
        );
        assert_eq!(
            actions[arial.id as usize],
            Action::FontVariant("Arial".into(), false, false)
        );
        assert!(menu.items[1].submenu.is_none());
        // Arial's name is shown in Arial; Wingdings' in ordinary text.
        assert_eq!(arial.font.as_deref(), Some("Arial"));
        assert_eq!(variants.items[1].font.as_deref(), Some("Arial"));
        assert_eq!(menu.items[1].font, None);
    }

    #[test]
    fn formatting_items_are_greyed_out_in_markdown_source() {
        let (doc, _) = quill_formats::markdown::read("Some text\n", None);
        let mut view = DocView::new(doc, String::new());
        fn enabled(view: &DocView, title: &str, label: &str) -> bool {
            let cx = MenuContext {
                view,
                main: view,
                font_families: &[],
                show_formatting_toolbar: true,
                show_paragraph_toolbar: true,
                show_ruler: true,
                full_screen: false,
                recent: &[],
                windows: &[],
            };
            let (menus, _) = build(&cx);
            let menu = menus.iter().find(|m| m.title == title).unwrap();
            let mut items = menu.items.as_slice();
            let mut item = None;
            for label in label.split(" > ") {
                let found = items.iter().find(|i| i.label == label).unwrap();
                item = Some(found);
                items = found.submenu.as_ref().map_or(&[], |m| m.items.as_slice());
            }
            item.unwrap().enabled
        }
        assert!(enabled(&view, "Format", "Character…"));
        view.show_markdown_source();
        assert!(!enabled(&view, "Format", "Character…"));
        // Editing and the switch back are still there.
        assert!(enabled(&view, "Edit", "Select All"));
    }

    #[test]
    fn recent_documents_are_paths_in_a_clearable_submenu() {
        let view = DocView::new(quill_core::Document::new(), String::new());
        let recent = vec![PathBuf::from("/Documents/First.qwp")];
        let cx = MenuContext {
            view: &view,
            main: &view,
            font_families: &[],
            show_formatting_toolbar: true,
            show_paragraph_toolbar: true,
            show_ruler: true,
            full_screen: false,
            recent: &recent,
            windows: &[],
        };
        let (menus, actions) = build_menus(&cx);
        let file = menus.iter().find(|menu| menu.title == "File").unwrap();
        let submenu = file
            .items
            .iter()
            .find(|item| item.label == "Open Recent")
            .and_then(|item| item.submenu.as_ref())
            .unwrap();
        assert_eq!(submenu.title, "Open Recent");
        assert_eq!(submenu.items[0].label, "First.qwp");
        assert_eq!(actions[submenu.items[0].id as usize], Action::Recent(0));
        assert_eq!(
            actions[submenu.items.last().unwrap().id as usize],
            Action::ClearRecent
        );
        let remove = submenu
            .items
            .iter()
            .find(|i| i.label == "Remove from List")
            .and_then(|i| i.submenu.as_ref())
            .expect("a Remove from List submenu");
        assert_eq!(remove.items[0].label, "First.qwp");
        assert_eq!(
            actions[remove.items[0].id as usize],
            Action::RemoveRecent(0)
        );
    }

    #[test]
    fn format_groups_font_commands_and_window_omits_legacy_help() {
        let view = DocView::new(quill_core::Document::new(), String::new());
        let cx = MenuContext {
            view: &view,
            main: &view,
            font_families: &[],
            show_formatting_toolbar: true,
            show_paragraph_toolbar: true,
            show_ruler: true,
            full_screen: false,
            recent: &[],
            windows: &[],
        };
        let (menus, actions) = build_menus(&cx);
        let font = menus.iter().find(|menu| menu.title == "Font").unwrap();
        let format = menus.iter().find(|menu| menu.title == "Format").unwrap();
        assert_eq!(format.items[0].label, "Character…");
        assert!(font.items.is_empty());
        for gone in ["Font Size", "Font Style", "Document Setup…"] {
            assert!(!format.items.iter().any(|item| item.label == gone));
        }
        assert!(actions.len() > 1);

        let window = menus.iter().find(|menu| menu.title == "Window").unwrap();
        assert!(!window.items.iter().any(|item| item.label == "Help…"));
    }

    #[test]
    fn view_menu_uses_the_page_fit_zoom_actions() {
        let view = DocView::new(quill_core::Document::new(), String::new());
        let (menus, actions) = build_menus(&MenuContext {
            view: &view,
            main: &view,
            font_families: &[],
            show_formatting_toolbar: true,
            show_paragraph_toolbar: true,
            show_ruler: true,
            full_screen: false,
            recent: &[],
            windows: &[],
        });
        let menu = menus.iter().find(|menu| menu.title == "View").unwrap();
        for (label, choice) in [
            ("Fill Vertically", ZOOM_FILL_VERTICAL),
            ("Fill Horizontally", ZOOM_FILL_HORIZONTAL),
        ] {
            let item = menu.items.iter().find(|item| item.label == label).unwrap();
            assert_eq!(actions[item.id as usize], Action::Zoom(choice));
        }
    }

    #[test]
    fn format_opens_the_style_chooser_and_view_toggles_the_palette() {
        let view = DocView::new(quill_core::Document::new(), String::new());
        let cx = MenuContext {
            view: &view,
            main: &view,
            font_families: &[],
            show_formatting_toolbar: true,
            show_paragraph_toolbar: true,
            show_ruler: true,
            full_screen: false,
            recent: &[],
            windows: &[],
        };
        let (menus, actions) = build_menus(&cx);
        let menu = |title: &str| menus.iter().find(|m| m.title == title).unwrap();
        let action = |title: &str, label: &str| {
            menu(title)
                .items
                .iter()
                .find(|i| i.label == label)
                .map(|i| actions[i.id as usize].clone())
        };
        assert!(!menus.iter().any(|m| m.title == "Character Styles"));
        assert_eq!(action("Format", "Paragraph Styles…"), None);
        assert_eq!(action("Format", "Character Styles…"), None);
        assert_eq!(
            action("Format", "Stylesheets…"),
            Some(Action::Cmd(Cmd::StyleDialog))
        );
        assert_eq!(
            action("View", "Stylesheets"),
            Some(Action::ToggleStylesPalette)
        );
        assert_eq!(action("Window", "Style Sheets"), None);
        assert_eq!(action("Window", "Stylesheets"), None);
        let split = menu("Window")
            .items
            .iter()
            .find(|i| i.label == "Split Window")
            .unwrap();
        assert_eq!(actions[split.id as usize], Action::Cmd(Cmd::SplitWindow));
        assert_eq!(split.key, "⌘⌥S");
        #[cfg(target_os = "macos")]
        {
            assert_eq!(action("Window", "Size To…"), Some(Action::SizeWindow));
            assert_eq!(action("Window", "Move To…"), Some(Action::MoveWindow));
        }
    }
}
