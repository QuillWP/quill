//! System HTML/RTF/plain-text exchange and Quill's exact selection cache.

use super::clipboard_rich::RichContent;
use quill_core::Document;
use quill_core::document::Fragment;
use quill_core::para::Paragraph;
use quill_core::props::{CharProps, ParaProps};

/// Most clipboard text, and HTML, Quill will read: the text limit is the
/// document's character limit, and the HTML limit is the HTML reader's.
const MAX_CLIP_TEXT: usize = quill_core::limits::MAX_CHARACTERS;
const MAX_CLIP_HTML: usize = 8 << 20;

/// What a paste brings in.
#[derive(Clone)]
pub enum Clip {
    /// Copied inside Quill, with formatting.
    Rich(Box<RichContent>),
    /// Text from another application.
    Plain(String),
    /// A picture another application copied (PNG, JPEG, TIFF and so on),
    /// with no text beside it: a screenshot, or Copy Image in a browser.
    Picture(Vec<u8>),
}

/// A form the Clipboard can be pasted as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Formatted,
    Unformatted,
    Picture,
}

impl Form {
    pub fn name(self) -> &'static str {
        match self {
            Form::Formatted => "Formatted Text",
            Form::Unformatted => "Unformatted Text",
            Form::Picture => "Picture",
        }
    }
}

/// Whether a copied picture is pasted rather than the text copied with it.
/// Programs that copy formatted text often add a picture of it too, so the
/// text wins, unless it is only the picture's web address.
fn picture_wins(text: Option<&str>) -> bool {
    let text = text.map_or("", str::trim);
    text.is_empty()
        || (!text.contains(char::is_whitespace)
            && ["http://", "https://", "file://"]
                .iter()
                .any(|p| text.starts_with(p)))
}

/// The picture a copy holds when it is that one picture and nothing else,
/// which programs that paste only pictures can take too.
fn lone_picture(frag: &Fragment) -> Option<&quill_core::Picture> {
    let [para] = frag.paras.as_slice() else {
        return None;
    };
    if para.text != quill_core::para::chars::OBJECT.to_string() {
        return None;
    }
    match frag.objects.as_slice() {
        [(_, quill_core::Object::Picture(pic))] if !pic.is_stand_in() => Some(pic),
        _ => None,
    }
}

/// Standard clipboard representations plus an exact in-process selection.
pub struct Clipboard {
    system: Option<arboard::Clipboard>,
    rich: Option<Cached>,
    local_text: Option<String>,
    /// What a test says is on the clipboard.
    test_clip: Option<Clip>,
}

struct Cached {
    text: String,
    html: String,
    sequence: Option<u64>,
    content: RichContent,
}

impl Cached {
    fn owns(&self, text: Option<&str>, html: Option<&str>, sequence: Option<u64>) -> bool {
        text == Some(self.text.as_str())
            && match (self.sequence, sequence) {
                (Some(old), Some(now)) => old == now,
                _ => html == Some(self.html.as_str()),
            }
    }
}

impl Default for Clipboard {
    fn default() -> Self {
        Self::new()
    }
}

impl Clipboard {
    pub fn new() -> Self {
        Clipboard {
            // Editing tests must not read or replace the person's clipboard.
            system: quill_base::system_reach::allowed()
                .then(arboard::Clipboard::new)
                .and_then(Result::ok),
            rich: None,
            local_text: None,
            test_clip: None,
        }
    }

    /// A clipboard that never touches the system's, so tests running side
    /// by side do not copy over one another.
    pub fn without_system() -> Self {
        Clipboard {
            system: None,
            rich: None,
            local_text: None,
            test_clip: None,
        }
    }

    pub fn with_test_picture(bytes: Vec<u8>) -> Self {
        Self {
            test_clip: Some(Clip::Picture(bytes)),
            ..Self::without_system()
        }
    }

    pub fn with_test_external_text(doc: Document) -> Self {
        Self {
            test_clip: Some(Clip::Rich(Box::new(RichContent::from_document(doc, None)))),
            ..Self::without_system()
        }
    }

    /// Learn what is on the clipboard before pasting it. Elsewhere it can be
    /// read at any time.
    pub fn refresh(&mut self) {
        #[cfg(target_os = "wasi")]
        if self.system.is_some() {
            quill_web_host::clipboard_refresh();
        }
    }

    /// What Paste would paste, as a fragment (plain text from another
    /// application becomes paragraphs in the default format).
    pub fn fragment(&mut self) -> Option<Fragment> {
        match self.get()? {
            Clip::Rich(f) => Some(f.fragment),
            Clip::Picture(_) => None,
            Clip::Plain(t) => {
                let t = t.replace("\r\n", "\n").replace('\r', "\n");
                let mut lines: Vec<&str> = t.split('\n').collect();
                let ends_with_mark = lines.len() > 1 && lines.last() == Some(&"");
                if ends_with_mark {
                    lines.pop();
                }
                let paras = lines
                    .iter()
                    .map(|l| Paragraph::with_text(l, CharProps::default(), ParaProps::default()))
                    .collect();
                Some(Fragment {
                    paras,
                    ends_with_mark,
                    ..Default::default()
                })
            }
        }
    }

    /// The forms Paste Special can offer for what the Clipboard holds.
    pub fn forms(&mut self) -> Vec<Form> {
        let mut out = match self.get() {
            Some(Clip::Rich(_)) => vec![Form::Formatted, Form::Unformatted],
            Some(Clip::Plain(t)) if !t.is_empty() => vec![Form::Unformatted],
            _ => Vec::new(),
        };
        if self.system.is_some()
            && crate::system_clipboard::clipboard_image()
                .and_then(quill_formats::images::picture)
                .is_some()
        {
            out.push(Form::Picture);
        }
        // A page may not look at the clipboard until the person pastes, so
        // Paste is offered whatever it holds.
        if cfg!(target_os = "wasi") && out.is_empty() {
            out.push(Form::Unformatted);
        }
        out
    }

    pub fn put_text(&mut self, text: &str) {
        self.test_clip = None;
        if let Some(system) = &mut self.system {
            let _ = system.set_text(text.to_string());
        }
        self.rich = None;
        self.local_text = Some(text.to_string());
    }

    pub fn put(&mut self, source: &Document, frag: Fragment) {
        let text = frag.plain_text();
        self.put_with_text(source, frag, text);
    }

    /// Like `put`, with `text` for programs that take plain text only: it
    /// can say more than the copied text, such as list numbers.
    pub fn put_with_text(&mut self, source: &Document, frag: Fragment, mut text: String) {
        self.test_clip = None;
        // What is copied is the text with its tracked changes accepted:
        // other programs can't show them, and Quill's own paste would drop
        // them anyway.
        let frag = quill_core::tracking::accepted_fragment(frag);
        if cfg!(windows) {
            text = text.replace('\n', "\r\n");
        }
        // Preferences > Include Formatted Text in Clipboard: off means
        // pasting gives plain text even within Quill.
        if !quill_base::settings::with(|s| s.formatted_clipboard) {
            self.put_text(&text);
            return;
        }
        let content = RichContent::new(source, frag);
        let doc = content.document();
        let mut html = quill_formats::html::write_clipboard(&doc, content.fragment.ends_with_mark);
        // An ownership marker distinguishes a new external copy containing
        // exactly the same visible text on platforms without a sequence API.
        static NUMBER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        use std::sync::atomic::Ordering;
        html.push_str(&format!(
            "<!--quill-{}-{}-->",
            quill_core::process::id(),
            NUMBER.fetch_add(1, Ordering::Relaxed)
        ));
        if let Some(s) = &mut self.system {
            let published = s.set_html(html.clone(), Some(text.clone())).is_ok()
                || s.set_text(text.clone()).is_ok();
            if published {
                let rtf =
                    quill_formats::rtf::write_clipboard(&doc, content.fragment.ends_with_mark);
                let _ = crate::system_clipboard::put_rtf(&rtf);
                if let Some(pic) = lone_picture(&content.fragment) {
                    let _ = crate::system_clipboard::put_image(&pic.data, pic.format);
                }
            }
        }
        self.rich = Some(Cached {
            text,
            html,
            sequence: self
                .system
                .as_ref()
                .and_then(|_| crate::system_clipboard::sequence()),
            content,
        });
    }

    /// The plain text the last copy offered other programs.
    pub fn plain_text_copied(&self) -> Option<String> {
        self.rich.as_ref().map(|c| c.text.clone())
    }

    /// Our own fragment if the system clipboard still holds what we put
    /// there, otherwise whatever text another application copied.
    pub fn get(&mut self) -> Option<Clip> {
        if let Some(clip) = &self.test_clip {
            return Some(clip.clone());
        }
        if self.system.is_none() {
            return self
                .rich
                .as_ref()
                .map(|c| Clip::Rich(Box::new(c.content.clone())))
                .or_else(|| self.local_text.clone().map(Clip::Plain));
        }
        // The clipboard provider has already built these strings, so the
        // limits stop only what Quill does with them (parsing, pasting).
        let text = self
            .system
            .as_mut()
            .and_then(|s| s.get_text().ok())
            .filter(|t| t.len() <= MAX_CLIP_TEXT);
        let html = self
            .system
            .as_mut()
            .and_then(|s| s.get().html().ok())
            .filter(|h| h.len() <= MAX_CLIP_HTML);
        let sequence = crate::system_clipboard::sequence();
        if let Some(cached) = &self.rich
            && cached.owns(text.as_deref(), html.as_deref(), sequence)
        {
            return Some(Clip::Rich(Box::new(cached.content.clone())));
        }
        // Another application's formatting, with its measurements kept
        // within range like a file's.
        if let Some(bytes) = crate::system_clipboard::rtf()
            && let Ok(mut doc) = quill_formats::rtf::read(&bytes)
        {
            doc.keep_in_bounds();
            crate::font_names::use_family_names(&mut doc);
            return Some(Clip::Rich(Box::new(RichContent::from_document(
                doc,
                text.as_deref(),
            ))));
        }
        if let Some(html) = html
            && let Ok(mut doc) = quill_formats::html::read_clipboard(&html)
            && doc.main.paras.iter().any(|p| !p.text.is_empty())
        {
            doc.keep_in_bounds();
            crate::font_names::use_family_names(&mut doc);
            return Some(Clip::Rich(Box::new(RichContent::from_document(
                doc,
                text.as_deref(),
            ))));
        }
        if picture_wins(text.as_deref())
            && let Some(bytes) = crate::system_clipboard::clipboard_image()
        {
            return Some(Clip::Picture(bytes));
        }
        text.map(Clip::Plain)
    }

    pub fn plain_text(&mut self) -> Option<String> {
        self.system
            .as_mut()
            .and_then(|s| s.get_text().ok())
            .filter(|t| !t.is_empty() && t.len() <= MAX_CLIP_TEXT)
            .or_else(|| match self.get()? {
                Clip::Plain(s) => Some(s),
                Clip::Rich(r) => Some(r.fragment.plain_text()),
                Clip::Picture(_) => None,
            })
            .filter(|t| !t.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_copy_of_one_picture_offers_the_picture_alone() {
        // A PNG header is all the picture needs here.
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend_from_slice(&[0, 0, 0, 40, 0, 0, 0, 20, 8, 2, 0, 0, 0, 1, 2, 3, 4]);
        let pic = quill_core::Picture::from_bytes(png).unwrap();
        let object = quill_core::para::chars::OBJECT.to_string();
        let frag = |texts: &[&str]| Fragment {
            paras: texts
                .iter()
                .map(|t| quill_core::text::from_plain_text(t).main.paras[0].clone())
                .collect(),
            objects: vec![(1, quill_core::Object::Picture(pic.clone()))],
            ..Fragment::default()
        };
        assert!(lone_picture(&frag(&[&object])).is_some());
        assert!(lone_picture(&frag(&[&format!("a{object}")])).is_none());
        assert!(lone_picture(&frag(&[&object, ""])).is_none());
    }

    #[test]
    fn private_clipboard_keeps_rich_content_without_system_ownership() {
        let mut clipboard = Clipboard::without_system();
        let doc = quill_core::text::from_plain_text("private copy");
        let fragment = Fragment {
            paras: doc.main.paras.clone(),
            ..Fragment::default()
        };
        clipboard.put(&doc, fragment);
        assert!(clipboard.rich.as_ref().unwrap().sequence.is_none());
        assert_eq!(clipboard.plain_text().as_deref(), Some("private copy"));
        assert_eq!(clipboard.forms(), [Form::Formatted, Form::Unformatted]);
        clipboard.put_text("plain copy");
        assert!(matches!(clipboard.get(), Some(Clip::Plain(text)) if text == "plain copy"));
    }

    #[test]
    fn a_copied_picture_wins_only_over_no_text_or_its_address() {
        assert!(picture_wins(None));
        assert!(picture_wins(Some("  ")));
        assert!(picture_wins(Some("https://example.com/cat.png")));
        assert!(!picture_wins(Some("A paragraph copied from Word")));
        assert!(!picture_wins(Some("see https://example.com")));
    }

    #[test]
    fn equal_plain_text_does_not_reuse_stale_formatting_after_an_external_copy() {
        let doc = Document::new();
        let mut cache = Cached {
            text: "same text".into(),
            html: "<b>same text</b><!--unique-->".into(),
            sequence: Some(3),
            content: RichContent::new(&doc, Fragment::default()),
        };
        assert!(cache.owns(Some("same text"), None, Some(3)));
        assert!(!cache.owns(Some("same text"), None, Some(4)));
        assert!(!cache.owns(None, None, Some(3)));
        cache.sequence = None;
        assert!(cache.owns(Some("same text"), Some(&cache.html), None));
        assert!(!cache.owns(Some("same text"), Some("<i>same text</i>"), None));
    }

    #[test]
    fn text_deleted_from_a_note_is_not_copied() {
        use quill_core::{Position, StoryId, revision};
        let mut doc = quill_core::text::from_plain_text("Body");
        let chp = doc.main.paras[0].chp_of_char(0);
        doc.insert_note(Position::new(0, 4), chp, None);
        doc.insert_annotation(Position::new(0, 0), chp, Default::default());
        let gone = quill_core::CharProps {
            rev: revision::intern(revision::Revision {
                deleted: Some(revision::Stamp::new("Ada", "2026-12-25T00:00:00Z")),
                ..Default::default()
            }),
            ..chp
        };
        for story in [StoryId::Notes, StoryId::Annotations] {
            let mut text = doc.story(story).clone();
            let end = text.paras[0].len();
            text.paras[0].insert(end, "SECRET", gone);
            text.paras[0].insert(end, "Kept", chp);
            if story == StoryId::Notes {
                doc.set_notes(text);
            } else {
                doc.set_annotations(text);
            }
        }
        let end = Position::new(0, doc.main.paras[0].len());
        let fragment = doc.copy(StoryId::Main, Position::new(0, 0), end);
        let mut clipboard = Clipboard::without_system();
        clipboard.put_with_text(&doc, fragment, "Body".into());
        let content = clipboard.rich.unwrap().content;
        assert_eq!(content.fragment.notes.len(), 2);
        for note in &content.fragment.notes {
            assert!(note.paras[0].text.starts_with(note.kind.mark()));
            assert!(note.paras[0].text.ends_with("Kept"), "{:?}", note.paras);
        }
        let rtf = quill_formats::rtf::write_clipboard(&content.document(), false);
        let rtf = String::from_utf8_lossy(&rtf);
        assert!(rtf.contains("Kept") && !rtf.contains("SECRET"), "{rtf}");
    }
}
