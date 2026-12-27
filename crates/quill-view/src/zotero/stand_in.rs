//! A stand-in for Zotero, to test against. It listens as Zotero does,
//! refuses the requests Zotero's server refuses, and carries out a command
//! with the same requests in the same order as Zotero's own code
//! (`integration.js` and `httpIntegrationClient.js`), written from reading
//! those and not copied. Its "library" and citation style are made up:
//! numbers in brackets, or notes. `tools/fake_zotero.py` is the same for
//! testing a built Quill.

use super::Json;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread::JoinHandle;

/// What the person does in Zotero's windows during one command.
#[derive(Clone, Debug, Default)]
pub struct Choice {
    /// The works picked in the citation dialog; none is Cancel.
    pub works: Vec<&'static str>,
    /// The style picked in Document Preferences: true for notes.
    pub notes: bool,
}

/// Start a stand-in for one command. Gives its port and, when done, every
/// request it made and the answer it got.
pub fn start(choice: Choice) -> (u16, JoinHandle<Vec<(String, Json)>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let thread = std::thread::spawn(move || {
        let (mut stream, path, body) = accept(&listener);
        assert_eq!(path, "/connector/document/execCommand");
        let command = body.get("command").unwrap().as_str().unwrap().to_string();
        let doc = body.get("docId").unwrap().as_str().unwrap().to_string();
        stream.flush().unwrap();
        let mut z = Zotero {
            listener,
            waiting: Some(stream),
            doc,
            log: Vec::new(),
        };
        if z.command(&command, &choice).is_err() {
            z.call("Document.activate", vec![]).unwrap();
        }
        z.complete();
        z.log
    });
    (port, thread)
}

/// Read a request as Zotero's server does, failing on any it would refuse.
fn accept(listener: &TcpListener) -> (TcpStream, String, Json) {
    let (stream, _) = listener.accept().unwrap();
    let mut r = BufReader::new(stream);
    let mut line = String::new();
    r.read_line(&mut line).unwrap();
    let path = line.split(' ').nth(1).unwrap().to_string();
    assert!(line.starts_with("POST "), "{line}");
    let mut headers = HashMap::new();
    loop {
        line.clear();
        r.read_line(&mut line).unwrap();
        let Some((k, v)) = line.trim_end().split_once(':') else {
            break;
        };
        headers.insert(k.to_ascii_lowercase(), v.trim().to_string());
    }
    let host = &headers["host"];
    assert!(host.starts_with("127.0.0.1") || host.starts_with("localhost"));
    assert_eq!(headers["content-type"], "application/json");
    assert!(!headers["user-agent"].starts_with("Mozilla/"));
    assert!(!headers.contains_key("origin"));
    let mut body = vec![0; headers["content-length"].parse().unwrap()];
    r.read_exact(&mut body).unwrap();
    let body = Json::parse(std::str::from_utf8(&body).unwrap()).unwrap();
    (r.into_inner(), path, body)
}

struct Zotero {
    listener: TcpListener,
    /// The request Quill is waiting on.
    waiting: Option<TcpStream>,
    doc: String,
    log: Vec<(String, Json)>,
}

/// The document answered with an error.
#[derive(Debug)]
struct Refused;

#[derive(Clone, Debug)]
struct Field {
    id: Json,
    code: String,
    text: String,
    note: i64,
}

impl Field {
    fn new(v: &Json) -> Field {
        let text = |k: &str| v.get(k).unwrap().as_str().unwrap().to_string();
        Field {
            id: v.get("id").unwrap().clone(),
            code: text("code"),
            text: text("text"),
            note: v.get("noteIndex").unwrap().as_i64().unwrap(),
        }
    }

    fn is_citation(&self) -> bool {
        self.code.starts_with("ITEM")
    }

    /// The works a citation's code names.
    fn works(&self) -> Vec<String> {
        let json = self.code.strip_prefix("ITEM CSL_CITATION ").unwrap();
        let v = Json::parse(json).unwrap();
        let items = v.get("citationItems").unwrap().as_array().to_vec();
        let id = |i: &Json| i.get("id").unwrap().as_str().unwrap().to_string();
        items.iter().map(id).collect()
    }
}

impl Zotero {
    fn send(&mut self, name: &str, mut args: Vec<Json>) {
        if name != "Application.getActiveDocument" {
            args.insert(0, Json::from(self.doc.as_str()));
        }
        let body = Json::object([
            ("command", Json::from(name)),
            ("arguments", Json::Array(args)),
        ])
        .to_string();
        let mut s = self.waiting.take().unwrap();
        // As Zotero's server writes it: no length, closed at the end.
        write!(
            s,
            "HTTP/1.0 200 OK\r\nX-Zotero-Version: 7\r\nContent-Type: application/json\r\n\r\n{body}"
        )
        .unwrap();
    }

    fn call(&mut self, name: &str, args: Vec<Json>) -> Result<Json, Refused> {
        self.send(name, args);
        let (stream, path, reply) = accept(&self.listener);
        assert_eq!(path, "/connector/document/respond");
        self.waiting = Some(stream);
        self.log.push((name.to_string(), reply.clone()));
        if reply.get("error").is_some() {
            return Err(Refused);
        }
        Ok(reply)
    }

    /// Nothing answers this.
    fn complete(&mut self) {
        self.send("Document.complete", vec![]);
    }

    fn fields(&mut self) -> Result<Vec<Field>, Refused> {
        let all = self.call("Document.getFields", vec![Json::from("Http")])?;
        Ok(all.as_array().iter().map(Field::new).collect())
    }

    fn on_field(&mut self, name: &str, f: &Field, more: Vec<Json>) -> Result<Json, Refused> {
        let mut args = vec![f.id.clone()];
        args.extend(more);
        self.call(name, args)
    }

    fn command(&mut self, command: &str, choice: &Choice) -> Result<(), Refused> {
        let app = self.call("Application.getActiveDocument", vec![])?;
        assert_eq!(app.get("documentID").unwrap().as_str(), Some(&*self.doc));
        assert_eq!(app.get("outputFormat").unwrap().as_str(), Some("html"));
        let data = self.call("Document.getDocumentData", vec![])?;
        let old = data.as_str().unwrap().to_string();
        let mut notes = old.contains("notes");
        if old.is_empty() {
            notes = choice.notes;
        }
        match command {
            "addEditCitation" => self.cite(choice, notes)?,
            "addEditBibliography" => self.bibliography(notes)?,
            "refresh" => self.update(notes)?,
            "setDocPrefs" => {
                notes = choice.notes;
                let citations: Vec<Field> = self.fields()?;
                let citations: Vec<_> = citations.iter().filter(|f| f.is_citation()).collect();
                let ids = citations.iter().map(|f| f.id.clone()).collect();
                let kind = Json::Number(f64::from(notes as u8));
                let kinds = vec![kind; citations.len()];
                let args = vec![Json::Array(ids), Json::from("Http"), Json::Array(kinds)];
                self.call("Document.convert", args)?;
                self.update(notes)?;
            }
            "removeCodes" => {
                let args = [Json::from("Unlink?"), Json::Number(2.0), Json::Number(1.0)];
                let ok = self.call("Document.displayAlert", args.into())?;
                if ok.as_i64() == Some(1) {
                    for f in self.fields()?.iter().rev() {
                        self.on_field("Field.removeCode", f, vec![])?;
                    }
                }
            }
            other => panic!("{other}"),
        }
        let data = format!(
            r#"<data data-version="3"><pref name="fieldType" value="Http"/>{}</data>"#,
            if notes { "notes" } else { "text" }
        );
        self.call("Document.setDocumentData", vec![Json::from(&*data)])?;
        Ok(())
    }

    /// The field at the insertion point, or a new one.
    fn field_here(&mut self, notes: bool) -> Result<(Field, bool), Refused> {
        let here = self.call("Document.cursorInField", vec![Json::from("Http")])?;
        if here != Json::Null {
            return Ok((Field::new(&here), false));
        }
        let can = self.call("Document.canInsertField", vec![Json::from("Http")])?;
        assert_eq!(can, Json::Bool(true));
        let kind = Json::Number(f64::from(notes as u8));
        let f = self.call("Document.insertField", vec![Json::from("Http"), kind])?;
        let f = Field::new(&f);
        self.on_field("Field.setCode", &f, vec![Json::from("TEMP")])?;
        Ok((f, true))
    }

    fn cite(&mut self, choice: &Choice, notes: bool) -> Result<(), Refused> {
        let (f, new) = self.field_here(notes)?;
        let all = self.fields()?;
        assert!(all.iter().any(|g| g.id == f.id));
        if choice.works.is_empty() {
            if new {
                self.on_field("Field.delete", &f, vec![])?;
            }
            return Ok(());
        }
        let items: Vec<Json> = choice
            .works
            .iter()
            .map(|w| Json::object([("id", Json::from(*w))]))
            .collect();
        let code = Json::object([
            ("citationID", f.id.clone()),
            ("citationItems", Json::Array(items)),
        ]);
        let code = format!("ITEM CSL_CITATION {code}");
        self.on_field("Field.setCode", &f, vec![Json::from(&*code)])?;
        self.update(notes)
    }

    fn bibliography(&mut self, notes: bool) -> Result<(), Refused> {
        let (f, _) = self.field_here(false)?;
        let code = "BIBL {\"uncited\":[]} CSL_BIBLIOGRAPHY";
        self.on_field("Field.setCode", &f, vec![Json::from(code)])?;
        self.update(notes)
    }

    /// Number the works in the order they are cited, and set the text of
    /// every field that shows something else.
    fn update(&mut self, notes: bool) -> Result<(), Refused> {
        let fields = self.fields()?;
        let mut order: Vec<String> = Vec::new();
        for f in fields.iter().filter(|f| f.is_citation()) {
            assert_eq!(f.note > 0, notes, "{f:?}");
            for w in f.works() {
                if !order.contains(&w) {
                    order.push(w);
                }
            }
        }
        let number = |w: &String| order.iter().position(|o| o == w).unwrap() + 1;
        for f in fields.iter().filter(|f| f.is_citation()) {
            let works = f.works();
            let (html, plain) = if notes {
                let names = works.join(", ");
                (format!("<i>{names}</i>."), format!("{names}."))
            } else {
                let n: Vec<String> = works.iter().map(|w| number(w).to_string()).collect();
                let n = n.join(", ");
                (format!("[<b>{n}</b>]"), format!("[{n}]"))
            };
            if f.text != plain {
                let args = vec![Json::from(&*html), Json::Bool(true)];
                self.on_field("Field.setText", f, args)?;
            }
        }
        for f in fields.iter().filter(|f| f.code.starts_with("BIBL")) {
            let n = |n: i32| Json::Number(n.into());
            let style = [
                n(-384),
                n(384),
                n(240),
                n(120),
                Json::Array(vec![n(384)]),
                n(1),
            ];
            self.call("Document.setBibliographyStyle", style.into())?;
            let entries: String = order
                .iter()
                .map(|w| format!("  <div class=\"csl-entry\">\n    <div class=\"csl-left-margin\">[{}]</div><div class=\"csl-right-inline\">{w}, <i>Book</i>.</div>\n  </div>\n", number(w)))
                .collect();
            let html = format!("<div class=\"csl-bib-body\">\n{entries}</div>");
            let args = vec![Json::from(&*html), Json::Bool(true)];
            self.on_field("Field.setText", f, args)?;
        }
        Ok(())
    }
}
