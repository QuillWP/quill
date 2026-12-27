//! Whole commands, over HTTP, against `zotero::stand_in`.

use super::*;
use crate::docview::Clipboard;
use crate::zotero::stand_in::{Choice, start};
use crate::zotero::{Failure, run};
use quill_core::para::chars;

fn view(text: &str) -> DocView {
    let mut v = DocView::new(quill_core::text::from_plain_text(text), "Test".into());
    v.doc.commit(Selection::default());
    v
}

fn caret(v: &mut DocView, para: usize, offset: usize) {
    v.set_selection(Selection::caret(Position::new(para, offset)));
}

/// Carry out `command`, answering messages with `button`. Gives what the
/// stand-in asked for and heard.
fn ask(v: &mut DocView, command: Command, choice: Choice, button: i64) -> Vec<(String, Json)> {
    let (port, zotero) = start(choice);
    let mut t = v.start_zotero(command, "doc-1");
    let mut completed = false;
    let done = run(port, command, "doc-1", |r| match v.zotero_step(&mut t, r) {
        Step::Reply(json) => json,
        Step::Activate => Json::Null,
        Step::Alert { .. } => Json::Number(button as f64),
        Step::Complete => {
            completed = true;
            Json::Null
        }
    });
    assert_eq!(done, Ok(()));
    assert!(completed);
    let log = zotero.join().unwrap();
    let refused = log.iter().find(|(_, a)| a.get("error").is_some());
    assert!(refused.is_none(), "{refused:?}");
    log
}

fn cite(v: &mut DocView, works: &[&'static str]) -> Vec<(String, Json)> {
    let works = works.to_vec();
    let choice = Choice {
        works,
        ..Choice::default()
    };
    ask(v, Command::Citation, choice, 0)
}

fn lines(v: &DocView) -> Vec<String> {
    let clean = |t: &str| t.replace(chars::FOOTNOTE, "^");
    v.doc.main.paras.iter().map(|p| clean(&p.text)).collect()
}

fn command(v: &mut DocView, cmd: Cmd) {
    v.exec(cmd, false, &mut Clipboard::new());
}

#[test]
fn citations_are_added_numbered_and_edited() {
    let mut v = view("One.\nTwo.");
    caret(&mut v, 1, 3);
    cite(&mut v, &["Bee"]);
    assert_eq!(lines(&v), ["One.", "Two[1]."]);
    // The insertion point is after the citation, and typing is not in it.
    assert_eq!(v.sel, Selection::caret(Position::new(1, 6)));
    v.type_text(" x");
    assert_eq!(v.doc.zotero_text(&v.doc.zotero_fields()[0]), "[1]");
    // One before it takes the first number.
    caret(&mut v, 0, 3);
    cite(&mut v, &["Ant", "Cat"]);
    assert_eq!(lines(&v), ["One[1, 2].", "Two[3] x."]);
    assert_eq!(v.sel, Selection::caret(Position::new(0, 9)));
    // Bold is the style's, in the number only.
    let bold = |v: &DocView, at| v.doc.main.paras[0].chp_of_char(at).bold;
    assert!(!bold(&v, 3) && bold(&v, 4) && !bold(&v, 8));
    // With the insertion point in a citation, it is that one that changes.
    caret(&mut v, 0, 5);
    let log = cite(&mut v, &["Bee"]);
    assert!(log.iter().all(|(name, _)| name != "Document.insertField"));
    assert_eq!(lines(&v), ["One[1].", "Two[1] x."]);
    assert_eq!(v.doc.zotero_fields().len(), 2);
}

#[test]
fn a_command_is_one_step_to_undo() {
    let mut v = view("One.\nTwo.");
    caret(&mut v, 1, 3);
    cite(&mut v, &["Bee"]);
    let before = (v.doc.main.clone(), v.doc.props.clone());
    caret(&mut v, 0, 3);
    v.type_text("!");
    let typed = v.doc.main.clone();
    cite(&mut v, &["Ant"]);
    let after = v.doc.main.clone();
    command(&mut v, Cmd::Undo);
    assert_eq!(v.doc.main, typed);
    command(&mut v, Cmd::Undo);
    assert_eq!((v.doc.main.clone(), v.doc.props.clone()), before);
    command(&mut v, Cmd::Redo);
    command(&mut v, Cmd::Redo);
    assert_eq!(v.doc.main, after);
}

#[test]
fn a_refresh_that_changes_nothing_leaves_the_document_unmodified() {
    let mut v = view("One.");
    caret(&mut v, 0, 3);
    cite(&mut v, &["Ant"]);
    v.doc.mark_saved();
    let caret_at = v.sel;
    ask(&mut v, Command::Refresh, Choice::default(), 0);
    assert!(!v.doc.is_modified());
    assert_eq!(v.sel, caret_at);
    // The first edit of a command does not join the step before it.
    v.type_text("typed");
    ask(&mut v, Command::Refresh, Choice::default(), 0);
    command(&mut v, Cmd::Undo);
    assert_eq!(lines(&v), ["One[1]."]);
}

#[test]
fn canceling_in_zotero_leaves_no_field() {
    let mut v = view("One two.");
    caret(&mut v, 0, 3);
    cite(&mut v, &[]);
    assert_eq!(lines(&v), ["One two."]);
    assert_eq!(v.sel, Selection::caret(Position::new(0, 3)));
    let mut v = view("One two.");
    caret(&mut v, 0, 3);
    let notes = Choice {
        notes: true,
        ..Choice::default()
    };
    ask(&mut v, Command::Citation, notes, 0);
    assert_eq!(lines(&v), ["One two."]);
}

#[test]
fn the_bibliography_follows_the_citations() {
    let mut v = view("One.\nTwo.\n");
    caret(&mut v, 0, 3);
    cite(&mut v, &["Ant"]);
    caret(&mut v, 2, 0);
    ask(&mut v, Command::Bibliography, Choice::default(), 0);
    assert_eq!(lines(&v), ["One[1].", "Two.", "[1]\tAnt, Book."]);
    let p = &v.doc.main.paras[2];
    assert_eq!((p.pap.left, p.pap.first, p.pap.after), (384, -384, 120));
    assert_eq!(p.pap.tabs[0].pos, 384);
    assert!(p.chp_of_char(9).italic && !p.chp_of_char(4).italic);
    caret(&mut v, 1, 3);
    cite(&mut v, &["Bee"]);
    assert_eq!(
        lines(&v),
        ["One[1].", "Two[2].", "[1]\tAnt, Book.", "[2]\tBee, Book."]
    );
    // Asked for again in the bibliography, it is the same one.
    caret(&mut v, 3, 2);
    ask(&mut v, Command::Bibliography, Choice::default(), 0);
    assert_eq!(lines(&v).len(), 4);
    assert_eq!(v.doc.zotero_fields().len(), 3);
}

#[test]
fn a_note_style_uses_footnotes_and_can_be_changed_back() {
    let mut v = view("One.\nTwo.");
    let notes = |works: &[&'static str], notes| Choice {
        works: works.to_vec(),
        notes,
    };
    caret(&mut v, 1, 4);
    ask(&mut v, Command::Citation, notes(&["Bee"], true), 0);
    caret(&mut v, 0, 4);
    ask(&mut v, Command::Citation, notes(&["Ant"], true), 0);
    assert_eq!(lines(&v), ["One.^", "Two.^"]);
    let shown = |v: &DocView| -> Vec<(String, usize)> {
        let fields = v.doc.zotero_fields();
        fields
            .iter()
            .map(|f| (v.doc.zotero_text(f), f.note))
            .collect()
    };
    assert_eq!(shown(&v), [("Ant.".into(), 1), ("Bee.".into(), 2)]);
    assert_eq!(
        v.sel.focus,
        Position::new(0, 4 + chars::FOOTNOTE.len_utf8())
    );
    ask(&mut v, Command::Preferences, notes(&[], false), 0);
    assert_eq!(lines(&v), ["One.[1]", "Two.[2]"]);
    ask(&mut v, Command::Preferences, notes(&[], true), 0);
    assert_eq!(lines(&v), ["One.^", "Two.^"]);
    assert_eq!(shown(&v), [("Ant.".into(), 1), ("Bee.".into(), 2)]);
}

#[test]
fn unlinking_asks_first_and_keeps_the_text() {
    let mut v = view("One.");
    caret(&mut v, 0, 3);
    cite(&mut v, &["Ant"]);
    ask(&mut v, Command::Unlink, Choice::default(), 0);
    assert!(v.can(Cmd::ZoteroUnlink));
    ask(&mut v, Command::Unlink, Choice::default(), 1);
    assert!(!v.can(Cmd::ZoteroUnlink));
    assert_eq!(lines(&v), ["One[1]."]);
}

#[test]
fn a_change_from_elsewhere_and_an_unknown_request_are_refused() {
    let mut v = view("One.");
    let mut t = v.start_zotero(Command::Refresh, "d");
    let ask = |name: &str| Request {
        name: name.into(),
        args: vec![Json::from("d")],
    };
    let refused = |s: Step| matches!(s, Step::Reply(j) if j.get("error").is_some());
    assert!(refused(
        v.zotero_step(&mut t, &ask("Document.exportDocument"))
    ));
    assert!(refused(v.zotero_step(&mut t, &ask("Field.setText"))));
    v.type_text("x");
    assert!(refused(v.zotero_step(&mut t, &ask("Document.getFields"))));
    assert_eq!(v.zotero_step(&mut t, &ask(COMPLETE)), Step::Complete);
}

#[test]
fn giving_up_takes_back_what_was_done() {
    let mut v = view("One.");
    caret(&mut v, 0, 3);
    v.type_text("!");
    let before = v.doc.main.clone();
    let mut t = v.start_zotero(Command::Citation, "d");
    v.abandon_zotero(&t);
    assert_eq!(v.doc.main, before);
    v.zotero_step(
        &mut t,
        &Request {
            name: "Document.insertField".into(),
            args: vec![Json::from("d"), Json::from("Http"), Json::Number(0.0)],
        },
    );
    assert_ne!(v.doc.main, before);
    v.abandon_zotero(&t);
    assert_eq!(v.doc.main, before);
    // Redo must not bring the unfinished citation back.
    assert_eq!(v.doc.undo_label(), Some("Typing"));
    assert_eq!(v.doc.redo_label(), None);
}

#[test]
fn canceling_in_zotero_leaves_nothing_to_undo() {
    let mut v = view("One.");
    caret(&mut v, 0, 3);
    cite(&mut v, &["Bee"]);
    v.type_text("!");
    let (before, steps, at) = (v.doc.main.clone(), v.doc.undo_depth(), v.sel);
    // A new citation, given up.
    cite(&mut v, &[]);
    assert_eq!(v.doc.main, before);
    assert_eq!((v.doc.undo_depth(), v.sel), (steps, at));
    assert_eq!(v.doc.redo_label(), None);
    // One that is kept is still a step.
    cite(&mut v, &["Ant"]);
    assert_eq!(v.doc.undo_depth(), steps + 1);
    command(&mut v, Cmd::Undo);
    assert_eq!(v.doc.main, before);
}

#[test]
fn zotero_not_running_or_busy_is_told_apart() {
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port();
    let busy = std::thread::spawn(move || {
        use std::io::{Read, Write};
        let (mut s, _) = free.accept().unwrap();
        let _ = s.read(&mut [0; 4096]);
        s.write_all(b"HTTP/1.0 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n")
            .unwrap();
    });
    let never = |_: &Request| panic!("nothing was asked");
    assert_eq!(run(port, Command::Refresh, "d", never), Err(Failure::Busy));
    busy.join().unwrap();
    assert_eq!(
        run(port, Command::Refresh, "d", never),
        Err(Failure::NotRunning)
    );
}

#[test]
fn the_commands_show_when_wanted_or_when_the_text_has_citations() {
    let mut v = view("One.");
    assert!(!v.uses_zotero());
    quill_base::settings::update(|s| s.use_zotero = true);
    assert!(v.uses_zotero());
    quill_base::settings::update(|s| s.use_zotero = false);
    assert!(!v.uses_zotero());
    caret(&mut v, 0, 3);
    cite(&mut v, &["Ant"]);
    assert!(v.uses_zotero());
    command(&mut v, Cmd::Undo);
    assert!(!v.uses_zotero());
    command(&mut v, Cmd::Redo);
    assert!(v.uses_zotero());
}
