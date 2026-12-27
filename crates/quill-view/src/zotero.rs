//! Talking to Zotero, the reference manager, in the way it talks to word
//! processors over HTTP on this computer (its "HTTP Citing Protocol").
//!
//! Quill sends Zotero a command, such as Add/Edit Citation. Zotero shows its
//! own windows and answers with something for Quill to do: "insert a field",
//! "what fields are there?". Quill does it and sends the result, whose
//! answer is the next thing to do, until Zotero says it is complete.
//! `run` holds that conversation on a thread of its own, since Zotero can
//! take minutes to answer while its window is open; the document's side is
//! in `docview::zotero`, and the app's `app::zotero` joins the two.
//!
//! Where Zotero's documentation and its code disagree, this follows what the
//! code sends and accepts.

pub mod html;
mod http;
pub mod json;

pub use json::Json;

/// What a person can ask Zotero for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Citation,
    Bibliography,
    Refresh,
    Preferences,
    Unlink,
}

impl Command {
    /// Its name in the protocol.
    fn name(self) -> &'static str {
        match self {
            Command::Citation => "addEditCitation",
            Command::Bibliography => "addEditBibliography",
            Command::Refresh => "refresh",
            Command::Preferences => "setDocPrefs",
            Command::Unlink => "removeCodes",
        }
    }
}

/// Something Zotero asks Quill to do. The first argument is always the
/// document's id.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub name: String,
    pub args: Vec<Json>,
}

impl Request {
    /// Argument `i` as text, or "" when it is missing.
    pub fn text(&self, i: usize) -> &str {
        self.args.get(i).and_then(Json::as_str).unwrap_or_default()
    }

    /// Argument `i` as a whole number, or 0.
    pub fn number(&self, i: usize) -> i64 {
        self.args.get(i).and_then(Json::as_i64).unwrap_or(0)
    }

    fn parse(body: &str) -> Option<Request> {
        let v = Json::parse(body)?;
        let name = v.get("command")?.as_str()?.to_string();
        let args = match v.get("arguments") {
            Some(Json::Array(a)) => a.clone(),
            _ => Vec::new(),
        };
        Some(Request { name, args })
    }
}

/// The last thing Zotero asks for; nothing is sent after it.
pub const COMPLETE: &str = "Document.complete";

/// Why a conversation ended early.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// Nothing answers: Zotero is not open.
    NotRunning,
    /// It is in the middle of another command.
    Busy,
    /// Something answered, but not as Zotero does.
    NotUnderstood,
    /// It went away partway through.
    Lost,
}

/// The port Zotero listens on. `QUILL_ZOTERO_PORT` names another, for tests
/// against a stand-in.
pub fn port() -> u16 {
    std::env::var("QUILL_ZOTERO_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(23119)
}

/// An answer that tells Zotero the last request could not be done. It shows
/// `message` to the person, through Quill, and ends the command.
pub fn refusal(message: &str) -> Json {
    Json::object([
        ("error", Json::from("Alert")),
        ("message", Json::from(message)),
        ("stack", Json::from("")),
    ])
}

/// Ask Zotero for `command` on the document `doc`, and pass each thing it
/// asks for to `answer`, until it is complete.
pub fn run(
    port: u16,
    command: Command,
    doc: &str,
    mut answer: impl FnMut(&Request) -> Json,
) -> Result<(), Failure> {
    let start = Json::object([
        ("command", Json::from(command.name())),
        ("docId", Json::from(doc)),
    ]);
    let mut body = post(port, "/connector/document/execCommand", &start, false)?;
    loop {
        let request = Request::parse(&body).ok_or(Failure::NotUnderstood)?;
        let reply = answer(&request);
        if request.name == COMPLETE {
            return Ok(());
        }
        body = post(port, "/connector/document/respond", &reply, true)?;
    }
}

fn post(port: u16, path: &str, body: &Json, started: bool) -> Result<String, Failure> {
    match http::post(port, path, &body.to_string()) {
        Ok((200, body)) => Ok(body),
        Ok((503, _)) => Err(Failure::Busy),
        Ok(_) => Err(Failure::NotUnderstood),
        Err(_) if started => Err(Failure::Lost),
        Err(http::Error::NoAnswer) => Err(Failure::NotRunning),
        Err(http::Error::Broken) => Err(Failure::Lost),
    }
}

/// What `answer`, the bytes of a whole HTTP answer, says: its status, and
/// the request in its body if there is one. The fuzz target reads answers
/// this way, with no Zotero and no network.
#[doc(hidden)]
pub fn read_answer(answer: &[u8]) -> Option<(u16, Option<Request>)> {
    let (status, body) = http::parse(answer)?;
    Some((status, Request::parse(&body)))
}

#[cfg(test)]
pub mod stand_in;
