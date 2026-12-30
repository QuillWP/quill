//! Hyperlinks: finding the link at the cursor, making and changing one
//! (Edit > Hyperlink), taking links off, and following one.

use super::{DocView, MAIN};
use quill_base::commands::Cmd;
use quill_core::Link;
use quill_core::para::chars;
use quill_core::props::Rgb;
use quill_core::{APP_NAME, app_text};
use quill_core::{Position, Selection};

/// The text the Hyperlink dialog works on, and the link it has now.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkTarget {
    pub start: Position,
    pub end: Position,
    /// The text as it is, for the dialog's "Text to link" field.
    pub text: String,
    /// The link the text already is (0 for none), whose settings the
    /// dialog starts from.
    pub link: u32,
    /// The first link in a selection that runs past it (0 for none), which
    /// the dialog offers to stretch over the whole selection.
    pub within: u32,
    /// The color of the linked text.
    pub color: Rgb,
}

impl DocView {
    /// The whole link around the main text position `at`, if there is one.
    fn link_around(&self, at: Position) -> Option<(Position, Position, u32)> {
        let (s, e, link) = self.doc.main.paras[at.para].link_range(at.offset)?;
        Some((Position::new(at.para, s), Position::new(at.para, e), link))
    }

    /// What the Hyperlink dialog edits: with nothing selected, the link the
    /// cursor is in (or an empty spot for a new one); otherwise the
    /// selection, grown to the whole link when it lies inside one.
    pub fn link_target(&self) -> LinkTarget {
        let (s, e) = self.sel.range();
        let around = self
            .link_around(s)
            .filter(|&(ls, le, _)| ls <= s && e <= le);
        let (start, end, link) = match around {
            Some(found) if s == e || found.0 <= s => found,
            _ => (s, e, 0),
        };
        let text = if start == end {
            String::new()
        } else {
            self.doc.copy(MAIN, start, end).plain_text()
        };
        let within = if link == 0 && s != e {
            self.first_link_in(s, e)
        } else {
            None
        };
        let color = match (link, within) {
            (0, None) => self
                .doc
                .styles
                .find_character("Hyperlink")
                .and_then(|id| self.doc.styles.character(id))
                .map_or(quill_core::link::BROWSER_BLUE, |s| {
                    s.format
                        .resolved(self.doc.styles.get(self.current_pap().style).chp)
                        .color
                }),
            (0, Some((_, color))) => color,
            _ => {
                self.doc.main.paras[start.para]
                    .chp_of_char(start.offset)
                    .color
            }
        };
        LinkTarget {
            start,
            end,
            text,
            link,
            within: within.map_or(0, |(id, _)| id),
            color,
        }
    }

    /// The first link in `s..e`, and its color.
    fn first_link_in(&self, s: Position, e: Position) -> Option<(u32, Rgb)> {
        let paras = &self.doc.main.paras;
        (s.para..=e.para).find_map(|i| {
            let p = &paras[i];
            let a = if i == s.para { s.offset } else { 0 };
            let b = if i == e.para { e.offset } else { p.len() };
            p.run_bounds()
                .find(|(rs, re, c)| c.link != 0 && *rs < b && *re > a)
                .map(|(_, _, c)| (c.link, c.color))
        })
    }

    /// Make `target`'s text into `link`, shown in `color` and underlined.
    /// Text the dialog changed replaces the old; text it left alone keeps
    /// its own formatting apart from the link's color and underline. A link
    /// that only goes somewhere else now keeps all of its formatting.
    pub fn apply_link(&mut self, target: &LinkTarget, text: &str, link: Link, color: Rgb) {
        let id = quill_core::link::intern(link);
        self.doc.begin(Cmd::Hyperlink.title(), self.sel);
        let (start, mut end) = (target.start, target.end);
        if text != target.text || start == end {
            let at = if start == end {
                start
            } else {
                self.delete_range(start, end)
            };
            let chp = self.doc.main.paras[at.para].chp_at(at.offset);
            // Line ends in the field become line breaks, not paragraphs.
            let text: String = text
                .chars()
                .map(|c| if c == '\n' { chars::LINE_BREAK } else { c })
                .filter(|c| !c.is_control() || *c == chars::LINE_BREAK || *c == '\t')
                .collect();
            end = self.doc.insert_text(MAIN, at, &text, chp);
        }
        let keeps_look = target.link != 0 && text == target.text && color == target.color;
        if keeps_look && id != 0 {
            let mut relink = |look: &mut quill_core::CharProps| look.link = id;
            self.doc.format_chars(MAIN, start, end, &mut relink);
        } else {
            self.doc.set_link(MAIN, start, end, id, color);
        }
        self.editing.typing_chp = None;
        self.finish_edit(Selection::caret(end));
    }

    /// Take the link off `start..end`: its text goes back to the
    /// paragraph's color with no underline.
    pub fn remove_link_from(&mut self, start: Position, end: Position) {
        self.doc.begin(Cmd::RemoveHyperlink.title(), self.sel);
        self.doc.set_link(MAIN, start, end, 0, Rgb::BLACK);
        self.editing.typing_chp = None;
        let sel = self.sel;
        self.finish_edit(sel);
    }

    /// Remove Link: the link the cursor is in, or every link the selection
    /// touches, each one whole.
    pub fn remove_links(&mut self) {
        let (mut s, mut e) = self.sel.range();
        if let Some((ls, _, _)) = self.link_around(s) {
            s = s.min(ls);
        }
        if let Some((_, le, _)) = self.link_around(e) {
            e = e.max(le);
        }
        if s != e {
            self.remove_link_from(s, e);
        }
    }

    /// Whether the cursor is in a link or the selection holds one.
    pub fn has_link(&self) -> bool {
        let (s, e) = self.sel.range();
        if self.link_around(s).is_some() {
            return true;
        }
        let paras = &self.doc.main.paras;
        (s.para..=e.para).any(|i| {
            let p = &paras[i];
            let a = if i == s.para { s.offset } else { 0 };
            let b = if i == e.para { e.offset } else { p.len() };
            p.run_bounds()
                .any(|(rs, re, c)| c.link != 0 && rs < b && re > a)
        })
    }

    /// The address of the link at window point (`wx`, `wy`): linked text
    /// there, or a picture with a link of its own. Control-click asks
    /// before opening it; ⌘-click opens it (see `mouse_down`).
    pub fn link_at(&self, wx: f32, wy: f32) -> Option<String> {
        let (pos, _) = self.hit(wx, wy);
        self.link_url_near(pos)
            .or_else(|| self.picture_link_at(wx, wy, pos))
    }

    /// The address of the link a click at `at` landed on: a click falls
    /// between two characters, so either one counts.
    pub fn link_url_near(&self, at: Position) -> Option<String> {
        let before = Position::new(at.para, at.offset.saturating_sub(1));
        self.link_url_at(at)
            .or_else(|| self.link_url_at(before).filter(|_| at.offset > 0))
    }

    /// Open `url`, saying so in the status line if Quill won't. A link to
    /// a file on this computer is shown in the Finder, never opened (see
    /// `show_file_link`).
    pub fn open_link(&mut self, url: &str) {
        if is_file_link(url) {
            self.show_file_link(url);
        } else if !follow(url) {
            self.status = Some(format!(
                "{APP_NAME} does not open links like {}",
                shortened(url.trim(), 80)
            ));
        }
    }

    /// A file: link: say where it goes, with a word of warning, and on OK
    /// show the file in the Finder, selected. Quill never opens it, so a
    /// link to a program or script in someone else's document cannot run
    /// it. The question can be turned off with "Don't show this again".
    fn show_file_link(&mut self, url: &str) {
        let Some(path) = file_link_path(url) else {
            self.status = Some(app_text!("", " shows only files on this computer.").into());
            return;
        };
        use quill_base::settings::Warning;
        if quill_base::settings::shows(Warning::FileLink) {
            let (go, ticked) = crate::questions::confirm_once(
                &format!("Show this file in the {FILE_VIEWER}?"),
                &format!(
                    "The link goes to {}.\n\n{APP_NAME} shows the file without opening it. Open it \
                     only if you know what it is: a file someone else links to can be a program.",
                    path.display()
                ),
                &format!("Show in {FILE_VIEWER}"),
            );
            if ticked {
                quill_base::settings::suppress(Warning::FileLink);
            }
            if !go {
                return;
            }
        }
        if !reveal(&path) || !path.exists() {
            self.status = Some(format!(
                "{APP_NAME} can't find {}. It may have moved, or be somewhere {APP_NAME} can't look.",
                shortened(&path.display().to_string(), 80)
            ));
        }
    }

    /// The address of the link at main text position `at`: the character
    /// there, not the one before it, so a click just past a link misses.
    pub fn link_url_at(&self, at: Position) -> Option<String> {
        let p = self.doc.main.paras.get(at.para)?;
        if at.offset >= p.len() {
            return None;
        }
        let link = p.chp_of_char(at.offset).link;
        quill_core::link::get(link).map(|l| l.url.clone())
    }
}

/// Open `url` in the program the system uses for it: the browser for web
/// addresses, Mail for mailto: and so on. Only schemes a link should open
/// are passed on, so a document cannot run a program by linking to it.
pub fn follow(url: &str) -> bool {
    let url = url.trim();
    let scheme = url
        .split_once(':')
        .map(|(s, _)| s.to_ascii_lowercase())
        .unwrap_or_default();
    let url = if scheme.is_empty() && url.contains('.') && !url.contains(' ') {
        // "example.com" with no scheme, as people often type.
        format!("https://{url}")
    } else if ["http", "https", "mailto"].contains(&scheme.as_str()) {
        url.to_string()
    } else {
        return false;
    };
    if quill_base::system_reach::held_back() {
        return true;
    }
    // NSWorkspace rather than running /usr/bin/open: it is the supported
    // way, and it works in the App Sandbox.
    #[cfg(target_os = "macos")]
    let opened = {
        use objc2::runtime::{AnyObject, Bool};
        use objc2::{class, msg_send};
        use objc2_foundation::NSString;
        let text = NSString::from_str(&url);
        // SAFETY: plain Foundation and AppKit class methods; a nil URL (text
        // NSURL cannot parse) is checked before it is used.
        unsafe {
            let link: *mut AnyObject = msg_send![class!(NSURL), URLWithString: &*text];
            if link.is_null() {
                false
            } else {
                let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
                let done: Bool = msg_send![workspace, openURL: link];
                done.as_bool()
            }
        }
    };
    #[cfg(target_os = "windows")]
    let opened = {
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        use windows::core::{HSTRING, PCWSTR};

        let wide = HSTRING::from(url);
        let result = unsafe {
            ShellExecuteW(
                None,
                PCWSTR::null(),
                &wide,
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        result.0 as usize > 32
    };
    #[cfg(target_os = "wasi")]
    let opened = quill_web_host::open_url(&url);
    #[cfg(not(any(target_os = "macos", target_os = "wasi", target_os = "windows")))]
    let opened = std::process::Command::new("xdg-open")
        .arg(&url)
        .spawn()
        .is_ok();
    opened
}

/// What the system's file browser is called, for a file link's question.
#[cfg(target_os = "macos")]
const FILE_VIEWER: &str = "Finder";
#[cfg(target_os = "windows")]
const FILE_VIEWER: &str = "File Explorer";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const FILE_VIEWER: &str = "file manager";

/// `text` cut to `max` characters, with "…" where it was cut.
fn shortened(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

/// Whether `url` links to a file (file:).
pub fn is_file_link(url: &str) -> bool {
    url.trim()
        .get(..5)
        .is_some_and(|s| s.eq_ignore_ascii_case("file:"))
}

/// The path a file: link names on this computer, with %20 and the like
/// decoded: file:///Users/me/a%20b.pdf is /Users/me/a b.pdf. None for a
/// file on another computer (file://server/...), or a link that is not a
/// file's or does not decode.
pub fn file_link_path(url: &str) -> Option<std::path::PathBuf> {
    let url = url.trim();
    if !is_file_link(url) {
        return None;
    }
    let rest = &url[5..];
    let rest = match rest.strip_prefix("//") {
        Some(r) => r.strip_prefix("localhost").unwrap_or(r),
        None => rest,
    };
    if !rest.starts_with('/') {
        return None;
    }
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    let mut bytes = Vec::with_capacity(rest.len());
    let mut it = rest.bytes();
    while let Some(b) = it.next() {
        if b == b'%' {
            let hex = [it.next()?, it.next()?];
            let hex = std::str::from_utf8(&hex).ok()?;
            bytes.push(u8::from_str_radix(hex, 16).ok()?);
        } else {
            bytes.push(b);
        }
    }
    let path = String::from_utf8(bytes).ok()?;
    // file:///C:/Users/... is C:/Users/... on Windows.
    #[cfg(target_os = "windows")]
    let path = match path.as_bytes() {
        [b'/', drive, b':', ..] if drive.is_ascii_alphabetic() => path[1..].to_string(),
        _ => path,
    };
    // Checked once decoded, since a slash can be written %2F.
    if cfg!(target_os = "windows") && names_other_computer(&path) {
        return None;
    }
    Some(std::path::PathBuf::from(path))
}

/// Whether Windows takes `path` as one on another computer (\\server\share)
/// or one that can name such a path (\\?\UNC\..., \??\UNC\...). It reads
/// / and \ alike. Elsewhere such a path is an ordinary local one.
fn names_other_computer(path: &str) -> bool {
    let slash = |b: Option<&u8>| matches!(b, Some(b'/' | b'\\'));
    let b = path.as_bytes();
    slash(b.first()) && (slash(b.get(1)) || b.get(1) == Some(&b'?'))
}

/// Show the file at `path` selected in the system's file browser, without
/// opening it. Returns whether that was handed on.
pub fn reveal(path: &std::path::Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        use objc2::runtime::AnyObject;
        use objc2::{class, msg_send};
        use objc2_foundation::NSString;
        let text = NSString::from_str(&path.to_string_lossy());
        // SAFETY: plain Foundation and AppKit class methods on objects made
        // here; NSURL's fileURLWithPath: never returns nil for a string.
        unsafe {
            let file: *mut AnyObject = msg_send![class!(NSURL), fileURLWithPath: &*text];
            if file.is_null() {
                return false;
            }
            let files: *mut AnyObject = msg_send![class!(NSArray), arrayWithObject: file];
            let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
            let _: () = msg_send![workspace, activateFileViewerSelectingURLs: files];
        }
        true
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(format!("/select,{}", path.display()))
            .spawn()
            .is_ok()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        // A file manager is opened on the folder; it is not asked to open
        // the file.
        path.parent().is_some_and(|folder| {
            std::process::Command::new("xdg-open")
                .arg(folder)
                .spawn()
                .is_ok()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docview::Clipboard;
    use quill_base::commands::Cmd;
    use quill_core::props::Underline;

    fn view(text: &str) -> DocView {
        DocView::new(quill_core::text::from_plain_text(text), "Links".into())
    }

    #[test]
    fn a_file_link_names_a_path_on_this_computer() {
        assert!(is_file_link(" FILE:///tmp/a"));
        assert!(!is_file_link("https://example.com"));
        let path = |u| file_link_path(u).map(|p| p.to_string_lossy().into_owned());
        assert_eq!(
            path("file:///Users/me/My%20Notes.pdf").as_deref(),
            Some("/Users/me/My Notes.pdf")
        );
        assert_eq!(
            path("file://localhost/tmp/a.txt").as_deref(),
            Some("/tmp/a.txt")
        );
        assert_eq!(
            path("file:/tmp/b.txt#page=2").as_deref(),
            Some("/tmp/b.txt")
        );
        assert_eq!(path("file:///caf%C3%A9").as_deref(), Some("/café"));
        // Another computer's file, a broken escape and other links: none.
        assert_eq!(path("file://server/share/a.txt"), None);
        assert_eq!(path("file:///a%2"), None);
        assert_eq!(path("https://example.com/a"), None);
        assert_eq!(shortened("abcdef", 3), "abc…");
        assert_eq!(shortened("abc", 3), "abc");
    }

    #[test]
    fn only_web_and_mail_links_are_followed() {
        for url in [
            "ftp://example.com/file",
            "tel:+15551234",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "C:\\Windows\\notepad.exe",
        ] {
            assert!(!follow(url), "{url}");
        }
    }

    #[test]
    fn make_change_and_remove_a_link() {
        let mut v = view("Read the manual first");
        v.sel = Selection::new(Position::new(0, 9), Position::new(0, 15));
        let t = v.link_target();
        assert_eq!(t.text, "manual");
        assert_eq!(t.link, 0);
        v.apply_link(
            &t,
            "manual",
            Link::new("https://example.com/manual"),
            quill_core::link::BROWSER_BLUE,
        );
        let p = &v.doc.main.paras[0];
        assert_eq!(p.text, "Read the manual first");
        let c = p.chp_of_char(10);
        assert_eq!(quill_core::link::url(c.link), "https://example.com/manual");
        assert_eq!(c.underline, Underline::Single);
        assert_eq!(c.color, quill_core::link::BROWSER_BLUE);
        assert_eq!(p.chp_of_char(8).link, 0);
        assert_eq!(p.chp_of_char(15).link, 0);

        // The cursor anywhere in it finds the whole link again.
        v.sel = Selection::caret(Position::new(0, 12));
        let t = v.link_target();
        assert_eq!((t.start.offset, t.end.offset), (9, 15));
        assert_eq!(t.text, "manual");
        assert_ne!(t.link, 0);
        assert!(v.has_link());

        // New text replaces the old, still linked.
        v.apply_link(
            &t,
            "guide",
            Link::new("https://example.com/guide"),
            quill_core::link::BROWSER_BLUE,
        );
        let p = &v.doc.main.paras[0];
        assert_eq!(p.text, "Read the guide first");
        assert_eq!(
            quill_core::link::url(p.chp_of_char(9).link),
            "https://example.com/guide"
        );
        assert_eq!(
            v.link_url_at(Position::new(0, 9)).as_deref(),
            Some("https://example.com/guide")
        );
        assert_eq!(v.link_url_at(Position::new(0, 14)), None);

        v.sel = Selection::caret(Position::new(0, 11));
        v.remove_links();
        let p = &v.doc.main.paras[0];
        assert!(p.runs.iter().all(|r| r.chp.link == 0));
        assert_eq!(p.chp_of_char(10).underline, Underline::None);
        assert!(!v.has_link());
        assert!(v.doc.undo().is_some());
        assert_ne!(v.doc.main.paras[0].chp_of_char(10).link, 0);

        // A selection over the link and other text: the link goes, and the
        // other text keeps its own red and underline.
        let red = quill_core::props::Rgb(0xCC0000);
        v.doc.begin("Format", v.sel);
        v.doc
            .format_chars(MAIN, Position::new(0, 0), Position::new(0, 4), |c| {
                c.color = red;
                c.underline = Underline::Double;
            });
        v.doc.commit(v.sel);
        v.sel = Selection::new(Position::new(0, 0), Position::new(0, 20));
        v.remove_links();
        let p = &v.doc.main.paras[0];
        assert!(p.runs.iter().all(|r| r.chp.link == 0));
        assert_eq!(p.chp_of_char(1).color, red);
        assert_eq!(p.chp_of_char(1).underline, Underline::Double);
        assert_eq!(p.chp_of_char(10).underline, Underline::None);
    }

    /// Another address alone leaves the look and the styles as they were.
    /// Another color is a change of the look.
    #[test]
    fn another_address_changes_nothing_else() {
        let mut v = view("a link");
        let old = quill_core::link::intern(Link::new("https://example.com/old"));
        let (s, e) = (Position::new(0, 2), Position::new(0, 6));
        v.doc.begin("Set Up", v.sel);
        v.doc.format_chars(MAIN, s, e, |look| look.link = old);
        v.doc
            .format_chars(MAIN, s, Position::new(0, 4), |look| look.bold = true);
        v.doc.commit(v.sel);
        v.sel = Selection::caret(Position::new(0, 3));
        let (before, t) = (v.doc.clone(), v.link_target());
        let new = Link::new("https://example.com/new");
        v.apply_link(&t, "link", new.clone(), t.color);
        let id = v.doc.main.paras[0].chp_of_char(2).link;
        assert_eq!(quill_core::link::url(id), new.url);
        assert_eq!(v.doc.styles, before.styles);
        let mut expected = before.main.paras[0].clone();
        expected.format_range(2, 6, &mut |look| look.link = id);
        assert_eq!(v.doc.main.paras[0], expected);
        assert!(v.doc.undo().is_some());
        assert_eq!(v.doc.main, before.main);

        v.apply_link(&t, "link", new, Rgb(0xAA0000));
        let look = v.doc.main.paras[0].chp_of_char(5);
        assert_eq!(
            (look.color, look.underline),
            (Rgb(0xAA0000), Underline::Single)
        );
    }

    #[test]
    fn a_new_link_at_the_cursor_inserts_its_text() {
        let mut v = view("See ");
        v.sel = Selection::caret(Position::new(0, 4));
        let t = v.link_target();
        assert_eq!(t.text, "");
        v.apply_link(
            &t,
            "this page",
            Link::new("https://example.com/"),
            quill_core::link::BROWSER_BLUE,
        );
        let p = &v.doc.main.paras[0];
        assert_eq!(p.text, "See this page");
        assert_ne!(p.chp_of_char(4).link, 0);
        assert_eq!(v.sel, Selection::caret(Position::new(0, 13)));
        // Typing goes on after the link, not in it.
        v.type_text(" now");
        let p = &v.doc.main.paras[0];
        assert_eq!(p.chp_of_char(14).link, 0);
        assert_eq!(p.chp_of_char(14).underline, Underline::None);
    }

    #[test]
    fn typed_addresses_are_recognised_without_trailing_punctuation() {
        use super::super::editing::typed_address;
        let link = |w: &str| typed_address(w).map(|(range, url)| (w[range].to_string(), url));
        assert_eq!(
            link("https://example.com/a?b=1."),
            Some((
                "https://example.com/a?b=1".into(),
                "https://example.com/a?b=1".into()
            ))
        );
        assert_eq!(
            link("(http://example.com)."),
            Some(("http://example.com".into(), "http://example.com".into()))
        );
        assert_eq!(
            link("http://en.wikipedia.org/wiki/Quill_(app))"),
            Some((
                "http://en.wikipedia.org/wiki/Quill_(app)".into(),
                "http://en.wikipedia.org/wiki/Quill_(app)".into()
            ))
        );
        assert_eq!(
            link("www.example.com,"),
            Some(("www.example.com".into(), "https://www.example.com".into()))
        );
        assert_eq!(
            link("MAILTO:ada@example.com"),
            Some((
                "MAILTO:ada@example.com".into(),
                "MAILTO:ada@example.com".into()
            ))
        );
        assert_eq!(link("mailto:nobody"), None);
        assert_eq!(
            typed_address("lucas@example.com.").map(|a| a.1).as_deref(),
            Some("mailto:lucas@example.com")
        );
        assert_eq!(typed_address("a@b"), None);
        assert_eq!(typed_address("@example.com"), None);
        assert_eq!(typed_address("one@two@three.com"), None);
        assert_eq!(link("http://"), None);
        assert_eq!(link("www."), None);
        assert_eq!(link("example.com"), None);
        assert_eq!(link("https://a\u{FFFC}b"), None);
    }

    #[test]
    fn a_typed_address_becomes_a_link_that_undo_takes_off() {
        let mut clip = Clipboard::without_system();
        let mut v = view("");
        v.type_text("See https://example.com.");
        v.type_text(" ");
        let p = &v.doc.main.paras[0];
        assert_eq!(p.text, "See https://example.com. ");
        let c = p.chp_of_char(4);
        assert_eq!(quill_core::link::url(c.link), "https://example.com");
        assert_eq!(c.underline, Underline::Single);
        assert_eq!(p.chp_of_char(3).link, 0);
        assert_eq!(p.chp_of_char(23).link, 0, "the full stop stays out");
        assert_eq!(v.sel, Selection::caret(Position::new(0, 25)));
        // Typing on is plain text.
        v.type_text("ok");
        assert_eq!(v.doc.main.paras[0].chp_of_char(25).link, 0);
        // One Undo takes "ok" back, the next the link, keeping the text.
        v.exec(Cmd::Undo, false, &mut clip);
        v.exec(Cmd::Undo, false, &mut clip);
        let p = &v.doc.main.paras[0];
        assert_eq!(p.text, "See https://example.com. ");
        assert_eq!(p.chp_of_char(4).link, 0);
        assert_eq!(p.chp_of_char(4).underline, Underline::None);
    }

    #[test]
    fn return_and_tab_also_make_links_and_existing_links_are_left_alone() {
        let mut clip = Clipboard::without_system();
        let mut v = view("");
        v.type_text("www.example.com");
        v.exec(Cmd::NewParagraph, false, &mut clip);
        let c = v.doc.main.paras[0].chp_of_char(0);
        assert_eq!(quill_core::link::url(c.link), "https://www.example.com");
        v.type_text("mailto:ada@example.com");
        v.exec(Cmd::Tab, false, &mut clip);
        let c = v.doc.main.paras[1].chp_of_char(0);
        assert_eq!(quill_core::link::url(c.link), "mailto:ada@example.com");

        // A link made by hand keeps its own address.
        let mut v = view("https://shown.example");
        v.sel = Selection::new(Position::new(0, 0), Position::new(0, 21));
        let t = v.link_target();
        v.apply_link(
            &t,
            "https://shown.example",
            Link::new("https://real.example"),
            quill_core::link::BROWSER_BLUE,
        );
        v.type_text(" ");
        let c = v.doc.main.paras[0].chp_of_char(0);
        assert_eq!(quill_core::link::url(c.link), "https://real.example");
    }

    #[test]
    fn a_click_on_either_side_of_a_character_finds_its_link() {
        let mut v = view("See this page now");
        v.sel = Selection::new(Position::new(0, 4), Position::new(0, 8));
        let t = v.link_target();
        v.apply_link(
            &t,
            "this",
            Link::new("https://example.com"),
            quill_core::link::BROWSER_BLUE,
        );
        let at = |offset| v.link_url_near(Position::new(0, offset));
        assert_eq!(at(4).as_deref(), Some("https://example.com"));
        assert_eq!(at(8).as_deref(), Some("https://example.com"));
        assert_eq!(at(0), None);
        assert_eq!(at(10), None);
    }

    #[test]
    fn typed_addresses_stay_text_when_the_setting_is_off() {
        quill_base::settings::update(|s| s.auto_links = false);
        let mut v = view("");
        v.type_text("https://example.com");
        v.type_text(" ");
        quill_base::settings::update(|s| s.auto_links = true);
        assert_eq!(v.doc.main.paras[0].chp_of_char(0).link, 0);
    }

    #[test]
    fn only_web_and_mail_addresses_are_followed_blindly() {
        assert!(!follow("file:///Applications/Calculator.app"));
        assert!(!follow("javascript:alert(1)"));
        assert!(!follow("not a link"));
    }

    #[test]
    fn a_path_to_another_computer_is_told_from_a_local_one() {
        for path in [
            "//server/share/a.txt",
            r"\\server\share",
            r"/\server\share",
            r"\\?\UNC\server\share",
            r"\??\UNC\server\share",
        ] {
            assert!(names_other_computer(path), "{path}");
        }
        for path in ["C:/Notes/a.txt", r"C:\a.txt", "/tmp/a.txt", "", "/"] {
            assert!(!names_other_computer(path), "{path}");
        }
        // Written so that only decoding shows it.
        for url in [
            "file:////server/share",
            "file:///%2Fserver/share",
            "file:///%5C%5Cserver/a",
        ] {
            assert_eq!(file_link_path(url).is_none(), cfg!(windows), "{url}");
        }
    }
}
