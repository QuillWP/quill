//! Dialog construction and state, and the dispatch of what happens in a
//! dialog to its handler.

use super::{Env, WinState};
use crate::format_dialogs;
use crate::format_dialogs::Which;
use quill_view::docview::{Clipboard, DialogId};
use quill_widgets::dialog::{DKey, Dialog, Outcome};

mod colors;
mod forms;
mod language;
mod merge;
mod objects;
mod search;
mod sources;
mod styles;
mod tools;

impl WinState {
    /// The paragraph style editor on style `id`, or on a new style.
    pub(super) fn open_style_editor(&mut self, id: Option<quill_core::props::StyleId>) {
        let (d, st) = crate::style_dialog::editor(&self.view, &self.font_families, id);
        self.dialogs.push((Which::Style(st), d));
    }

    /// The character style editor, from the Stylesheet list: on style `id`,
    /// or a new style.
    pub(super) fn open_character_editor(&mut self, id: Option<u16>) {
        let editor = crate::character_style_dialog::editor(&self.view, &self.font_families, id);
        self.dialogs.push((Which::CharacterStyleEdit(id), editor));
    }

    /// Delete paragraph style `id`. When paragraphs use it, ask first what
    /// they become.
    pub(super) fn delete_style_asking(&mut self, id: quill_core::props::StyleId) {
        if let Some((d, choices)) = crate::style_dialog::delete_from_list(&mut self.view, id) {
            self.dialogs.push((Which::DeleteStyle { id, choices }, d));
        } else {
            self.refresh_style_list(None);
        }
    }

    /// Bring the Stylesheet list up to date when it is in front,
    /// after a style was made, changed or deleted above it.
    pub(super) fn refresh_style_list(&mut self, keep: Option<crate::styles_palette::Entry>) {
        let view = &self.view;
        if let Some((Which::ParagraphStyles(st), d)) = self.dialogs.last_mut() {
            crate::style_dialog::refresh_list(st, d, view, keep);
        }
    }

    /// Bring the source lists up to date after a source was added, changed
    /// or deleted, choosing the one tagged `keep`.
    pub(super) fn refresh_source_lists(&mut self, keep: Option<&str>) {
        let view = &self.view;
        for (which, d) in &mut self.dialogs {
            match which {
                Which::ManageSources => crate::source_dialogs::refresh_manage(d, view, keep),
                Which::Citation(st) => crate::source_dialogs::refresh_citation(st, d, view, keep),
                _ => {}
            }
        }
    }

    /// Open one of the original's dialogs over this window.
    pub fn open_dialog(&mut self, id: DialogId, env: &Env) {
        #[cfg(target_os = "macos")]
        if id == DialogId::Grammar {
            self.focus_main();
        }
        if matches!(id, DialogId::ReviewChanges) {
            self.focus_main();
        }
        self.menu = None;
        self.font_names = env.font_names.to_vec();
        self.font_families = env.font_families.to_vec();
        // One modeless window at a time: a new one takes the old one's place.
        if is_modeless(id) {
            self.dialogs.retain(|(_, d)| !d.modeless);
        }
        if let Some(r) = self.language_tool(id) {
            match r {
                Ok((d, which)) => self.dialogs.push((which, d)),
                Err(m) => self.alert(m, format_dialogs::Alert::Info),
            }
            return;
        }
        if let Some((d, which)) = self.build_dialog(id, env) {
            self.dialogs.push((which, d));
        }
    }

    /// The language tools start from the text, or say why they cannot.
    /// `None` for any other dialog.
    fn language_tool(&mut self, id: DialogId) -> Option<Result<(Dialog, Which), &'static str>> {
        use crate::lang_dialogs as lang;
        match id {
            #[cfg(target_os = "macos")]
            DialogId::Grammar => {
                Some(lang::grammar(&mut self.view).map(|(d, s)| (d, Which::Grammar(s))))
            }
            DialogId::Spelling => {
                Some(lang::spelling(&mut self.view).map(|(d, s)| (d, Which::Spelling(s))))
            }
            DialogId::Hyphenation => {
                Some(lang::hyphenation(&mut self.view).map(|(d, s)| (d, Which::Hyphenation(s))))
            }
            #[cfg(not(target_os = "macos"))]
            DialogId::Thesaurus => {
                Some(lang::thesaurus(&mut self.view).map(|(d, s)| (d, Which::Thesaurus(s))))
            }
            _ => None,
        }
    }

    /// Makes the dialog `id` and what it needs to remember, or `None` when
    /// there is nothing to open (a message was shown, or the dialog already
    /// there was switched).
    fn build_dialog(&mut self, id: DialogId, env: &Env) -> Option<(Dialog, Which)> {
        Some(match id {
            DialogId::Find | DialogId::Replace => return self.find_dialog(id),
            DialogId::GoTo => (crate::find_dialog::go_to(&self.view), Which::GoTo),
            DialogId::Grep => {
                let (d, st) = crate::advanced_dialog::grep(&self.view);
                (d, Which::Grep(st))
            }
            DialogId::RegexSearch => (
                crate::advanced_dialog::regex_search(false),
                Which::RegexSearch(false),
            ),
            DialogId::Sed => (crate::advanced_dialog::sed(), Which::Sed(0)),
            DialogId::ChangeCase => (crate::tool_dialogs::change_case(), Which::ChangeCase),
            DialogId::Footnote => (crate::tool_dialogs::footnote(), Which::Footnote),
            DialogId::Hyperlink => {
                let (d, st) = crate::link_dialog::dialog(&self.view);
                (d, Which::Hyperlink(st))
            }
            DialogId::Picture => {
                let (at, picture) = self.view.selected_picture_copy()?;
                let (d, st) = crate::picture_dialog::dialog(at, picture);
                (d, Which::Picture(st))
            }
            DialogId::PictureMetadata => {
                let (at, picture) = self.view.selected_picture_copy()?;
                let d = crate::picture_dialog::text_dialog(&picture);
                (d, Which::PictureText((at, picture)))
            }
            DialogId::Toc
            | DialogId::Index
            | DialogId::Document
            | DialogId::PageSetup
            | DialogId::Section
            | DialogId::Columns
            | DialogId::PageBorders => self.page_dialog(id)?,
            DialogId::Citation
            | DialogId::CitationSource
            | DialogId::Sources
            | DialogId::Bibliography
                if self.main_document_needed() =>
            {
                return None;
            }
            DialogId::Citation
            | DialogId::CitationSource
            | DialogId::Sources
            | DialogId::Bibliography => return self.citation_dialog(id),
            DialogId::Renumber => (crate::tool_dialogs::renumber(), Which::Renumber),
            DialogId::SetNumberingValue => (
                crate::tool_dialogs::numbering_value(&self.view),
                Which::SetNumberingValue,
            ),
            DialogId::BulletsAndNumbering => {
                let (d, st) = crate::list_dialog::dialog(&self.view);
                (d, Which::Lists(st))
            }
            DialogId::PasteSpecial => {
                // Which forms to offer depends on the clipboard, which only
                // the caller has: see `open_dialog_with_clipboard`.
                debug_assert!(false, "open Paste Special with open_dialog_with_clipboard");
                return None;
            }
            DialogId::ShowClipboard => (
                crate::tool_dialogs::clipboard(),
                Which::Clipboard(String::new()),
            ),
            DialogId::Frame => (crate::frame_dialog::frame(&self.view), Which::Frame),
            DialogId::ReviewChanges => (
                crate::review_dialog::dialog(&self.view),
                Which::ReviewChanges,
            ),
            DialogId::DropCap => (
                crate::frame_dialog::drop_cap(&self.view, env.font_names),
                Which::DropCap,
            ),
            DialogId::Character => format_dialogs::character(&self.view, env.font_families),
            DialogId::Paragraph => format_dialogs::paragraph(&self.view),
            DialogId::SummaryInfo => format_dialogs::summary_info(&self.view),
            DialogId::Border
            | DialogId::BorderCells
            | DialogId::BorderTable
            | DialogId::InsertTable
            | DialogId::TableProperties
            | DialogId::TableLayout => self.table_dialog(id)?,
            #[cfg(any(test, target_os = "linux"))]
            DialogId::Print => (crate::page_dialogs::print(), Which::Print),
            #[cfg(not(any(test, target_os = "linux")))]
            DialogId::Print => return None,
            DialogId::Preferences => preferences_dialog(0, env),
            DialogId::Style => {
                let (d, st) = crate::style_dialog::list(&self.view);
                (d, Which::ParagraphStyles(st))
            }
            // Opened by `language_tool`.
            DialogId::Spelling | DialogId::Hyphenation => return None,
            #[cfg(target_os = "macos")]
            DialogId::Grammar => return None,
            #[cfg(not(target_os = "macos"))]
            DialogId::Thesaurus => return None,
            DialogId::PrintMerge => (crate::merge_dialogs::print_merge(), Which::PrintMerge),
            DialogId::MergeHelper => match crate::merge_dialogs::helper(&self.view) {
                Ok((d, fields)) => (d, Which::MergeHelper(fields)),
                Err(m) => {
                    self.alert(&m, format_dialogs::Alert::Info);
                    return None;
                }
            },
        })
    }

    /// Whether a pane has the keyboard, in which case the citation,
    /// source and bibliography dialogs say they belong to the main
    /// document instead of opening.
    fn main_document_needed(&mut self) -> bool {
        if !self.pane.as_ref().is_some_and(|p| p.focused) {
            return false;
        }
        self.alert(
            "Citations, sources and the bibliography belong to the main document. \
             Click in the main text first.",
            format_dialogs::Alert::Info,
        );
        true
    }

    /// A citation, source or bibliography dialog; None for other ids and
    /// for a citation source that was handled without a window.
    fn citation_dialog(&mut self, id: DialogId) -> Option<(Dialog, Which)> {
        Some(match id {
            DialogId::Citation => {
                let (d, st) = crate::source_dialogs::citation(&self.view);
                (d, Which::Citation(st))
            }
            DialogId::CitationSource => return self.citation_source_dialog(0),
            DialogId::Sources => (
                crate::source_dialogs::manage(&self.view),
                Which::ManageSources,
            ),
            DialogId::Bibliography => (
                crate::source_dialogs::bibliography(&self.view),
                Which::Bibliography,
            ),
            _ => return None,
        })
    }

    /// A border or table dialog, or None when the caret is not in the
    /// table a dialog needs.
    fn table_dialog(&mut self, id: DialogId) -> Option<(Dialog, Which)> {
        Some(match id {
            DialogId::Border => {
                let target = usize::from(
                    quill_view::docview::table_edit::table_selection(&self.view).is_some(),
                );
                let (d, st) = crate::border_dialog::border_at(&self.view, target);
                (d, Which::Border(st))
            }
            DialogId::BorderCells | DialogId::BorderTable => {
                let target = if id == DialogId::BorderTable { 2 } else { 1 };
                let (d, st) = crate::border_dialog::border_at(&self.view, target);
                (d, Which::Border(st))
            }
            DialogId::InsertTable => {
                let (d, st) = crate::table_dialogs::insert_table(&self.view);
                (d, Which::InsertTable(st))
            }
            DialogId::TableProperties => {
                let (d, st) = crate::table_properties::table_properties(&self.view)?;
                (d, Which::TableProperties(st))
            }
            DialogId::TableLayout => {
                let d = crate::table_dialogs::table_layout(&self.view)?;
                (d, Which::TableLayout)
            }
            _ => return None,
        })
    }

    /// A contents, index or page layout dialog.
    fn page_dialog(&self, id: DialogId) -> Option<(Dialog, Which)> {
        Some(match id {
            DialogId::Toc => (crate::contents_dialogs::toc(), Which::Toc),
            DialogId::Index => (crate::contents_dialogs::index(), Which::Index),
            DialogId::Document => (crate::page_dialogs::document(&self.view), Which::Document),
            DialogId::PageSetup => (
                crate::page_dialogs::page_setup(&self.view),
                Which::PageSetup,
            ),
            DialogId::Section => (crate::page_dialogs::section(&self.view), Which::Section),
            DialogId::Columns => (crate::page_dialogs::columns(&self.view), Which::Columns),
            DialogId::PageBorders => {
                let (d, st) = crate::page_border_dialog::page_borders(&self.view);
                (d, Which::PageBorders(st))
            }
            _ => return None,
        })
    }

    /// Find or Replace: the open one changes mode, otherwise a new one
    /// opens.
    fn find_dialog(&mut self, id: DialogId) -> Option<(Dialog, Which)> {
        if let Some((Which::Find(st), d)) = self.dialogs.last_mut() {
            crate::find_dialog::switch_mode(st, d, &self.view, id == DialogId::Replace);
            return None;
        }
        let (d, st) = crate::find_dialog::dialog(&self.view, id == DialogId::Replace);
        Some((d, Which::Find(st)))
    }

    /// The editor for the first source of the citation at the insertion
    /// point.
    /// The source editor for the `entry`-th source of the citation at the
    /// insertion point.
    pub(super) fn citation_source_dialog(&self, entry: usize) -> Option<(Dialog, Which)> {
        let source = self
            .view
            .citation_here()
            .and_then(|(id, _)| self.view.doc.citation(id))
            .and_then(|c| c.entries.get(entry))
            .and_then(|e| self.view.doc.source(&e.tag))
            .cloned()?;
        let (d, st) = crate::source_dialogs::source_editor(Some(&source));
        Some((d, Which::SourceEditor(st)))
    }

    /// Whether the front dialog has the keyboard: it is modal, or a
    /// modeless window the user last clicked in.
    pub fn dialog_has_keys(&self) -> bool {
        self.dialogs
            .last()
            .is_some_and(|(_, d)| !(d.modeless && d.inactive))
    }

    pub(super) fn front_modeless(&self) -> bool {
        self.dialogs.last().is_some_and(|(_, d)| d.modeless)
    }

    /// A slider in the open dialog moved under the pointer.
    pub(super) fn slider_moved(&mut self, o: Outcome) {
        if let Outcome::Changed(id) = o
            && let Some((Which::EditColor(st), d)) = self.dialogs.last_mut()
        {
            quill_widgets::palette::edit_changed(st, d, id);
        }
    }

    /// Modal dialogs own the document window until they are accepted or
    /// canceled. Mouse and keyboard input already follow this rule; native
    /// menu-bar choices arrive through a separate AppKit callback and use
    /// this same gate.
    pub(super) fn modal_dialog_open(&self) -> bool {
        self.dialogs.last().is_some_and(|(_, d)| !d.modeless)
    }

    /// Show an alert over everything else.
    pub(super) fn alert(&mut self, message: &str, alert: format_dialogs::Alert) {
        let buttons: &[(&'static str, &str)] = match alert {
            format_dialogs::Alert::Info => &[("ok", "OK")],
            #[cfg(not(target_os = "wasi"))]
            format_dialogs::Alert::OpenZotero(_) => &[("ok", "Open Zotero"), ("cancel", "Cancel")],
            format_dialogs::Alert::NotSecure => &[("ok", "Use It"), ("cancel", "Cancel")],
            _ => &[("ok", "OK"), ("cancel", "Cancel")],
        };
        let d = Dialog::alert(message, buttons);
        self.dialogs.push((Which::Alert(alert), d));
    }

    /// After a search: alert if it ran out, and remember the match.
    pub(super) fn after_search(
        &mut self,
        r: quill_view::docview::search::Hit,
        search: &quill_view::docview::search::Search,
    ) {
        use quill_view::docview::search::{Hit, UP};
        let found = (r == Hit::Match).then(|| self.view.sel.range());
        if let Some((Which::Find(st), d)) = self.dialogs.last_mut() {
            st.found = found;
            crate::find_dialog::update(st, d, &self.view);
        }
        match r {
            Hit::Match => {}
            Hit::NotFound => self.alert(
                "The search text was not found.",
                format_dialogs::Alert::Info,
            ),
            Hit::ReachedEnd => {
                let m = if search.dir == UP {
                    "Reached the beginning of the document. Continue searching at the end?"
                } else {
                    "Reached the end of the document. Continue searching at the beginning?"
                };
                self.alert(
                    m,
                    format_dialogs::Alert::ContinueSearch(Box::new(search.clone())),
                );
            }
        }
    }

    /// `open_dialog` for the dialogs that show what the Clipboard holds:
    /// Paste Special offers its forms and Show Clipboard its text. The
    /// window's menu and the snapshot script both open them this way.
    pub fn open_dialog_with_clipboard(&mut self, id: DialogId, env: &Env, clip: &mut Clipboard) {
        match id {
            DialogId::PasteSpecial => self.open_paste_special(clip.forms()),
            DialogId::ShowClipboard => {
                self.open_dialog(id, env);
                let text = clip.fragment().map(|f| f.plain_text()).unwrap_or_default();
                self.set_clipboard_text(text);
            }
            _ => self.open_dialog(id, env),
        }
    }

    pub fn open_paste_special(&mut self, forms: Vec<quill_view::docview::Form>) {
        self.menu = None;
        let d = crate::paste_special::dialog(&forms);
        self.dialogs.push((Which::PasteSpecial(forms), d));
    }

    pub fn set_clipboard_text(&mut self, text: String) {
        if let Some((Which::Clipboard(t), dialog)) = self.dialogs.last_mut() {
            *t = text;
            crate::tool_dialogs::update_clipboard(dialog, t);
        }
    }

    /// Search for what Find last looked for, using the shortcut's direction.
    pub fn find_again(&mut self, previous: bool) {
        use quill_view::docview::search::{DOWN, UP};
        let mut s = crate::find_dialog::last();
        if previous {
            s.dir = UP;
        } else if cfg!(any(target_os = "macos", target_os = "windows")) {
            s.dir = DOWN;
        }
        let r = quill_view::docview::search::find_next(&mut self.view, &s);
        self.after_search(r, &s);
    }

    /// Act on what happened in the front dialog. Each kind of dialog has
    /// its own handler, in the files under `dialogs/`; those that only read
    /// their values and apply them share `form_outcome`.
    pub(super) fn dialog_outcome(&mut self, o: Outcome, clip: &mut Clipboard) {
        if quill_base::events::enabled() {
            let title = self.dialogs.last().map(|(_, d)| d.title.clone());
            quill_base::ev!("dialog {title:?}: {o:?}");
        }
        let Some((which, _)) = self.dialogs.last() else {
            return;
        };
        let o = &o;
        match which {
            Which::Alert(_) => self.alert_outcome(o),
            #[cfg(not(target_os = "wasi"))]
            Which::Zotero if matches!(o, Outcome::Cancel) => self.cancel_zotero(),
            #[cfg(not(target_os = "wasi"))]
            Which::Zotero => {}
            // colors.rs
            Which::EditColor(_) => self.edit_color_outcome(o),
            Which::ReplaceColor { .. } => self.replacement_color_outcome(o),
            Which::SavedColor(_) => self.saved_color_outcome(o),
            // forms.rs
            Which::Character(_) | Which::PageBorders(_) => self.character_outcome(o),
            Which::Paragraph(_) => self.paragraph_outcome(o),
            Which::Border(_) => self.border_outcome(o),
            Which::Tabs { .. } => self.tabs_outcome(o),
            Which::PageSetup => self.page_setup_outcome(o),
            Which::Document => self.document_outcome(o),
            Which::Section => self.section_outcome(o),
            Which::InsertTable(_) => self.insert_table_outcome(o),
            Which::TableProperties(_) => self.table_properties_outcome(o),
            Which::TableOptions(_) => self.table_options_outcome(o),
            Which::TableLayout => self.table_layout_outcome(o),
            Which::ReplaceFonts(_) => self.replace_fonts_outcome(o),
            #[cfg(any(test, target_os = "linux"))]
            Which::Print => self.print_outcome(o),
            Which::PasteSpecial(_) => self.paste_special_outcome(o, clip),
            Which::Preferences { .. } => self.preferences_outcome(o),
            Which::SummaryInfo
            | Which::DeleteStyle { .. }
            | Which::Reapply(_)
            | Which::Toc
            | Which::Index
            | Which::LineNumbers
            | Which::Columns => self.form_outcome(o),
            // styles.rs
            Which::Style(_) => self.style_outcome(o),
            Which::StyleNumbering(_) => self.style_numbering_outcome(o),
            Which::StyleParagraph(_) => self.style_paragraph_outcome(o),
            Which::CharacterStyleEdit(_) => self.character_style_edit_outcome(o),
            Which::ParagraphStyles(_) => self.paragraph_styles_outcome(o),
            // search.rs
            Which::Find(_) => self.find_outcome(o, clip),
            Which::GoTo => self.go_to_outcome(o),
            Which::Grep(_) => self.grep_outcome(o),
            Which::RegexSearch(_) => self.regex_search_outcome(o),
            Which::Sed(_) => self.sed_outcome(o),
            // language.rs
            Which::Spelling(_) => self.spelling_outcome(o),
            Which::Hyphenation(_) => self.hyphenation_outcome(o),
            #[cfg(target_os = "macos")]
            Which::Grammar(_) => self.grammar_outcome(o),
            #[cfg(not(target_os = "macos"))]
            Which::Thesaurus(_) => self.thesaurus_outcome(o),
            // merge.rs
            Which::PrintMerge => self.print_merge_outcome(o),
            Which::PrintMergeAsk(..) => self.print_merge_ask_outcome(o),
            Which::MergeHelper(_) => self.merge_helper_outcome(o),
            // tools.rs
            Which::Footnote => self.footnote_outcome(o),
            Which::ChangeCase => self.change_case_outcome(o),
            Which::Lists(_) => self.lists_outcome(o),
            Which::CustomizeList(_) => self.customize_list_outcome(o),
            Which::ListLabelFont(_) => self.list_label_font_outcome(o),
            Which::SetNumberingValue => self.set_numbering_value_outcome(o),
            Which::Renumber => self.renumber_outcome(o),
            Which::Clipboard(_) => self.clipboard_outcome(o),
            Which::ReviewChanges => self.review_changes_outcome(o),
            // objects.rs
            Which::Picture(_) => self.picture_outcome(o),
            Which::PictureText(_) => self.picture_text_outcome(o),
            Which::Hyperlink(_) => self.hyperlink_outcome(o),
            Which::Frame => self.frame_outcome(o),
            Which::DropCap => self.drop_cap_outcome(o),
            // sources.rs
            Which::Citation(_)
            | Which::SourceEditor(_)
            | Which::ManageSources
            | Which::Bibliography => self.sources_outcome(o),
        }
    }

    /// An alert's OK, Cancel, or its other button.
    fn alert_outcome(&mut self, o: &Outcome) {
        use quill_view::docview::search::{Hit, find_wrapped};
        let Some((Which::Alert(alert), _)) = self.dialogs.last() else {
            return;
        };
        match *o {
            Outcome::Ok => {
                let alert = alert.clone();
                self.dialogs.pop();
                match alert {
                    format_dialogs::Alert::ContinueSearch(s) => {
                        let r = if find_wrapped(&mut self.view, &s) {
                            Hit::Match
                        } else {
                            Hit::NotFound
                        };
                        self.after_search(r, &s);
                    }
                    format_dialogs::Alert::DeleteColor(c, anchor) => {
                        self.keep_color(c, anchor);
                    }
                    format_dialogs::Alert::DropDescription(at, new) => {
                        // Picture Metadata is under the alert.
                        if matches!(self.dialogs.last(), Some((Which::PictureText(_), _))) {
                            self.dialogs.pop();
                        }
                        self.view.apply_picture(at, *new);
                    }
                    #[cfg(not(target_os = "wasi"))]
                    format_dialogs::Alert::OpenZotero(app) => self.open_zotero(&app),
                    format_dialogs::Alert::NotSecure => self.apply_hyperlink(),
                    format_dialogs::Alert::Info => {}
                }
            }
            Outcome::Button("choose") => {
                if let format_dialogs::Alert::DeleteColor(c, anchor) = *alert {
                    self.dialogs.pop();
                    self.open_replacement_color(c, anchor);
                }
            }
            Outcome::Cancel => {
                self.dialogs.pop();
            }
            _ => {}
        }
    }

    /// The dialog under the front one: the one that opened it.
    pub(super) fn dialog_below(&self) -> Option<&(Which, Dialog)> {
        let n = self.dialogs.len();
        self.dialogs.get(n.checked_sub(2)?)
    }

    /// The Tabs dialog's working tabs and chosen tab, when it is in front,
    /// so the ruler can show them.
    pub(super) fn dialog_tabs(
        &self,
    ) -> Option<(&[quill_core::TabStop], Option<quill_core::Twips>)> {
        match self.dialogs.last() {
            Some((Which::Tabs { tabs, selected, .. }, _)) => Some((tabs, *selected)),
            _ => None,
        }
    }

    /// A key while a dialog is open.
    pub fn dialog_key(&mut self, key: DKey, text: Option<&str>, clip: &mut Clipboard) {
        if let Some((_, d)) = self.dialogs.last_mut() {
            let o = d.key(key, text);
            self.dialog_outcome(o, clip);
        }
    }
}

/// What deleting a color from a palette did.
#[derive(PartialEq, Eq)]
pub(super) enum Deleted {
    /// It is out of the palette.
    Gone,
    /// The document's text uses it, so a question about its replacement is up.
    Asked,
}

/// Whether `id` is one of the modeless dialogs, of which one is open at a
/// time.
fn is_modeless(id: DialogId) -> bool {
    let modeless = matches!(
        id,
        DialogId::Find
            | DialogId::Replace
            | DialogId::Grep
            | DialogId::RegexSearch
            | DialogId::Sed
            | DialogId::ShowClipboard
            | DialogId::Spelling
            | DialogId::MergeHelper
            | DialogId::Hyphenation
            | DialogId::Preferences
            | DialogId::ReviewChanges
    );
    #[cfg(not(target_os = "macos"))]
    let modeless = modeless || id == DialogId::Thesaurus;
    #[cfg(target_os = "macos")]
    let modeless = modeless || id == DialogId::Grammar;
    modeless
}

/// Preferences, opened at `panel`, with copies of the settings to compare
/// against and to edit.
fn preferences_dialog(panel: usize, env: &Env) -> (Dialog, Which) {
    (
        crate::prefs_dialog::preferences(panel, env.font_families),
        Which::Preferences {
            panel,
            families: env.font_families.to_vec(),
            original: Box::new(quill_base::settings::get()),
            draft: Box::new(quill_base::settings::get()),
            reset_ignored: false,
        },
    )
}
