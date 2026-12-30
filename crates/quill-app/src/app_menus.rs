//! The original's menus as Quill builds them. Items for features that have not
//! been built yet are shown disabled, so the menus already have the
//! original's shape and fill in milestone by milestone.

use crate::build_info::{APP_NAME, app_text};
use quill_base::action::Action;
use quill_base::commands::{Cmd, shortcut_label};
use quill_core::StoryId;
use quill_layout::FontFamilyInfo;
use quill_view::docview::DocView;
use quill_widgets::menu::{Item, ItemStyle, Menu};
use std::path::PathBuf;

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
    pub show_ruler: bool,
    /// What the open pane shows, if there is one.
    pub pane: Option<StoryId>,
    pub full_screen: bool,
    pub recent: &'a [PathBuf],
    /// Window titles, and which one is this window.
    pub windows: &'a [(String, bool)],
}

struct Builder {
    actions: Vec<Action>,
}

/// Edit Source on a citation. A citation of several sources gets one item
/// per source, so each can be reached, not only the first.
fn edit_source_item(b: &mut Builder, view: &DocView, citation: u32) -> Item {
    let entries = view
        .doc
        .citation(citation)
        .map(|c| c.entries.as_slice())
        .unwrap_or_default();
    if entries.len() < 2 {
        return b.cmd(Cmd::EditCitationSource);
    }
    // In the order the source lists show them, by author and year, which
    // is also the order APA and Chicago print them in.
    let order: Vec<&str> = crate::source_dialogs::sorted_sources(view)
        .iter()
        .map(|s| s.tag.as_str())
        .collect();
    let mut entries: Vec<_> = entries.iter().enumerate().collect();
    entries.sort_by_key(|(_, e)| order.iter().position(|t| *t == e.tag));
    let items = entries
        .into_iter()
        .map(|(i, e)| {
            let name = crate::source_dialogs::short_entry(view, e);
            b.item(format!("{name}\u{2026}"), Action::EditSource(i))
        })
        .collect();
    b.item("Edit Source", Action::None).submenu(Menu {
        title: "Edit Source".into(),
        items,
    })
}

impl Builder {
    fn item(&mut self, label: impl Into<String>, action: Action) -> Item {
        self.actions.push(action);
        Item::new(label, (self.actions.len() - 1) as u32)
    }

    /// A command's item, labelled from the name table.
    fn cmd(&mut self, cmd: Cmd) -> Item {
        self.cmd_as(cmd.name(), cmd)
    }

    /// A command's item, or None where the command does nothing.
    fn cmd_if_available(&mut self, cmd: Cmd) -> Option<Item> {
        cmd.is_it_available_for_this_os().then(|| self.cmd(cmd))
    }

    /// A command's item under a label of its own (as `cmd_as`), or None
    /// where the command does nothing on this system.
    fn cmd_as_if_available(&mut self, label: impl Into<String>, cmd: Cmd) -> Option<Item> {
        cmd.is_it_available_for_this_os()
            .then(|| self.cmd_as(label, cmd))
    }

    /// A command's item in its editing form (Edit Hyperlink…).
    fn edit_cmd(&mut self, cmd: Cmd) -> Item {
        self.cmd_as(cmd.edit_name().unwrap_or(cmd.name()), cmd)
    }

    /// A command's item whose label says what it would act on now (Undo
    /// Typing, Reopen Comment, Look Up "word"), so it cannot come from the
    /// name table.
    fn cmd_as(&mut self, label: impl Into<String>, cmd: Cmd) -> Item {
        self.item(label, Action::Cmd(cmd)).key(shortcut_label(cmd))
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
    let available = cx.view.availability();
    for menu in &mut menus {
        grey_unavailable(&mut menu.items, &actions, &available);
    }
    (menus, actions)
}

/// Grey out every command the availability table says cannot run now,
/// submenus included, the same way the ribbon does. A submenu of commands that are all greyed is greyed itself. An item an
/// earlier rule greyed (the clipboard's Paste) stays greyed.
fn grey_unavailable(
    items: &mut [Item],
    actions: &[Action],
    available: &quill_view::docview::Availability<'_>,
) {
    for it in items {
        match actions.get(it.id as usize) {
            Some(Action::Cmd(cmd)) if !available.can(*cmd) => it.enabled = false,
            _ => {}
        }
        if let Some(sub) = &mut it.submenu {
            grey_unavailable(&mut sub.items, actions, available);
            let commands = sub.items.iter().filter(|i| !i.separator);
            let all_greyed = commands.clone().count() > 0
                && commands.clone().all(|i| {
                    !i.enabled && matches!(actions.get(i.id as usize), Some(Action::Cmd(_)))
                });
            if all_greyed {
                it.enabled = false;
            }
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
        menus.push(help_menu(&mut b, Vec::new()));
    } else {
        menus.push(help_menu(&mut b, app.items));
    }
    (menus, b.actions)
}

/// The user guide for this version of Quill.
pub(crate) const HELP_PAGE: &str = concat!(
    "https://github.com/quillwp/quill/blob/v",
    env!("CARGO_PKG_VERSION"),
    "/docs/user-guide.md"
);

/// Where bug reports go (CONTRIBUTING.md says what to include).
pub(crate) const REPORT_PAGE: &str = "https://github.com/quillwp/quill/issues";

/// The application menu: About and Licenses, and on the Mac Settings and
/// Quit. Elsewhere its items go at the end of the Help menu.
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
        app_items.push(b.cmd(Cmd::Preferences));
        app_items.push(b.cmd_as(app_text!("Quit ", ""), Cmd::Quit));
    }
    Menu {
        title: APP_NAME.into(),
        items: app_items,
    }
}

/// Help: the user guide and where to report a problem, then `rest` (About
/// and the like, where there is no application menu). On the Mac the
/// system adds a Search field that finds any menu command.
fn help_menu(b: &mut Builder, rest: Vec<Item>) -> Menu {
    let mut items = Vec::new();
    // The page items go together: Report a Problem rides on Help's
    // availability, since Linux's Help menu has no page items yet (see
    // `is_it_available_for_this_os`).
    if let Some(help) = b.cmd_as_if_available(app_text!("", " Help"), Cmd::Help) {
        items.push(help);
        items.push(b.item("Report a Problem…", Action::OpenPage(REPORT_PAGE)));
    }
    if !items.is_empty() && !rest.is_empty() {
        items.push(Item::separator());
    }
    items.extend(rest);
    Menu {
        title: "Help".into(),
        items,
    }
}

/// File, with Open Recent when it is turned on, and Settings and Quit
/// when they are not in the application menu.
fn file_menu(b: &mut Builder, cx: &MenuContext, mac: bool) -> Menu {
    let sep = Item::separator;
    let mut file_items = vec![b.cmd(Cmd::New), b.cmd(Cmd::Open)];
    if quill_base::settings::with(|settings| settings.recent_files) {
        file_items.push(open_recent(b, cx));
    }
    file_items.push(b.cmd(Cmd::OpenAsTemplate));
    file_items.extend([
        b.cmd(Cmd::Close),
        b.cmd(Cmd::Save),
        b.cmd(Cmd::SaveAs),
        b.cmd(Cmd::SummaryInfo),
        sep(),
        b.cmd(Cmd::DocumentDialog),
        sep(),
        b.cmd(Cmd::PageSetup),
        b.cmd(Cmd::PrintPreview),
        b.cmd(Cmd::Print),
        b.cmd(Cmd::SavePdf),
        b.cmd(Cmd::PrintMerge),
    ]);
    let file = Menu {
        title: "File".into(),
        items: file_items,
    };
    let mut file = file;
    if !mac {
        file.items.push(sep());
        file.items.push(b.cmd(Cmd::Preferences));
        file.items.push(sep());
        file.items.push(b.cmd(Cmd::Quit));
    }
    file
}

/// Open Recent: the recent documents, and a submenu to take one off
/// the list.
fn open_recent(b: &mut Builder, cx: &MenuContext) -> Item {
    let sep = Item::separator;
    let names = crate::recent::names(crate::recent::shown(cx.recent));
    let mut items: Vec<Item> = names
        .iter()
        .enumerate()
        .map(|(index, name)| b.item(name.clone(), Action::Recent(index)))
        .collect();
    if items.is_empty() {
        items.push(b.item("No Recent Documents", Action::None).enabled(false));
    }
    items.push(sep());
    // Quill remembers more documents than the menu shows. Taking one out
    // here lets the next one in line move up into view.
    let removals: Vec<Item> = names
        .iter()
        .enumerate()
        .map(|(index, name)| b.item(name.clone(), Action::RemoveRecent(index)))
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
    let undo = v.undo_label();
    let redo = v.redo_label();
    let repeat = v.repeat_label();
    Menu {
        title: "Edit".into(),
        items: vec![
            b.cmd_as(&undo, Cmd::Undo),
            b.cmd_as(&redo, Cmd::Redo),
            b.cmd_as(&repeat, Cmd::Repeat),
            sep(),
            b.cmd(Cmd::Cut),
            b.cmd(Cmd::Copy),
            b.cmd(Cmd::Paste),
            b.cmd(Cmd::PasteText),
            b.cmd(Cmd::PasteSpecial),
            b.cmd(Cmd::Clear),
            b.cmd(Cmd::SelectAll),
            sep(),
            b.cmd(Cmd::Find),
            b.cmd(Cmd::FindAgain),
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            b.cmd(Cmd::FindPrevious),
            b.cmd(Cmd::Replace),
            b.item("Missing Fonts", Action::None).submenu(Menu {
                title: "Missing Fonts".into(),
                items: vec![
                    b.item("Highlight Missing Fonts", Action::ToggleMissingFonts)
                        .checked(quill_base::settings::with(|s| s.highlight_missing_fonts)),
                    b.cmd(Cmd::ReplaceFonts),
                ],
            }),
            b.item("Advanced", Action::None).submenu(Menu {
                title: "Advanced".into(),
                items: vec![b.cmd(Cmd::Grep), b.cmd(Cmd::RegexSearch), b.cmd(Cmd::Sed)],
            }),
            b.cmd(Cmd::GoTo),
            b.cmd(Cmd::Hyperlink),
            b.cmd(Cmd::RemoveHyperlink),
        ],
    }
}

/// The header and footer items of the View menu: Odd and Even when they
/// differ, First when the first page has its own.
fn header_footer_items(b: &mut Builder, v: &DocView, pane: Option<StoryId>) -> Vec<Item> {
    let mut hf = Vec::new();
    let on = |story| pane == Some(story);
    let even = v.doc.props.even_odd_headers;
    // With different odd and even pages, the first pair is the odd pages'.
    if even {
        hf.push(
            b.cmd_as("Odd Header", Cmd::Header)
                .checked(on(StoryId::Header)),
        );
        hf.push(
            b.cmd_as("Odd Footer", Cmd::Footer)
                .checked(on(StoryId::Footer)),
        );
    } else {
        hf.push(b.cmd(Cmd::Header).checked(on(StoryId::Header)));
        hf.push(b.cmd(Cmd::Footer).checked(on(StoryId::Footer)));
    }
    if even {
        hf.push(
            b.item("Even Header", Action::Pane(StoryId::EvenHeader))
                .checked(on(StoryId::EvenHeader)),
        );
        hf.push(
            b.item("Even Footer", Action::Pane(StoryId::EvenFooter))
                .checked(on(StoryId::EvenFooter)),
        );
    }
    let first_pages = v
        .doc
        .sections()
        .iter()
        .any(|r| v.doc.section_props_at(*r.start()).different_first_page);
    if first_pages {
        hf.push(
            b.item("First Header", Action::Pane(StoryId::FirstHeader))
                .checked(on(StoryId::FirstHeader)),
        );
        hf.push(
            b.item("First Footer", Action::Pane(StoryId::FirstFooter))
                .checked(on(StoryId::FirstFooter)),
        );
    }
    hf
}

/// View: the views, toolbars, zoom, marks and panes.
fn view_menu(b: &mut Builder, cx: &MenuContext) -> Menu {
    let sep = Item::separator;
    let v = cx.view;
    // Made first, so their actions come before the rest of the menu's.
    let hf = header_footer_items(b, v, cx.pane);
    let view = Menu {
        title: "View".into(),
        items: vec![
            b.cmd(Cmd::NormalView)
                .checked(!cx.main.page_view && !cx.main.outline),
            b.cmd(Cmd::OutlineView).checked(cx.main.outline),
            b.cmd(Cmd::PageLayoutView).checked(cx.main.page_view),
            b.item(
                if cx.full_screen {
                    "Exit Full Screen"
                } else {
                    "Enter Full Screen"
                },
                Action::ToggleFullScreen,
            )
            // Only the Mac has a key for it: input.rs takes Control and
            // Command together, which off the Mac are one key.
            .key(if cfg!(target_os = "macos") {
                "⌃⌘F"
            } else {
                ""
            }),
            sep(),
            b.item("Ribbon", Action::ToggleToolbar)
                .checked(quill_base::settings::with(|s| s.view_toolbar)),
            b.cmd(Cmd::ShowStylesheets)
                .checked(quill_base::settings::with(|s| s.show_styles_palette)),
            b.item("Ruler", Action::ToggleRuler)
                // Ctrl+R is Align Right elsewhere, as in Word.
                .key(if cfg!(target_os = "macos") {
                    "⌃⌘R"
                } else {
                    ""
                })
                .checked(cx.show_ruler),
            b.cmd(Cmd::PrintMergeHelper),
            sep(),
            b.cmd(Cmd::ZoomIn),
            b.cmd(Cmd::ZoomOut),
            b.cmd(Cmd::Zoom100),
            b.cmd(Cmd::ZoomFillVertical),
            b.cmd(Cmd::ZoomFillHorizontal),
            sep(),
            b.cmd(Cmd::ShowMarks).checked(v.show_marks),
            b.cmd(Cmd::ShowChanges).checked(cx.main.show_changes),
            b.cmd(Cmd::ShowComments).checked(cx.main.show_comments),
            b.item("Hidden Text", Action::ToggleHidden)
                .checked(quill_base::settings::with(|s| s.show_hidden)),
            sep(),
            b.cmd(Cmd::ViewFootnotes)
                .checked(cx.pane == Some(StoryId::Notes)),
            b.cmd(Cmd::ViewAnnotations)
                .checked(cx.pane == Some(StoryId::Annotations)),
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
    let mut menu = Menu {
        title: "Insert".into(),
        items: vec![
            b.item("Break", Action::None).submenu(Menu {
                title: "Break".into(),
                items: vec![
                    b.cmd(Cmd::PageBreak),
                    b.cmd(Cmd::ColumnBreak),
                    sep(),
                    b.cmd(Cmd::SectionBreakNextPage),
                    b.cmd(Cmd::SectionBreakContinuous),
                    b.cmd(Cmd::SectionBreakOddPage),
                    b.cmd(Cmd::SectionBreakEvenPage),
                ],
            }),
            b.cmd(Cmd::InsertTable),
            b.cmd(Cmd::InsertFootnote),
            b.item("Comments", Action::None).submenu(Menu {
                title: "Comments".into(),
                items: vec![
                    b.cmd(Cmd::InsertAnnotation),
                    b.cmd(Cmd::ReplyToAnnotation),
                    b.cmd_as(v.resolve_comment_label(), Cmd::ResolveAnnotation),
                    b.cmd(Cmd::DeleteAnnotation),
                ],
            }),
            sep(),
            b.cmd(Cmd::InsertDate),
            b.cmd(Cmd::InsertTime),
            b.cmd(Cmd::InsertPageNumber),
            b.cmd(Cmd::InsertPageCount),
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            b.cmd(Cmd::NonbreakingSpace),
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            b.cmd(Cmd::NonbreakingHyphen),
            b.cmd(Cmd::OptionalHyphen),
            sep(),
            b.cmd(Cmd::IndexEntry),
            b.cmd(Cmd::InsertIndex),
            b.cmd(Cmd::TocEntry),
            b.cmd(Cmd::InsertToc),
            sep(),
            b.cmd(Cmd::InsertCitation),
            b.cmd(Cmd::ManageSources),
            b.cmd(Cmd::InsertBibliography),
            b.cmd(Cmd::UpdateBibliography),
            b.cmd(Cmd::ConvertCitationsToText),
            sep(),
            b.cmd(Cmd::InsertFrame),
            b.cmd(Cmd::InsertPicture),
            b.cmd(Cmd::DropCap),
        ],
    };
    if v.uses_zotero() {
        // After Quill's own citation commands, which end four from the end.
        let at = menu.items.len() - 4;
        menu.items.insert(at, zotero_menu(b));
    }
    menu
}

/// Insert > Zotero.
fn zotero_menu(b: &mut Builder) -> Item {
    let items = vec![
        b.cmd(Cmd::ZoteroCitation),
        b.cmd(Cmd::ZoteroBibliography),
        Item::separator(),
        b.cmd(Cmd::ZoteroRefresh),
        b.cmd(Cmd::ZoteroPreferences),
        b.cmd(Cmd::ZoteroUnlink),
    ];
    let title = String::from("Zotero");
    b.item("Zotero", Action::None)
        .submenu(Menu { title, items })
}

/// Format: character, paragraph and document formatting, and tables.
fn format_menu(b: &mut Builder, v: &DocView) -> Menu {
    let sep = Item::separator;
    let mut highlight = Item::new("Highlight", 0);
    highlight.submenu = Some(highlight_menu(b, v));
    Menu {
        title: "Format".into(),
        items: vec![
            b.cmd(Cmd::CharacterDialog),
            highlight,
            b.cmd(Cmd::ParagraphDialog),
            b.cmd(Cmd::BulletsAndNumbering),
            b.cmd(Cmd::StyleDialog),
            b.cmd(Cmd::ColumnsDialog),
            b.cmd(Cmd::SectionDialog),
            b.cmd(Cmd::BorderDialog),
            b.cmd(Cmd::PageBordersDialog),
            sep(),
            b.cmd(Cmd::TableProperties),
            b.cmd(Cmd::TableLayout),
            b.cmd(Cmd::SelectTable),
            table_insert_menu(b),
            table_delete_menu(b),
            b.cmd(Cmd::MergeCells),
            b.cmd(Cmd::SplitCell),
            b.cmd(Cmd::FrameDialog),
            b.cmd(Cmd::PictureProperties),
            sep(),
            b.cmd(Cmd::RevertToStyle),
            b.cmd(Cmd::ClearFormatting),
            sep(),
            b.cmd(Cmd::ChangeCase),
        ],
    }
}

/// Tools: proofing, tracked changes, and Renumber, Sort and Calculate.
fn tools_menu(b: &mut Builder, v: &DocView) -> Menu {
    let sep = Item::separator;
    let mut items = vec![b.cmd(Cmd::Spelling)];
    // Left out where there is no grammar checker (see `is_it_available_for_this_os`).
    items.extend(b.cmd_if_available(Cmd::Grammar));
    items.extend([
        b.cmd(Cmd::Thesaurus),
        b.cmd(Cmd::Hyphenation),
        #[cfg(target_os = "macos")]
        b.item("Read Aloud", Action::ReadAloud),
        #[cfg(target_os = "macos")]
        b.item("Stop Reading", Action::StopReading),
        sep(),
        b.cmd(Cmd::TrackChanges).checked(v.doc.props.track_changes),
        b.cmd(Cmd::ReviewChanges),
        b.cmd(Cmd::AcceptAllChanges),
        b.cmd(Cmd::RejectAllChanges),
        sep(),
        b.cmd(Cmd::Renumber),
        b.cmd(Cmd::Sort),
        b.cmd(Cmd::Calculate),
    ]);
    Menu {
        title: "Tools".into(),
        items,
    }
}

/// Window: the clipboard, window commands and the open windows.
fn window_menu(b: &mut Builder, cx: &MenuContext) -> Menu {
    let sep = Item::separator;
    let mut window_items = vec![
        b.cmd(Cmd::ShowClipboard),
        #[cfg(target_os = "macos")]
        b.item("Size To…", Action::SizeWindow),
        #[cfg(target_os = "macos")]
        b.item("Move To…", Action::MoveWindow),
        b.cmd(Cmd::SplitWindow),
        b.cmd(Cmd::NewWindow),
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
        b.cmd(Cmd::InsertRowAbove),
        b.cmd(Cmd::InsertRowBelow),
        b.cmd(Cmd::InsertColumnLeft),
        b.cmd(Cmd::InsertColumnRight),
        b.cmd(Cmd::InsertCellBefore),
        b.cmd(Cmd::InsertCellAfter),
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
        b.cmd(Cmd::DeleteRows),
        b.cmd(Cmd::DeleteColumns),
        b.cmd(Cmd::DeleteCells),
    ];
    let menu = Menu {
        title: "Delete".into(),
        items,
    };
    b.item("Delete", Action::None).submenu(menu)
}

/// Editing actions at the current selection/insertion point.
pub fn context_menu(view: &DocView, can_paste: bool, can_paste_text: bool) -> (Menu, Vec<Action>) {
    let mut b = Builder {
        actions: vec![Action::None],
    };
    let selected = !view.sel.is_empty();
    let picture = view.selected_editable_picture().is_some();
    // Breaks can't go inside a table, so a table cell's menu leaves them out.
    let in_table = view.current_pap().in_table;
    let insert = Menu {
        title: "Insert".into(),
        items: vec![
            b.cmd(Cmd::InsertTable),
            Item::separator(),
            b.cmd(Cmd::InsertPicture),
            Item::separator(),
            b.cmd(Cmd::PageBreak),
            b.cmd(Cmd::ColumnBreak),
            Item::separator(),
            b.cmd(Cmd::SectionBreakNextPage),
            b.cmd(Cmd::SectionBreakContinuous),
            b.cmd(Cmd::SectionBreakOddPage),
            b.cmd(Cmd::SectionBreakEvenPage),
        ],
    };
    let mut toc_items = Vec::new();
    context_toc_and_note_items(&mut b, view, &mut toc_items);
    context_picture_and_link_items(&mut b, view, &mut toc_items, selected, picture);
    // The system's Look Up for the word here, first, as Mac apps put it.
    #[cfg(target_os = "macos")]
    context_look_up_item(&mut b, view, &mut toc_items);
    if in_table {
        context_table_items(&mut b, view, &mut toc_items);
    }
    context_other_items(&mut b, view, &mut toc_items);
    let mut menu = Menu {
        title: String::new(),
        items: toc_items
            .into_iter()
            .chain([
                b.cmd(Cmd::Cut),
                b.cmd(Cmd::Copy),
                b.cmd(Cmd::Paste).enabled(can_paste),
                b.cmd(Cmd::PasteText).enabled(can_paste_text),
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
            .chain([b.cmd(Cmd::CharacterDialog), b.cmd(Cmd::ParagraphDialog)])
            .collect(),
    };
    if picture {
        menu.items.push(Item::separator());
        menu.items.push(b.cmd(Cmd::PictureProperties));
        menu.items.push(b.cmd(Cmd::PictureMetadata));
    }
    let available = view.availability();
    grey_unavailable(&mut menu.items, &b.actions, &available);
    (menu, b.actions)
}

/// In a table of contents: update it, or turn it into ordinary text. On a
/// citation: change it or its source. By an annotation: reply, resolve or
/// delete it.
fn context_toc_and_note_items(b: &mut Builder, view: &DocView, items: &mut Vec<Item>) {
    let toc = view
        .doc
        .existing_toc()
        .filter(|range| range.contains(&view.sel.start().para))
        .map(|_| view.doc.props.live_toc.is_some());
    if view.in_word_toc() {
        items.push(b.cmd(Cmd::UpdateToc));
        items.push(Item::separator());
    } else if let Some(live) = toc {
        items.push(b.cmd(Cmd::UpdateToc));
        if live {
            items.push(b.cmd(Cmd::MakeTocEditable));
        }
        items.push(Item::separator());
    }
    if let Some((id, _)) = view.citation_here() {
        items.push(b.edit_cmd(Cmd::InsertCitation));
        items.push(edit_source_item(b, view, id));
        items.push(b.cmd(Cmd::ConvertCitationToText));
        items.push(Item::separator());
    }
    let zotero = view
        .doc
        .zotero_field_near(quill_core::StoryId::Main, view.sel.focus);
    if !view.in_pane && zotero.is_some() && Cmd::ZoteroCitation.is_it_available_for_this_os() {
        items.push(b.cmd_as("Edit in Zotero\u{2026}", Cmd::ZoteroCitation));
        items.push(Item::separator());
    }
    if view.annotation_here().is_some() {
        items.push(b.cmd(Cmd::ReplyToAnnotation));
        items.push(b.cmd_as(view.resolve_comment_label(), Cmd::ResolveAnnotation));
        items.push(b.cmd(Cmd::DeleteAnnotation));
        items.push(Item::separator());
    }
}

/// On a picture: its size and crop. On a link: change it or take it off.
/// On other selected text: make one. A selection that runs past a link is
/// new text for the dialog, but Remove Link still takes off what it holds.
fn context_picture_and_link_items(
    b: &mut Builder,
    view: &DocView,
    items: &mut Vec<Item>,
    selected: bool,
    picture: bool,
) {
    if picture {
        let cropping = view.cropping_in_place();
        items.push(b.cmd(Cmd::CropInPlace).checked(cropping));
        items.push(b.cmd(Cmd::ResizeInPlace).checked(!cropping));
        items.push(Item::separator());
    }
    if view.link_target().link != 0 {
        items.push(b.edit_cmd(Cmd::Hyperlink));
        items.push(b.cmd(Cmd::RemoveHyperlink));
        items.push(Item::separator());
    } else if selected && view.selected_cells().is_none() {
        items.push(b.cmd(Cmd::Hyperlink));
        if view.has_link() {
            items.push(b.cmd(Cmd::RemoveHyperlink));
        }
        items.push(Item::separator());
    }
}

/// The system's Look Up for the word here, first, as Mac apps put it.
#[cfg(target_os = "macos")]
fn context_look_up_item(b: &mut Builder, view: &DocView, items: &mut Vec<Item>) {
    if let Some((s, e)) = view.word_at_caret() {
        let word = &view.doc.main.paras[s.para].text[s.offset..e.offset];
        let short: String = word.chars().take(30).collect();
        items.insert(
            0,
            b.cmd_as(format!("Look Up \u{201c}{short}\u{201d}"), Cmd::LookUp),
        );
        items.insert(1, Item::separator());
    }
}

/// In a table: add a row or a column next to the selected cells, merge or
/// split, borders, properties and cell alignment.
fn context_table_items(b: &mut Builder, view: &DocView, items: &mut Vec<Item>) {
    items.push(table_insert_menu(b));
    items.push(table_delete_menu(b));
    if view.can(Cmd::MergeCells) {
        items.push(b.cmd(Cmd::MergeCells));
    }
    items.push(b.cmd(Cmd::SplitCell));
    items.push(b.cmd(Cmd::BorderCells));
    items.push(b.cmd(Cmd::TableProperties));
    items.push(Item::separator());
    let now = view.cell_alignment();
    let align_items = quill_view::docview::CELL_ALIGNMENTS
        .iter()
        .enumerate()
        .map(|(i, &(name, v, h))| {
            b.item(name, Action::CellAlign(i))
                .checked(now == Some((v, h)))
        })
        .collect();
    let align = Menu {
        title: "Cell Alignment".into(),
        items: align_items,
    };
    items.push(b.item("Cell Alignment", Action::None).submenu(align));
    items.push(Item::separator());
}

/// Table conversion, section break kinds and the list submenu, each put in
/// front of the items when the insertion point is there.
fn context_other_items(b: &mut Builder, view: &DocView, items: &mut Vec<Item>) {
    // Selected tab or comma separated lines can become a table.
    if quill_view::docview::table_edit::convert_plan(view).is_some() {
        items.push(b.cmd(Cmd::ConvertToTable));
        items.push(Item::separator());
    }
    // On a section break mark: the kinds it can be, the current one checked.
    if view.break_menu {
        let now = view.doc.section_props_at(view.sel.focus.para).start;
        use quill_core::SectionStart::*;
        let kinds = [
            (Cmd::ChangeBreakNextPage, NewPage),
            (Cmd::ChangeBreakContinuous, NoBreak),
            (Cmd::ChangeBreakOddPage, OddPage),
            (Cmd::ChangeBreakEvenPage, EvenPage),
        ];
        let mut break_items: Vec<Item> = kinds
            .iter()
            .map(|&(cmd, start)| b.cmd(cmd).checked(now == start))
            .collect();
        break_items.push(Item::separator());
        items.splice(0..0, break_items);
    }
    if view.in_list() {
        let mut list = vec![b.cmd(Cmd::BulletsAndNumbering), Item::separator()];
        if view.in_numbered_list() {
            list.push(b.cmd(Cmd::RestartNumbering));
            list.push(b.cmd(Cmd::ContinueNumbering));
            list.push(b.cmd(Cmd::SetNumberingValue));
        }
        list.push(b.cmd(if view.list_is_numbered() {
            Cmd::ListToBulleted
        } else {
            Cmd::ListToNumbered
        }));
        list.push(Item::separator());
        items.splice(0..0, list);
    }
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

/// The menu of the arrow beside the ribbon's Paste: the other ways to paste.
pub fn paste_popup(view: &DocView, can_paste: bool, can_paste_text: bool) -> (Menu, Vec<Action>) {
    let mut b = Builder {
        actions: vec![Action::None],
    };
    let mut items = vec![
        b.cmd(Cmd::PasteSpecial).enabled(can_paste),
        b.cmd(Cmd::PasteText).enabled(can_paste_text),
    ];
    grey_unavailable(&mut items, &b.actions, &view.availability());
    let title = String::new();
    (Menu { title, items }, b.actions)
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

/// The colors to highlight text in, with the selection's checked.
fn highlight_menu(b: &mut Builder, v: &DocView) -> Menu {
    let current = v.current_chp().highlight;
    let mut choice = |name: &str, color| {
        b.item(name, Action::Highlight(color))
            .checked(current == color)
    };
    let mut items = vec![choice("None", None), Item::separator()];
    let colors = quill_core::props::highlight_choices();
    items.extend(colors.iter().map(|(_, name, c)| choice(name, Some(*c))));
    Menu {
        title: String::new(),
        items,
    }
}

/// The ribbon's highlight popup.
pub fn highlight_popup(cx: &MenuContext) -> (Menu, Vec<Action>) {
    let mut b = Builder {
        actions: vec![Action::None],
    };
    let menu = highlight_menu(&mut b, cx.view);
    (menu, b.actions)
}

/// The ruler's style popup: styles in use in the document plus Normal and
/// the headings, as the original lists "document styles".
pub fn style_popup(cx: &MenuContext) -> (Menu, Vec<Action>) {
    let mut b = Builder {
        actions: vec![Action::None],
    };
    let doc = &cx.view.doc;
    let current = cx.view.current_pap().style;
    // The same styles the Stylesheet palette lists for this document.
    let mut used = crate::document_styles::paragraph_styles(doc, Some(current));
    // No Style first, Normal next, then the rest by name.
    used.retain(|&id| id != 0);
    used.sort_by_key(|&id| doc.styles.get(id).display_name().to_lowercase());
    used.dedup();
    used.insert(0, 0);
    let mut items = vec![
        b.item("No Style", Action::NoStyle),
        b.item(Cmd::ClearFormatting.name(), Action::ClearFormatting),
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
    use quill_core::{Position, Selection};

    #[test]
    fn context_menu_offers_table_changes_and_merge_with_cells_selected() {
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
        use quill_core::Link;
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
        let target = quill_view::docview::LinkTarget {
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
        let mut clip = quill_view::docview::Clipboard::without_system();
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
            show_ruler: true,
            pane: None,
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
            show_ruler: true,
            pane: None,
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
            show_ruler: true,
            pane: None,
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

    /// A menu item shows its command's key from `shortcut_label`, the one
    /// table that tooltips and `every_shown_shortcut_runs_its_command` read,
    /// so no menu can show a key that the rest do not.
    #[test]
    fn menu_items_show_their_commands_own_shortcuts() {
        fn check(items: &[Item], actions: &[Action], path: &str) {
            for it in items {
                if let Some(Action::Cmd(cmd)) = actions.get(it.id as usize)
                    && !it.key.is_empty()
                {
                    assert_eq!(it.key, shortcut_label(*cmd), "{path} > {}", it.label);
                }
                if let Some(sub) = &it.submenu {
                    check(&sub.items, actions, &format!("{path} > {}", it.label));
                }
            }
        }
        let view = DocView::new(quill_core::Document::new(), String::new());
        let cx = MenuContext {
            view: &view,
            main: &view,
            font_families: &[],
            show_ruler: true,
            pane: None,
            full_screen: false,
            recent: &[],
            windows: &[],
        };
        let (menus, actions) = build_menus(&cx);
        for m in &menus {
            check(&m.items, &actions, &m.title);
        }
        // The keys moved out of menu overrides are shown everywhere now.
        for cmd in [
            Cmd::PageBreak,
            Cmd::ColumnBreak,
            Cmd::ViewFootnotes,
            Cmd::Preferences,
        ] {
            assert!(!shortcut_label(cmd).is_empty(), "{cmd:?}");
        }
    }

    #[test]
    fn the_licenses_item_sits_under_about_in_the_help_or_application_menu() {
        let view = DocView::new(quill_core::Document::new(), String::new());
        let cx = MenuContext {
            view: &view,
            main: &view,
            font_families: &[],
            show_ruler: true,
            pane: None,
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
        // Windows has Help itself above them.
        let about = actions_in_menu
            .iter()
            .position(|a| *a == Action::About)
            .unwrap();
        if cfg!(target_os = "macos") {
            assert_eq!(about, 0);
        }
        assert_eq!(actions_in_menu[about + 1], Action::Licenses);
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
            show_ruler: true,
            pane: None,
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
    fn recent_documents_are_paths_in_a_clearable_submenu() {
        let view = DocView::new(quill_core::Document::new(), String::new());
        let recent = vec![PathBuf::from("/Documents/First.qwp")];
        let cx = MenuContext {
            view: &view,
            main: &view,
            font_families: &[],
            show_ruler: true,
            pane: None,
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
            show_ruler: true,
            pane: None,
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
    fn tools_menu_names_come_from_the_name_table_and_grammar_follows_the_platform() {
        let view = DocView::new(quill_core::Document::new(), String::new());
        let (menus, actions) = build_menus(&MenuContext {
            view: &view,
            main: &view,
            font_families: &[],
            show_ruler: true,
            pane: None,
            full_screen: false,
            recent: &[],
            windows: &[],
        });
        let tools = menus.iter().find(|menu| menu.title == "Tools").unwrap();
        for item in tools.items.iter().filter(|item| !item.separator) {
            if let Action::Cmd(cmd) = actions[item.id as usize] {
                assert_eq!(item.label, cmd.name(), "{cmd:?}");
            }
        }
        let grammar = tools
            .items
            .iter()
            .any(|item| item.label == "Check Grammar…");
        assert_eq!(grammar, cfg!(target_os = "macos"));
        assert_eq!(grammar, Cmd::Grammar.is_it_available_for_this_os());
    }

    #[test]
    fn view_menu_uses_the_page_fit_zoom_actions() {
        let view = DocView::new(quill_core::Document::new(), String::new());
        let (menus, actions) = build_menus(&MenuContext {
            view: &view,
            main: &view,
            font_families: &[],
            show_ruler: true,
            pane: None,
            full_screen: false,
            recent: &[],
            windows: &[],
        });
        let menu = menus.iter().find(|menu| menu.title == "View").unwrap();
        for (label, cmd) in [
            ("Fill Vertically", Cmd::ZoomFillVertical),
            ("Fill Horizontally", Cmd::ZoomFillHorizontal),
        ] {
            let item = menu.items.iter().find(|item| item.label == label).unwrap();
            assert_eq!(actions[item.id as usize], Action::Cmd(cmd));
        }
    }

    #[test]
    fn insert_has_a_zotero_menu_only_for_those_who_use_it() {
        let view = DocView::new(quill_core::Document::new(), String::new());
        let labels = || {
            let mut b = Builder {
                actions: Vec::new(),
            };
            let menu = insert_menu(&mut b, &view);
            let names = menu.items.into_iter().map(|i| i.label);
            names.collect::<Vec<_>>()
        };
        let without = labels();
        assert!(!without.contains(&"Zotero".to_string()));
        quill_base::settings::update(|s| s.use_zotero = true);
        let with = labels();
        quill_base::settings::update(|s| *s = quill_base::settings::Settings::default());
        assert_eq!(with.len(), without.len() + 1);
        let at = with.iter().position(|l| l == "Zotero").unwrap();
        assert_eq!(with[at - 1], Cmd::ConvertCitationsToText.name());
    }

    #[test]
    fn format_opens_the_style_chooser_and_view_toggles_the_palette() {
        let view = DocView::new(quill_core::Document::new(), String::new());
        let cx = MenuContext {
            view: &view,
            main: &view,
            font_families: &[],
            show_ruler: true,
            pane: None,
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
            action("Format", "Stylesheet…"),
            Some(Action::Cmd(Cmd::StyleDialog))
        );
        assert_eq!(
            action("View", "Stylesheets"),
            Some(Action::Cmd(Cmd::ShowStylesheets))
        );
        assert_eq!(action("Window", "Style Sheets"), None);
        assert_eq!(action("Window", "Stylesheet"), None);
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

    #[test]
    fn every_menu_command_is_greyed_exactly_when_the_table_says() {
        // Plain text, with and without a selection, and nothing to undo,
        // repeat, merge or review.
        let doc = quill_core::text::from_plain_text("Words here");
        let mut view = DocView::new(doc, String::new());
        for selected in [false, true] {
            view.sel = if selected {
                quill_core::Selection::new(
                    quill_core::Position::new(0, 0),
                    quill_core::Position::new(0, 5),
                )
            } else {
                quill_core::Selection::caret(quill_core::Position::new(0, 0))
            };
            let cx = MenuContext {
                view: &view,
                main: &view,
                font_families: &[],
                show_ruler: true,
                pane: None,
                full_screen: false,
                recent: &[],
                windows: &[],
            };
            let (menus, actions) = build(&cx);
            let available = view.availability();
            fn walk(items: &[Item], actions: &[Action], check: &mut dyn FnMut(&Item, Cmd)) {
                for item in items {
                    if let Some(Action::Cmd(cmd)) = actions.get(item.id as usize) {
                        check(item, *cmd);
                    }
                    if let Some(sub) = &item.submenu {
                        walk(&sub.items, actions, check);
                    }
                }
            }
            let mut seen = 0;
            for menu in &menus {
                walk(&menu.items, &actions, &mut |item, cmd| {
                    seen += 1;
                    assert_eq!(item.enabled, available.can(cmd), "{} ({cmd:?})", item.label);
                });
            }
            assert!(seen > 50);
            // The cases a Word user notices first.
            assert_eq!(available.can(Cmd::Cut), selected);
            assert_eq!(available.can(Cmd::ChangeCase), selected);
            assert!(!available.can(Cmd::Undo) && !available.can(Cmd::Repeat));
            assert!(!available.can(Cmd::UpdateToc));
            assert!(!available.can(Cmd::NextChange) && !available.can(Cmd::AcceptAllChanges));
            assert!(!available.can(Cmd::TableProperties) && !available.can(Cmd::MergeCells));
            assert!(available.can(Cmd::Paste) && available.can(Cmd::Bold));
        }
    }

    #[test]
    fn the_context_menu_greys_from_the_same_table() {
        let view = DocView::new(quill_core::text::from_plain_text("Words"), String::new());
        let (menu, actions) = context_menu(&view, true, true);
        let cut = menu
            .items
            .iter()
            .find(|i| actions[i.id as usize] == Action::Cmd(Cmd::Cut))
            .expect("Cut");
        assert!(!cut.enabled, "nothing is selected");
        let (menu, actions) = context_menu(&view, false, false);
        let paste = menu
            .items
            .iter()
            .find(|i| actions[i.id as usize] == Action::Cmd(Cmd::Paste))
            .expect("Paste");
        assert!(!paste.enabled, "the clipboard is empty");
    }

    #[test]
    fn help_ends_the_menu_bar_with_the_guide_and_where_to_report() {
        let view = DocView::new(quill_core::Document::new(), String::new());
        let cx = MenuContext {
            view: &view,
            main: &view,
            font_families: &[],
            show_ruler: true,
            pane: None,
            full_screen: false,
            recent: &[],
            windows: &[],
        };
        let (menus, actions) = build(&cx);
        let help = menus.last().unwrap();
        assert_eq!(help.title, "Help");
        let action = |label: &str| {
            help.items
                .iter()
                .find(|i| i.label == label)
                .map(|i| actions[i.id as usize].clone())
        };
        if Cmd::Help.is_it_available_for_this_os() {
            assert_eq!(action(app_text!("", " Help")), Some(Action::Cmd(Cmd::Help)));
            let item = help
                .items
                .iter()
                .find(|i| i.label == app_text!("", " Help"))
                .unwrap();
            assert_eq!(item.key, "F1");
            assert_eq!(
                action("Report a Problem…"),
                Some(Action::OpenPage(REPORT_PAGE))
            );
        }
        assert!(HELP_PAGE.contains(env!("CARGO_PKG_VERSION")));
        // About lives in the application menu on the Mac, in Help elsewhere.
        let about = action(app_text!("About ", "…"));
        assert_eq!(about.is_some(), !cfg!(target_os = "macos"));
    }

    /// "Before", then a 2 by 2 table.
    fn table_view() -> DocView {
        let mut v = DocView::new(quill_core::Document::new(), "t".into());
        v.type_text("Before");
        let mut clip = quill_view::docview::Clipboard::without_system();
        v.exec(Cmd::NewParagraph, false, &mut clip);
        v.doc
            .insert_table(StoryId::Main, Position::new(1, 0), 2, 2, 1440);
        v
    }

    #[test]
    fn a_selected_table_has_no_hyperlink_in_its_context_menu() {
        let mut clip = quill_view::docview::Clipboard::without_system();
        let mut v = table_view();
        v.sel = Selection::caret(Position::new(2, 0));
        v.exec(Cmd::SelectTable, false, &mut clip);
        let (menu, _) = context_menu(&v, false, false);
        assert!(!menu.items.iter().any(|i| i.label.starts_with("Hyperlink")));
        assert!(
            menu.items
                .iter()
                .any(|i| i.label.starts_with("Borders and"))
        );
    }

    #[test]
    fn insert_in_the_context_menu_is_the_tables_inside_a_cell() {
        let mut v = table_view();
        v.sel = Selection::caret(Position::new(1, 0));
        // In a cell, Insert is the table's: no breaks.
        let insert = |v: &DocView| {
            let (menu, _) = context_menu(v, false, false);
            let item = menu
                .items
                .into_iter()
                .find(|i| i.label == "Insert")
                .unwrap();
            let items = item.submenu.unwrap().items;
            items.into_iter().map(|i| i.label).collect::<Vec<_>>()
        };
        assert_eq!(insert(&v)[0], "Row Above");
        v.sel = Selection::caret(Position::new(0, 1));
        // Outside a table: Table, Picture and Page Break, with dividers.
        assert_eq!(insert(&v)[0], "Table\u{2026}");
        assert_eq!(insert(&v)[2], "Picture\u{2026}");
        assert_eq!(insert(&v)[4], "Page Break");
    }

    #[test]
    fn a_selected_picture_has_all_its_commands_in_the_context_menu() {
        let mut doc = quill_core::Document::new();
        let chp = doc.main.paras[0].mark_chp;
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend_from_slice(&[0, 0, 0, 40, 0, 0, 0, 20, 8, 2, 0, 0, 0, 1, 2, 3, 4]);
        let pic = quill_core::Picture::from_bytes(png).unwrap();
        doc.insert_picture(StoryId::Main, Position::new(0, 0), pic, chp);
        let mut v = DocView::new(doc, "t".into());
        v.sel = Selection::new(
            Position::new(0, 0),
            Position::new(0, quill_core::para::chars::OBJECT.len_utf8()),
        );
        // The ribbon has no Picture tab, so the context menu has all of a
        // picture's commands.
        let (menu, actions) = context_menu(&v, false, false);
        for cmd in [
            Cmd::CropInPlace,
            Cmd::ResizeInPlace,
            Cmd::PictureProperties,
            Cmd::PictureMetadata,
        ] {
            let action = quill_base::action::Action::Cmd(cmd);
            let item = menu.items.iter().find(|i| actions[i.id as usize] == action);
            assert!(item.is_some_and(|i| i.enabled), "{cmd:?}");
        }
    }

    #[test]
    fn the_break_mark_menu_checks_the_kind_of_break_it_is() {
        let mut v = DocView::new(quill_core::Document::new(), "T".into());
        let mut clip = quill_view::docview::Clipboard::without_system();
        v.type_text("Head");
        v.exec(Cmd::SectionBreakNextPage, false, &mut clip);
        v.type_text("Body");
        v.sel = Selection::caret(Position::new(1, 0));
        v.break_menu = true;
        let (menu, _) = context_menu(&v, false, false);
        let checked: Vec<_> = menu
            .items
            .iter()
            .filter(|i| i.checked)
            .map(|i| i.label.clone())
            .collect();
        assert_eq!(checked, ["Next Page"]);
    }

    #[test]
    fn the_highlight_menu_checks_the_color_the_text_has() {
        let checked = |menu: &Menu| -> Vec<String> {
            let on = menu.items.iter().filter(|i| i.checked);
            on.map(|i| i.label.clone()).collect()
        };
        let mut view = DocView::new(quill_core::text::from_plain_text("Words"), String::new());
        view.sel = Selection::new(Position::new(0, 0), Position::new(0, 5));
        for (color, name) in [
            (None, "None"),
            (Some(quill_core::Rgb(0x00FFFF)), "Turquoise"),
        ] {
            view.set_highlight(color);
            let mut b = Builder {
                actions: vec![Action::None],
            };
            let menu = highlight_menu(&mut b, &view);
            assert_eq!(checked(&menu), [name]);
            let item = menu.items.iter().find(|i| i.label == name).unwrap();
            assert!(b.actions[item.id as usize] == Action::Highlight(color));
        }
    }
}
