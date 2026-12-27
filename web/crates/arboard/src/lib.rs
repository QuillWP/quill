//! The part of `arboard`'s interface Quill uses. A page may read the
//! clipboard only when the person pastes, so this gives what the page last
//! learned, and `quill_web_host::clipboard_refresh` asks again.
#![cfg(target_os = "wasi")]

use quill_web_host::Clip;

#[derive(Debug)]
pub enum Error {
    ContentNotAvailable,
}

pub struct Clipboard(());

pub struct Get(());

fn read(kind: Clip) -> Result<String, Error> {
    quill_web_host::clipboard(kind)
        .and_then(|b| String::from_utf8(b).ok())
        .ok_or(Error::ContentNotAvailable)
}

impl Clipboard {
    pub fn new() -> Result<Clipboard, Error> {
        Ok(Clipboard(()))
    }

    pub fn get_text(&mut self) -> Result<String, Error> {
        read(Clip::Text)
    }

    pub fn set_text(&mut self, text: String) -> Result<(), Error> {
        quill_web_host::clipboard_set(&text, None);
        Ok(())
    }

    pub fn set_html(&mut self, html: String, text: Option<String>) -> Result<(), Error> {
        quill_web_host::clipboard_set(&text.unwrap_or_default(), Some(&html));
        Ok(())
    }

    pub fn get(&mut self) -> Get {
        Get(())
    }
}

impl Get {
    pub fn html(self) -> Result<String, Error> {
        read(Clip::Html)
    }
}
