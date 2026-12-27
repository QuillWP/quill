//! Hyphenation and thesaurus data loaded from the `data` folder, plus the
//! session's Ignore All list. Spelling itself comes from the host system.

use crate::spell_language::Languages;
use quill_core::app_text;
#[cfg(not(target_os = "macos"))]
use quill_core::hyphen::Hyphenator;
#[cfg(not(target_os = "macos"))]
use quill_core::thesaurus::Thesaurus;
use std::cell::RefCell;
#[cfg(not(target_os = "macos"))]
use std::path::PathBuf;
use std::sync::Mutex;
#[cfg(not(target_os = "macos"))]
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

/// Where the page puts the data files (docs/web.md).
#[cfg(target_os = "wasi")]
fn data_dirs() -> Vec<PathBuf> {
    vec![PathBuf::from("/usr/share/quill")]
}

/// Where the data files may be: beside the program or in the source tree.
#[cfg(not(any(target_os = "macos", target_os = "wasi")))]
fn data_dirs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        out.push(dir.join("data"));
        out.push(dir.join("../../data"));
        out.push(dir.join("../../../data"));
    }
    out.push(PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../data"
    )));
    out
}

/// A data file's text, inflated.
#[cfg(not(target_os = "macos"))]
fn load(name: &str) -> Option<String> {
    let bytes = data_dirs()
        .into_iter()
        .find_map(|d| std::fs::read(d.join(name)).ok())?;
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib(&bytes).ok()?;
    String::from_utf8(raw).ok()
}

#[cfg(not(target_os = "macos"))]
fn hyphenator() -> Option<&'static Hyphenator> {
    static H: OnceLock<Option<Hyphenator>> = OnceLock::new();
    H.get_or_init(|| load("hyph_en_US.pat").map(|t| Hyphenator::from_text(&t)))
        .as_ref()
}

/// Whether hyphenation is to hand: the system's on the Mac, the patterns
/// file elsewhere.
pub fn can_hyphenate() -> bool {
    #[cfg(target_os = "macos")]
    return crate::mac_hyphen::available();
    #[cfg(not(target_os = "macos"))]
    return hyphenator().is_some();
}

/// Where `word` may break: character counts from its start.
pub fn hyphen_breaks(word: &str) -> Vec<usize> {
    #[cfg(target_os = "macos")]
    return crate::mac_hyphen::breaks(word);
    #[cfg(not(target_os = "macos"))]
    return hyphenator().map(|h| h.breaks(word)).unwrap_or_default();
}

#[cfg(not(target_os = "macos"))]
pub fn thesaurus() -> Option<&'static Thesaurus> {
    static T: OnceLock<Option<Thesaurus>> = OnceLock::new();
    T.get_or_init(|| load("th_en_US.dat").map(Thesaurus::from_text))
        .as_ref()
}

static IGNORED: Mutex<Vec<String>> = Mutex::new(Vec::new());
static SPELLING_REVISION: AtomicU64 = AtomicU64::new(0);

pub fn spelling_revision() -> u64 {
    SPELLING_REVISION.load(Ordering::Relaxed)
}

pub fn spelling_changed() {
    SPELLING_REVISION.fetch_add(1, Ordering::Relaxed);
}

thread_local! {
    static LOCAL: RefCell<Option<Result<crate::local_dictionary::Dictionary, String>>> = const { RefCell::new(None) };
}

fn with_local<R>(
    f: impl FnOnce(&mut Result<crate::local_dictionary::Dictionary, String>) -> R,
) -> R {
    LOCAL.with(|local| {
        let mut local = local.borrow_mut();
        let dict = local.get_or_insert_with(|| match crate::local_dictionary::path() {
            Some(path) => crate::local_dictionary::Dictionary::load(&path),
            None => Ok(crate::local_dictionary::Dictionary::default()),
        });
        f(dict)
    })
}

pub fn reload_dictionary() {
    LOCAL.with(|local| *local.borrow_mut() = None);
    spelling_changed();
}

pub fn prepare_dictionary() -> Result<(), String> {
    with_local(|dict| dict.as_ref().map(|_| ()).map_err(Clone::clone))
}

/// Whether `word` is accepted locally, by the host spelling service in one of
/// `languages`, or by Ignore All. With no system provider everything passes.
pub fn word_ok(word: &str, languages: &Languages) -> bool {
    word_added(word) || crate::spellcheck::check_in(word, languages).unwrap_or(true)
}

/// Whether the person has accepted `word`: it is in Quill's dictionary or
/// was passed with Ignore All.
pub fn word_added(word: &str) -> bool {
    if with_local(|dict| dict.as_ref().is_ok_and(|dict| dict.contains(word))) {
        return true;
    }
    IGNORED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .any(|w| w == word)
}

/// Add in the Spelling window defaults to Quill's own persistent dictionary.
pub fn add_word(word: &str) -> Result<(), String> {
    let path = crate::local_dictionary::path()
        .ok_or(app_text!("The ", " dictionary folder is unavailable."))?;
    let result = with_local(|dict| match dict {
        Ok(dict) => dict.add(&path, word),
        Err(error) => Err(error.clone()),
    });
    if result.is_ok() {
        spelling_changed();
    }
    result
}

/// Ignore All: pass over `word` for the rest of the session.
pub fn ignore_all(word: &str) {
    IGNORED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(word.to_string());
    spelling_changed();
}

/// Whether Ignore All has passed over any word this session.
pub fn has_ignored() -> bool {
    !IGNORED.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
}

/// Take back Ignore All for one word, so a test leaves the others' alone.
pub fn stop_ignoring(word: &str) {
    IGNORED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|w| w != word);
}

/// Forget the words passed with Ignore All: Settings > Spelling > Reset List.
pub fn reset_ignored() {
    IGNORED.lock().unwrap_or_else(|e| e.into_inner()).clear();
    spelling_changed();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hyphenation_works() {
        assert!(can_hyphenate());
        let b = hyphen_breaks("hyphenation");
        assert!(b.contains(&2) && b.contains(&6), "{b:?}");
        assert!(hyphen_breaks("cat").is_empty());
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn thesaurus_data_loads() {
        let t = thesaurus().expect("thesaurus");
        let (head, m) = t.look_up("happier").unwrap();
        assert_eq!(head, "happy");
        assert!(m.iter().any(|m| m.words.iter().any(|w| w == "glad")));
    }
}
