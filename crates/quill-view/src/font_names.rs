//! Font names given as PostScript names. Rich text copied from other Mac
//! apps names its fonts that way ("HelveticaNeue-Bold" for Helvetica Neue
//! in bold), and so do some RTF files. Quill lists fonts by family, so such a
//! name looked like a font that is not installed: the text showed in a
//! stand-in and opening the file warned about it. Quill turns them into the
//! family name with bold or italic set as the name says. It also knows
//! which fonts are installed, for text pasted in a font that is not.

use quill_core::{CharProps, Document};
use quill_layout::FontVariant;
use std::collections::{HashMap, HashSet};
use std::sync::RwLock;

type Names = HashMap<String, (String, FontVariant)>;

struct Installed {
    postscript: Names,
    families: HashSet<String>,
}

// What is installed, set when the font list is built or changes. Empty
// until then, which leaves names as they are.
static INSTALLED: RwLock<Option<Installed>> = RwLock::new(None);

/// Remembers the fonts now installed.
pub fn set(catalog: &quill_layout::Catalog) {
    *INSTALLED.write().unwrap_or_else(|e| e.into_inner()) = Some(Installed {
        postscript: catalog.postscript_names(),
        families: catalog.usable_names(),
    });
}

/// Whether a font family of this name is installed. True until the font
/// list is known, so nothing is thrown away on a guess.
pub fn is_installed(name: &str) -> bool {
    let installed = INSTALLED.read().unwrap_or_else(|e| e.into_inner());
    installed
        .as_ref()
        .is_none_or(|i| i.families.contains(&name.to_lowercase()))
}

/// A browser page has none of the fonts Word documents name, but has ones of
/// the same widths for the common ones.
#[cfg(target_os = "wasi")]
fn same_widths(name: &str, fonts: &quill_layout::Fonts) -> Option<&'static str> {
    let same = quill_layout::fonts::same_widths(name)?;
    same.iter().copied().find(|n| fonts.has_family(n))
}

#[cfg(not(target_os = "wasi"))]
fn same_widths(_name: &str, _fonts: &quill_layout::Fonts) -> Option<&'static str> {
    None
}

/// Borrow the stored name if it is installed, otherwise a display-only
/// alternate or the default selected in Settings.
pub fn display_name<'a>(
    doc: &'a Document,
    name: &'a str,
    fonts: &quill_layout::Fonts,
    default: &'a str,
) -> &'a str {
    if fonts.has_family(name) {
        return name;
    }
    doc.font_alternates
        .get(&name.to_lowercase())
        .map(String::as_str)
        .filter(|alternate| fonts.has_family(alternate))
        .or_else(|| same_widths(name, fonts))
        .unwrap_or(default)
}

pub fn display_table(doc: &Document, fonts: &quill_layout::Fonts) -> Vec<String> {
    quill_base::settings::with(|settings| {
        doc.fonts
            .iter()
            .map(|name| display_name(doc, name, fonts, &settings.font).to_owned())
            .collect()
    })
}

/// `source` is the format the file's contents were read as, which may not
/// be the one its name says.
pub fn prepare_opened_document(doc: &mut Document, source: Option<quill_formats::Format>) {
    // RTF paste and import use the native family/face representation.
    // DOCX and QWP keep the source font name, including exact face names.
    if source == Some(quill_formats::Format::Rtf) {
        use_family_names(doc);
    }
}

/// Rewrites `doc`'s fonts that are named by PostScript name to their
/// family, everywhere they are used.
pub fn use_family_names(doc: &mut Document) {
    let installed = INSTALLED.read().unwrap_or_else(|e| e.into_inner());
    if let Some(installed) = installed.as_ref() {
        rename(doc, &installed.postscript);
    }
}

fn rename(doc: &mut Document, names: &Names) {
    // Old font id to (new id, style).
    let mut map: HashMap<u16, (u16, FontVariant)> = HashMap::new();
    for id in 0..doc.fonts.len() {
        let Ok(id) = u16::try_from(id) else {
            break;
        };
        if let Some((family, variant)) = names.get(&doc.font_name(id).to_lowercase()) {
            let family = family.clone();
            let variant = *variant;
            map.insert(id, (doc.font_id(&family), variant));
        }
    }
    if map.is_empty() {
        return;
    }
    let fix = |chp: &mut CharProps| {
        if let Some((font, variant)) = map.get(&chp.font) {
            chp.font = *font;
            chp.bold |= variant.bold;
            chp.italic |= variant.italic;
        }
    };
    let fix_story = |story: &mut quill_core::Story| {
        for p in &mut story.paras {
            p.format_range(0, p.len(), &mut |chp| fix(chp));
            fix(&mut p.mark_chp);
        }
    };
    for story in [&mut doc.main, &mut doc.notes, &mut doc.annotations] {
        fix_story(story);
    }
    // Every section's own headers and footers, not only the first's.
    doc.for_each_stored_header_story_mut(fix_story);
    doc.styles.styles.iter_mut().for_each(|s| fix(&mut s.chp));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_font_fallback_prefers_an_installed_alternate_to_the_settings_default() {
        let font_file = std::path::PathBuf::from("unused.ttf");
        let fonts = quill_layout::Fonts::new(quill_layout::Catalog::from_files(&[
            ("Alternate", font_file.clone(), 0, 400, false),
            ("Configured Default", font_file, 0, 400, false),
        ]));
        let mut doc = Document::new();
        let original = doc.font_id("Original Missing Face");
        let name = doc.font_name(original);
        assert_eq!(
            display_name(&doc, name, &fonts, "Configured Default"),
            "Configured Default"
        );
        doc.font_alternates
            .insert("original missing face".into(), "Alternate".into());
        let name = doc.font_name(original);
        assert_eq!(
            display_name(&doc, name, &fonts, "Configured Default"),
            "Alternate"
        );
        assert_eq!(
            display_name(&doc, "Alternate", &fonts, "Configured Default"),
            "Alternate"
        );
        assert_eq!(doc.font_name(original), "Original Missing Face");
    }

    #[test]
    fn postscript_names_become_the_family_in_its_style() {
        let mut names = Names::new();
        let bold = FontVariant {
            bold: true,
            italic: false,
        };
        names.insert("helveticaneue-bold".into(), ("Helvetica Neue".into(), bold));
        let mut doc = Document::new();
        let ps = doc.font_id("HelveticaNeue-Bold");
        let georgia = doc.font_id("Georgia");
        let base = doc.styles.get(0).chp;
        doc.main.paras[0].insert(
            0,
            "Plain",
            CharProps {
                font: georgia,
                ..base
            },
        );
        doc.main.paras[0].insert(5, " pasted", CharProps { font: ps, ..base });
        rename(&mut doc, &names);
        let runs = &doc.main.paras[0].runs;
        assert_eq!(doc.font_name(runs[0].chp.font), "Georgia");
        assert!(!runs[0].chp.bold);
        assert_eq!(doc.font_name(runs[1].chp.font), "Helvetica Neue");
        assert!(runs[1].chp.bold);
    }

    #[test]
    fn postscript_names_in_a_section_owned_header_become_the_family() {
        let mut names = Names::new();
        let bold = FontVariant {
            bold: true,
            italic: false,
        };
        names.insert("helveticaneue-bold".into(), ("Helvetica Neue".into(), bold));
        let mut doc = Document::new();
        let ps = doc.font_id("HelveticaNeue-Bold");
        let base = doc.styles.get(0).chp;
        doc.insert_section_break(quill_core::Position::new(0, 0));
        let mut header = quill_core::text::from_plain_text("").main;
        header.paras[0].insert(0, "Chapter two", CharProps { font: ps, ..base });
        let mut set = vec![quill_core::text::from_plain_text("").main; 6];
        set[0] = header;
        doc.section.headers = Some(std::sync::Arc::new(set));
        rename(&mut doc, &names);
        let own = doc.section.headers.as_ref().unwrap();
        let chp = own[0].paras[0].runs[0].chp;
        assert_eq!(doc.font_name(chp.font), "Helvetica Neue");
        assert!(chp.bold);
    }
}
