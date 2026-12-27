//! Asking Zotero for a citation and doing what it then asks of the
//! document. `quill_view::zotero` holds the conversation on its own thread and
//! sends each request here; while it lasts, a dialog keeps the person from
//! changing the document under it.

use super::{App, UserEvent, WinState, message_box};
use crate::build_info::app_text;
use crate::format_dialogs::{Alert, Which};
use crate::zotero_launch;
use quill_view::docview::zotero::Step;
use quill_view::zotero::{self, COMPLETE, Command, Failure, Json, Request};
use quill_widgets::dialog::Dialog;
use std::fmt;
use std::sync::mpsc::{Sender, channel};
use winit::window::WindowId;

/// The command under way.
pub(super) struct Session {
    number: u64,
    window: WindowId,
}

/// From the thread that talks to Zotero.
pub struct Message {
    session: u64,
    what: What,
}

enum What {
    Request(Request, Sender<Json>),
    Done(Result<(), Failure>),
}

/// Only the name: the event log must not hold the document's text.
impl fmt::Debug for Message {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match &self.what {
            What::Request(r, _) => write!(f, "Zotero {}: {}", self.session, r.name),
            What::Done(r) => write!(f, "Zotero {}: done {r:?}", self.session),
        }
    }
}

const WAITING: &str = "Waiting for Zotero. Finish in its window to go on.";
const CLOSED: &str =
    "Zotero is not open. Open it now? When its window shows, choose the command again.";

impl App {
    /// Send Zotero `command` for the document in window `id`.
    pub(super) fn ask_zotero(&mut self, id: WindowId, command: Command) {
        let Some(i) = self.index(id) else {
            return;
        };
        if self.zotero.is_some() {
            return self.zotero_alert(id, failure_text(Failure::Busy));
        }
        self.take_doc(i);
        self.zotero_count += 1;
        let number = self.zotero_count;
        let doc_id = format!("quill-{}-{number}", quill_core::process::id());
        let proxy = self.proxy.clone();
        let doc = doc_id.clone();
        let port = zotero::port();
        let started = quill_base::background::spawn("quill-zotero", move || {
            let send = |what| {
                let session = number;
                let message = UserEvent::Zotero(Message { session, what });
                proxy.send_event(message).is_ok()
            };
            let done = zotero::run(port, command, &doc, |request| {
                let (reply, answer) = channel();
                let sent = send(What::Request(request.clone(), reply));
                // No answer comes when Quill is closing. Zotero still
                // has to hear something, or it waits for ever.
                sent.then(|| answer.recv().ok())
                    .flatten()
                    .unwrap_or_else(|| canceled(request))
            });
            send(What::Done(done));
        });
        if started.is_err() {
            return self.zotero_alert(id, app_text!("", " could not start the request to Zotero."));
        }
        self.zotero = Some(Session { number, window: id });
        let w = &mut self.windows[i].1;
        w.st.wait_for_zotero(command, &doc_id);
        w.window.request_redraw();
    }

    pub(super) fn zotero_message(&mut self, message: Message) {
        let Some(window) = self
            .zotero
            .as_ref()
            .filter(|s| s.number == message.session)
            .map(|s| s.window)
        else {
            return;
        };
        match message.what {
            What::Request(request, reply) => {
                let _ = reply.send(self.answer_zotero(window, &request));
            }
            What::Done(result) => {
                self.zotero = None;
                // The person gave up on it, and has been told all there is.
                let waiting = self
                    .index(window)
                    .is_some_and(|i| self.windows[i].1.st.end_zotero());
                if let (Err(failure), true) = (result, waiting) {
                    self.zotero_failed(window, failure);
                }
            }
        }
        if let Some(i) = self.index(window) {
            self.windows[i].1.window.request_redraw();
            self.redraw_group(i);
        }
    }

    /// Do what Zotero asks and say what to answer.
    fn answer_zotero(&mut self, window: WindowId, request: &Request) -> Json {
        let Some(i) = self.index(window) else {
            return canceled(request);
        };
        self.take_doc(i);
        let w = &mut self.windows[i].1;
        let Some(mut t) = w.st.zotero.take() else {
            return canceled(request);
        };
        let step = w.st.main_view_mut().zotero_step(&mut t, request);
        w.st.zotero = Some(t);
        match step {
            Step::Reply(json) => json,
            Step::Activate => {
                w.window.focus_window();
                Json::Null
            }
            Step::Alert {
                text,
                icon,
                buttons,
            } => {
                w.window.focus_window();
                Json::Number(show_alert(&text, icon, buttons) as f64)
            }
            Step::Complete => {
                w.st.end_zotero();
                Json::Null
            }
        }
    }

    /// Say why a command ended early. When Zotero is only closed, offer to
    /// open it.
    fn zotero_failed(&mut self, id: WindowId, failure: Failure) {
        let closed = (failure == Failure::NotRunning)
            .then(zotero_launch::find)
            .flatten();
        match (closed, self.index(id)) {
            (Some(app), Some(i)) => {
                let w = &mut self.windows[i].1;
                w.st.alert(CLOSED, Alert::OpenZotero(app));
                w.window.request_redraw();
            }
            _ => self.zotero_alert(id, failure_text(failure)),
        }
    }

    fn zotero_alert(&mut self, id: WindowId, text: &str) {
        if let Some(i) = self.index(id) {
            self.windows[i].1.st.alert(text, Alert::Info);
            self.windows[i].1.window.request_redraw();
        }
    }
}

impl WinState {
    /// Start `command` on this window's document and keep the person out
    /// of it until Zotero is done.
    pub(super) fn wait_for_zotero(&mut self, command: Command, doc_id: &str) {
        self.zotero = Some(self.main_view_mut().start_zotero(command, doc_id));
        let d = Dialog::alert(WAITING, &[("cancel", "Cancel")]);
        self.dialogs.push((Which::Zotero, d));
    }

    /// Carry out `command` on this thread, for a script without a screen:
    /// messages are printed and agreed to.
    pub(super) fn run_zotero_offscreen(&mut self, command: Command) {
        const DOC: &str = "quill-snapshot";
        let mut t = self.main_view_mut().start_zotero(command, DOC);
        let done = zotero::run(zotero::port(), command, DOC, |request| {
            match self.main_view_mut().zotero_step(&mut t, request) {
                Step::Reply(json) => json,
                Step::Activate | Step::Complete => Json::Null,
                Step::Alert { text, buttons, .. } => {
                    eprintln!("quill: Zotero says: {text}");
                    Json::Number(agreed(buttons) as f64)
                }
            }
        });
        if let Err(failure) = done {
            eprintln!("quill: {}", failure_text(failure));
        }
    }

    pub(super) fn open_zotero(&mut self, app: &zotero_launch::Installed) {
        if !zotero_launch::open(app) {
            self.alert(
                app_text!(
                    "",
                    " could not open Zotero. Open it yourself, then try again."
                ),
                Alert::Info,
            );
        }
    }

    /// Stop waiting for Zotero and close the dialog that says so. False
    /// when nothing was waiting any more.
    fn end_zotero(&mut self) -> bool {
        self.dialogs.retain(|(w, _)| !matches!(w, Which::Zotero));
        self.zotero.take().is_some()
    }

    /// Cancel in the dialog: put the document back as it was. What Zotero
    /// asks for after this is refused.
    pub(super) fn cancel_zotero(&mut self) {
        if let Some(t) = self.zotero.take() {
            self.main_view_mut().abandon_zotero(&t);
        }
        self.end_zotero();
    }
}

/// The answer to a request whose document is no longer waiting. The first
/// is refused, which makes Zotero tidy up: it then only shows a message,
/// which is not worth showing, and finishes.
fn canceled(request: &Request) -> Json {
    match request.name.as_str() {
        "Document.displayAlert" => Json::Number(0.0),
        "Document.activate" | COMPLETE => Json::Null,
        _ => zotero::refusal("Canceled."),
    }
}

/// Show Zotero's message in its own words, and give the number it has for
/// the button pressed.
fn show_alert(text: &str, icon: i64, buttons: i64) -> i64 {
    use rfd::{MessageButtons as B, MessageDialogResult as R, MessageLevel as L};
    let level = match icon {
        0 => L::Error,
        1 => L::Info,
        _ => L::Warning,
    };
    let kind = match buttons {
        1 => B::OkCancel,
        2 => B::YesNo,
        3 => B::YesNoCancel,
        _ => B::Ok,
    };
    let answer = message_box(level, "Zotero", text, kind);
    match answer {
        R::Ok | R::Yes => agreed(buttons),
        R::No if buttons == 3 => 1,
        _ => 0,
    }
}

/// Zotero's number for OK or Yes, in a message with this kind of buttons.
fn agreed(buttons: i64) -> i64 {
    match buttons {
        1 | 2 => 1,
        3 => 2,
        _ => 0,
    }
}

fn failure_text(failure: Failure) -> &'static str {
    match failure {
        Failure::NotRunning => {
            app_text!(
                "",
                " could not reach Zotero. Open Zotero, then try again. If you do not have it, it is free from zotero.org."
            )
        }
        Failure::Busy => {
            "Zotero is still working on another command. Finish or close its window, then try again."
        }
        Failure::NotUnderstood => {
            app_text!(
                "Zotero answered in a way ",
                " does not understand. Check that Zotero is up to date."
            )
        }
        Failure::Lost => {
            "Zotero stopped answering before it was done. What it had changed can be undone with Undo."
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_canceled_command_is_refused_and_then_let_finish() {
        let ask = |name: &str| {
            canceled(&Request {
                name: name.into(),
                args: Vec::new(),
            })
        };
        assert!(ask("Field.setText").get("error").is_some());
        assert_eq!(ask("Document.displayAlert"), Json::Number(0.0));
        assert_eq!(ask("Document.activate"), Json::Null);
    }
}
