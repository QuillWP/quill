//! Rich Text Format, the original's interchange format.

mod codepages;
pub mod read;
pub mod write;

pub use read::read;
pub use write::write;

use quill_core::props::BorderStyle;

/// The words RTF gives Word's thin-thick line styles.
const THIN_THICK_WORDS: [(&str, BorderStyle); 9] = [
    ("brdrtnthsg", BorderStyle::ThinThickSmallGap),
    ("brdrthtnsg", BorderStyle::ThickThinSmallGap),
    ("brdrtnthtnsg", BorderStyle::ThinThickThinSmallGap),
    ("brdrtnthmg", BorderStyle::ThinThickMediumGap),
    ("brdrthtnmg", BorderStyle::ThickThinMediumGap),
    ("brdrtnthtnmg", BorderStyle::ThinThickThinMediumGap),
    ("brdrtnthlg", BorderStyle::ThinThickLargeGap),
    ("brdrthtnlg", BorderStyle::ThickThinLargeGap),
    ("brdrtnthtnlg", BorderStyle::ThinThickThinLargeGap),
];

/// The thin-thick style an RTF word names, without its backslash.
fn thin_thick_style(word: &str) -> Option<BorderStyle> {
    THIN_THICK_WORDS
        .iter()
        .find(|(w, _)| *w == word)
        .map(|&(_, style)| style)
}

/// The RTF word for a thin-thick style, without its backslash.
fn thin_thick_word(style: BorderStyle) -> Option<&'static str> {
    THIN_THICK_WORDS
        .iter()
        .find(|&&(_, s)| s == style)
        .map(|&(w, _)| w)
}

/// An inline selection has no trailing paragraph mark.
pub fn write_clipboard(doc: &quill_core::Document, ends_with_mark: bool) -> Vec<u8> {
    let mut bytes = write(doc);
    if !ends_with_mark && bytes.ends_with(b"\\par\n}") {
        bytes.truncate(bytes.len() - 6);
        bytes.push(b'}');
    }
    bytes
}
