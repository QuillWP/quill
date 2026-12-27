//! What Zotero asks of the document: the word processor's side of its
//! protocol (see `crate::zotero`). Everything one command does is one step
//! to undo.

use super::{DocView, Effect};
use crate::zotero::{COMPLETE, Command, Json, Request, html, refusal};
use quill_base::commands::Cmd;
use quill_core::document::StoryId;
use quill_core::props::{LineSpacing, TabStop};
use quill_core::zotero::{Field, intern, is_bibliography};
use quill_core::{APP_NAME, Position, Selection, app_text};

/// Another window on the document can edit it in the meantime.
const CHANGED: &str = "The document changed while Zotero was working. Try the command again.";

/// What a Zotero command asks the app to do.
pub(super) fn effect(cmd: Cmd) -> Effect {
    Effect::Zotero(match cmd {
        Cmd::ZoteroCitation => Command::Citation,
        Cmd::ZoteroBibliography => Command::Bibliography,
        Cmd::ZoteroRefresh => Command::Refresh,
        Cmd::ZoteroPreferences => Command::Preferences,
        Cmd::ZoteroUnlink => Command::Unlink,
        _ => return Effect::None,
    })
}

/// Where the insertion point goes when a command is done: this far after
/// the end of a field, or, with no field before it, where it was.
#[derive(Clone, Debug, Default)]
struct Anchor {
    field: Option<String>,
    paras: usize,
    offset: usize,
}

/// One command being carried out.
pub struct Transaction {
    label: &'static str,
    doc_id: String,
    /// Zotero's name for each field, in the order of
    /// `Document::zotero_fields`. Names last for one command.
    ids: Vec<String>,
    next: usize,
    /// The document's own step for this command has begun.
    started: bool,
    caret: Position,
    anchor: Anchor,
    /// The anchor from before a field was inserted, in case Zotero takes
    /// the field away again.
    before: Anchor,
    /// The field this command inserted, while it is there.
    inserted: Option<String>,
    /// Something other than that field changed.
    changed: bool,
    revision: u64,
}

/// What to do about a request.
#[derive(Debug, PartialEq)]
pub enum Step {
    /// Send this back.
    Reply(Json),
    /// Bring the window to the front, then send null.
    Activate,
    /// Show the message and send which button was pressed.
    Alert {
        text: String,
        icon: i64,
        buttons: i64,
    },
    /// Zotero is done.
    Complete,
}

impl Transaction {
    /// The place of the field Zotero calls argument 1 of `r`.
    fn index(&self, id: &str) -> Option<usize> {
        self.ids.iter().position(|x| x == id)
    }

    fn fresh_id(&mut self) -> String {
        self.next += 1;
        format!("f{}", self.next)
    }
}

impl DocView {
    /// Start carrying out `command`, naming the document `doc_id`.
    pub fn start_zotero(&mut self, command: Command, doc_id: &str) -> Transaction {
        let fields = self.doc.zotero_fields();
        let caret = self.sel.range().1;
        let mut t = Transaction {
            label: match command {
                Command::Citation => "Zotero Citation",
                Command::Bibliography => "Zotero Bibliography",
                Command::Refresh => "Zotero Refresh",
                Command::Preferences => "Zotero Preferences",
                Command::Unlink => "Unlink Zotero Citations",
            },
            doc_id: doc_id.to_string(),
            ids: Vec::new(),
            next: 0,
            started: false,
            caret,
            anchor: Anchor::default(),
            before: Anchor::default(),
            inserted: None,
            changed: false,
            revision: self.doc.main_story_revision(),
        };
        t.ids = fields.iter().map(|_| t.fresh_id()).collect();
        for (f, id) in fields.iter().zip(&t.ids) {
            let (start, end) = self.doc.zotero_place(f);
            if end <= caret {
                let paras = caret.para - end.para;
                let offset = caret.offset - if paras == 0 { end.offset } else { 0 };
                t.anchor = Anchor {
                    field: Some(id.clone()),
                    paras,
                    offset,
                };
            } else if start < caret {
                t.anchor = Anchor {
                    field: Some(id.clone()),
                    ..Anchor::default()
                };
            }
        }
        t
    }

    /// Do what Zotero asks next.
    pub fn zotero_step(&mut self, t: &mut Transaction, r: &Request) -> Step {
        // Another window on the document may have changed it.
        if t.revision != self.doc.main_story_revision() && r.name != COMPLETE {
            return Step::Reply(refusal(CHANGED));
        }
        let step = self.zotero_request(t, r);
        t.revision = self.doc.main_story_revision();
        step
    }

    fn zotero_request(&mut self, t: &mut Transaction, r: &Request) -> Step {
        let reply = match r.name.as_str() {
            "Application.getActiveDocument" => application(&t.doc_id),
            "Document.activate" => return Step::Activate,
            "Document.displayAlert" => {
                return Step::Alert {
                    text: r.text(1).to_string(),
                    icon: r.number(2),
                    buttons: r.number(3),
                };
            }
            COMPLETE => {
                self.finish_zotero(t);
                return Step::Complete;
            }
            "Document.getDocumentData" => Json::from(self.doc.props.zotero_data.as_str()),
            "Document.setDocumentData" => {
                t.changed |= self.doc.props.zotero_data != r.text(1);
                self.zotero_edit(t, |v, _| v.doc.set_zotero_data(r.text(1)));
                Json::Null
            }
            "Document.canInsertField" => Json::Bool(
                self.doc
                    .can_place_zotero(StoryId::Main, self.sel.range().1)
                    .is_ok(),
            ),
            "Document.cursorInField" => self.zotero_here(t),
            "Document.insertField" => self.insert_zotero(t, r.number(2) != 0),
            "Document.getFields" => {
                let fields = self.doc.zotero_fields();
                if fields.len() != t.ids.len() {
                    refusal(CHANGED)
                } else {
                    let fields = fields.iter().zip(&t.ids);
                    Json::Array(fields.map(|(f, id)| self.field_json(f, id)).collect())
                }
            }
            "Document.convert" => self.convert_zotero(t, r),
            "Document.setBibliographyStyle" => {
                t.changed = true;
                self.zotero_edit(t, |v, _| v.set_zotero_bibliography_style(r));
                Json::Null
            }
            name if name.starts_with("Field.") => self.zotero_field_request(t, r),
            name => {
                quill_base::ev!("zotero asked for {name}");
                refusal(app_text!("", " cannot do this yet."))
            }
        };
        Step::Reply(reply)
    }

    /// A request about one field, which argument 1 names.
    fn zotero_field_request(&mut self, t: &mut Transaction, r: &Request) -> Json {
        let fields = self.doc.zotero_fields();
        let found = t
            .index(r.text(1))
            .filter(|_| fields.len() == t.ids.len())
            .map(|i| (i, fields[i].clone()));
        let Some((i, f)) = found else {
            return refusal(CHANGED);
        };
        match r.name.as_str() {
            "Field.getText" => return Json::from(self.doc.zotero_text(&f).as_str()),
            "Field.getCode" => return Json::from(&*f.code()),
            "Field.getNoteIndex" => return Json::Number(f.note as f64),
            "Field.select" => {
                let (start, end) = self.doc.zotero_place(&f);
                self.set_selection(Selection::new(start, end));
            }
            "Field.setText" => {
                t.changed |= !t.inserted_field(i);
                let text = html::read(r.text(2));
                self.zotero_edit(t, |v, _| v.doc.set_zotero_text(&f, &text));
            }
            "Field.setCode" => {
                let Some(id) = self.zotero_code_id(&f, r.text(2)) else {
                    return refusal("The citation is too large to keep in the document.");
                };
                t.changed |= !t.inserted_field(i);
                self.zotero_edit(t, |v, _| v.doc.set_zotero_code(&f, id));
            }
            "Field.delete" => {
                if t.inserted_field(i) {
                    t.inserted = None;
                } else {
                    t.changed = true;
                }
                self.zotero_edit(t, |v, t| {
                    v.doc.delete_zotero_field(&f);
                    t.drop_field(i);
                });
            }
            "Field.removeCode" => {
                t.changed = true;
                self.zotero_edit(t, |v, t| {
                    v.doc.unlink_zotero_field(&f);
                    t.drop_field(i);
                });
            }
            _ => return refusal(app_text!("", " cannot do this yet.")),
        }
        Json::Null
    }

    /// The number for `code`, to be given to `f`. A second bibliography
    /// with the same code is told apart by a space, which Zotero ignores.
    fn zotero_code_id(&self, f: &Field, code: &str) -> Option<u32> {
        let mut code = code.to_string();
        let mut id = intern(&code);
        if is_bibliography(&code) && f.id != id {
            let fields = self.doc.zotero_fields();
            while fields.iter().any(|g| g.id == id) {
                code.push(' ');
                id = intern(&code);
            }
        }
        (id != 0).then_some(id)
    }

    fn field_json(&self, f: &Field, id: &str) -> Json {
        Json::object([
            ("id", Json::from(id)),
            ("code", Json::from(&*f.code())),
            ("text", Json::from(self.doc.zotero_text(f).as_str())),
            ("noteIndex", Json::Number(f.note as f64)),
        ])
    }

    /// The field at the insertion point, or null.
    fn zotero_here(&self, t: &Transaction) -> Json {
        let near = |at| self.doc.zotero_field_near(StoryId::Main, at);
        let (start, end) = self.sel.range();
        let found = near(self.sel.focus).or_else(|| (start < end).then(|| near(start)).flatten());
        match found {
            Some(i) if i < t.ids.len() => self.field_json(&self.doc.zotero_fields()[i], &t.ids[i]),
            _ => Json::Null,
        }
    }

    fn insert_zotero(&mut self, t: &mut Transaction, in_note: bool) -> Json {
        let at = self.sel.range().1;
        let chp = self
            .editing
            .typing_chp
            .unwrap_or_else(|| self.doc.main.paras[at.para].chp_at(at.offset));
        // A code of its own, so the field can be found again.
        let code = intern(&format!("TEMP {}-{}", t.doc_id, t.next + 1));
        let mut placed = None;
        self.zotero_edit(t, |v, t| {
            let done = v
                .doc
                .insert_zotero_field(StoryId::Main, at, chp, code, in_note);
            let found = v.doc.zotero_fields().iter().position(|f| f.id == code);
            if let (Ok(_), Some(i)) = (done, found) {
                let id = t.fresh_id();
                t.ids.insert(i, id.clone());
                t.changed |= t.inserted.replace(id.clone()).is_some();
                t.before = std::mem::replace(
                    &mut t.anchor,
                    Anchor {
                        field: Some(id),
                        ..Anchor::default()
                    },
                );
                placed = Some(i);
            }
        });
        match placed {
            Some(i) => self.field_json(&self.doc.zotero_fields()[i], &t.ids[i]),
            None => refusal("A citation cannot go here."),
        }
    }

    /// Move citations between the text and footnotes, when the style
    /// changes from one kind to the other.
    fn convert_zotero(&mut self, t: &mut Transaction, r: &Request) -> Json {
        let ids = r.args.get(1).map(Json::as_array).unwrap_or_default();
        let kinds = r.args.get(3).map(Json::as_array).unwrap_or_default();
        let moves: Vec<(usize, bool)> = ids
            .iter()
            .zip(kinds)
            .filter_map(|(id, kind)| Some((t.index(id.as_str()?)?, kind.as_i64()? != 0)))
            .collect();
        t.changed |= !moves.is_empty();
        self.zotero_edit(t, |v, _| {
            for (i, to_note) in moves {
                if let Some(f) = v.doc.zotero_fields().get(i).cloned() {
                    v.doc.move_zotero_field(&f, to_note);
                }
            }
        });
        Json::Null
    }

    /// Give the bibliography style the indents and spacing of the citation
    /// style: first line, left, line and entry spacing in twips, and tabs.
    fn set_zotero_bibliography_style(&mut self, r: &Request) {
        self.doc.ensure_bibliography_styles();
        let Some(id) = self.doc.styles.find("bibliography") else {
            return;
        };
        let style = self.doc.styles.get(id);
        let mut pap = style.pap.clone();
        let twips = |i: usize| r.number(i).clamp(-31_680, 31_680) as i32;
        pap.first = twips(1);
        pap.left = twips(2);
        pap.line = match r.number(3) {
            240 | 0 => LineSpacing::Auto,
            n => LineSpacing::Multiple(n.clamp(60, 2400) as u16),
        };
        pap.after = twips(4).max(0);
        let tabs = r.args.get(5).map(Json::as_array).unwrap_or_default();
        pap.tabs = tabs
            .iter()
            .filter_map(Json::as_i64)
            .filter(|&at| at > 0)
            .map(|at| TabStop {
                pos: at.min(31_680) as i32,
                ..TabStop::default()
            })
            .collect();
        if pap != style.pap {
            let own = style.own();
            self.doc.redefine_style(id, pap, own);
        }
    }

    /// Make an edit as part of the command's one undo step.
    fn zotero_edit(&mut self, t: &mut Transaction, edit: impl FnOnce(&mut Self, &mut Transaction)) {
        let sel = self.sel;
        if t.started {
            self.doc.continue_last(t.label, sel);
        } else {
            self.doc.begin(t.label, sel);
        }
        let before = self.doc.state_id();
        edit(self, t);
        t.started |= self.doc.state_id() != before;
        self.finish_edit(Selection::caret(self.zotero_caret(t)));
        t.revision = self.doc.main_story_revision();
    }

    /// Where the insertion point belongs now.
    fn zotero_caret(&self, t: &Transaction) -> Position {
        let field = t.anchor.field.as_deref().and_then(|id| t.index(id));
        let mut at = match field.and_then(|i| self.doc.zotero_fields().get(i).cloned()) {
            Some(f) => {
                let end = self.doc.zotero_place(&f).1;
                let from = if t.anchor.paras == 0 { end.offset } else { 0 };
                Position::new(end.para + t.anchor.paras, from + t.anchor.offset)
            }
            None => t.caret,
        };
        let paras = &self.doc.main.paras;
        at.para = at.para.min(paras.len() - 1);
        let text = &paras[at.para].text;
        at.offset = at.offset.min(text.len());
        while !text.is_char_boundary(at.offset) {
            at.offset -= 1;
        }
        at
    }

    fn finish_zotero(&mut self, t: &Transaction) {
        if !t.changed && t.inserted.is_none() {
            // Canceled in Zotero: the field it had inserted is gone again,
            // so there is nothing to undo.
            self.abandon_zotero(t);
        }
        if t.started {
            self.sel = Selection::caret(self.zotero_caret(t));
            self.reset_blink();
        }
    }

    /// Take back everything a command did, when it is given up partway.
    pub fn abandon_zotero(&mut self, t: &Transaction) {
        if t.started && self.doc.undo_label() == Some(t.label) {
            self.exec(Cmd::Undo, false, &mut super::Clipboard::new());
            self.doc.drop_redo_step();
        }
    }
}

impl Transaction {
    /// Whether field `i` is the one this command inserted.
    fn inserted_field(&self, i: usize) -> bool {
        self.inserted.as_ref() == Some(&self.ids[i])
    }

    /// Field `i` is gone or ordinary text now.
    fn drop_field(&mut self, i: usize) {
        let id = self.ids.remove(i);
        if self.anchor.field.as_ref() == Some(&id) {
            self.anchor = std::mem::take(&mut self.before);
        }
    }
}

/// What Quill tells Zotero about itself.
fn application(doc_id: &str) -> Json {
    Json::object([
        ("documentID", Json::from(doc_id)),
        ("outputFormat", Json::from("html")),
        ("supportedNotes", Json::Array(vec![Json::from("footnotes")])),
        ("supportsImportExport", Json::Bool(false)),
        ("supportsTextInsertion", Json::Bool(false)),
        ("supportsCitationMerging", Json::Bool(false)),
        ("processorName", Json::from(APP_NAME)),
    ])
}

#[cfg(test)]
mod tests;
