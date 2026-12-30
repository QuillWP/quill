//! Whether a command can run now: the one table the menu bar, the context
//! menu and the ribbon all grey their items from, so a command cannot be
//! available in one place and dimmed in another.

use super::DocView;
use quill_base::commands::Cmd;
use std::cell::OnceCell;

/// What the selection and document allow, read once per menu or ribbon
/// drawing. The answers that scan the whole document (tracked changes, a
/// table of contents, citations) are worked out only when a command that
/// needs one is asked about.
pub struct Availability<'a> {
    view: &'a DocView,
    has_selection: bool,
    in_table: bool,
    changes: OnceCell<bool>,
    change_here: OnceCell<bool>,
    toc: OnceCell<bool>,
    citations: OnceCell<bool>,
    zotero: OnceCell<bool>,
}

impl DocView {
    /// The availability table for the selection as it is now.
    pub fn availability(&self) -> Availability<'_> {
        Availability {
            view: self,
            has_selection: !self.sel.is_empty(),
            in_table: self.current_pap().in_table,
            changes: OnceCell::new(),
            change_here: OnceCell::new(),
            toc: OnceCell::new(),
            citations: OnceCell::new(),
            zotero: OnceCell::new(),
        }
    }

    /// Whether `cmd` can run now. For one command; a menu or the ribbon
    /// asking about many takes `availability()` once instead.
    pub fn can(&self, cmd: Cmd) -> bool {
        self.availability().can(cmd)
    }

    /// Whether to show Zotero's commands: the person uses it, or the
    /// document has citations from it. Asked at every drawing of the
    /// ribbon, so the text is read again only after it changes. Never where
    /// Quill cannot reach Zotero.
    pub fn uses_zotero(&self) -> bool {
        if !Cmd::ZoteroCitation.is_it_available_for_this_os() {
            return false;
        }
        if quill_base::settings::with(|s| s.use_zotero) {
            return true;
        }
        let now = self.doc.main_story_revision();
        match self.zotero_seen.get() {
            Some((then, has)) if then == now => has,
            _ => {
                let has = self.doc.has_zotero_fields();
                self.zotero_seen.set(Some((now, has)));
                has
            }
        }
    }

    /// Whether Repeat has something to repeat.
    pub fn can_repeat(&self) -> bool {
        self.editing.repeat.is_some()
    }
}

impl Availability<'_> {
    /// Whether `cmd` can run now. Every command not named here always can.
    pub fn can(&self, cmd: Cmd) -> bool {
        use Cmd::*;
        let v = self.view;
        if v.in_pane && cmd.main_text_only() {
            return false;
        }
        match cmd {
            Undo => v.can_undo(),
            Redo => v.can_redo(),
            Repeat => v.can_repeat(),
            Cut | Copy | Clear | ChangeCase | Sort | Calculate => self.has_selection,
            RemoveHyperlink => v.has_link(),
            ReplyToAnnotation | ResolveAnnotation | DeleteAnnotation => {
                v.annotation_here().is_some()
            }
            UpdateBibliography => v.can_update_bibliography(),
            ConvertCitationsToText => *self.citations.get_or_init(|| v.doc.has_citations()),
            ZoteroUnlink => *self.zotero.get_or_init(|| v.doc.has_zotero_fields()),
            InsertFrame => v.can_insert_frame(),
            UpdateToc => *self
                .toc
                .get_or_init(|| v.doc.existing_toc().is_some() || !v.doc.word_tocs().is_empty()),
            TableProperties | TableLayout | SelectTable | SplitCell | InsertRowAbove
            | InsertRowBelow | InsertColumnLeft | InsertColumnRight | InsertCellBefore
            | InsertCellAfter | DeleteRows | DeleteColumns | DeleteCells => self.in_table,
            MergeCells => v
                .selected_cells()
                .is_some_and(|block| block.from < block.to || block.rows.len() > 1),
            PictureProperties | PictureMetadata | CropInPlace | ResizeInPlace => {
                v.selected_editable_picture().is_some()
            }
            AcceptAllChanges | RejectAllChanges | NextChange | PreviousChange => self.has_changes(),
            // Accept and Reject Change act on the change at the insertion
            // point or in the selection, not on one elsewhere.
            AcceptChange | RejectChange => {
                self.has_changes() && *self.change_here.get_or_init(|| v.change_here().is_some())
            }
            IndexEntry | TocEntry => {
                // An entry is marked within one paragraph.
                let (s, e) = v.sel.range();
                s.para == e.para
            }
            _ => true,
        }
    }

    fn has_changes(&self) -> bool {
        *self.changes.get_or_init(|| self.view.doc.has_changes())
    }
}
