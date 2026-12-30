//! What a document loses when it is saved in a format, in the words Quill
//! asks about it with. Markdown's own list is in `markdown::losses`.

use crate::Format;
use quill_core::{APP_NAME, Document};

/// Asked when an ODT save would drop headers or footers that have text.
pub const ODT_HEADERS: &str = concat!(
    "Saving in ODT leaves out headers and footers. They stay visible in this window, ",
    "but will be gone when you reopen the file. Save a .qwp copy to keep them.\n\n",
    "Save to ODT anyway?",
);

/// Why RTF does not keep a citation.
pub const RTF_CITATIONS: &str = "RTF keeps the text a citation shows, not the citation itself: it \
     reopens as plain text and can no longer be edited as a citation. Use .qwp, .docx or .odt \
     to keep citations.";

/// What becomes of objects kept from Word in the other formats.
const KEPT_OBJECTS: &str = concat!(
    "Charts, SmartArt, shapes and pictures that show as labeled boxes become gray ",
    "boxes or are left out. Use .qwp or .docx to keep them."
);

/// What becomes of the fields of a form in the other formats.
const FORM_FIELDS: &str = "Form fields become plain text. Use .qwp or .docx to keep them.";

/// What becomes of bookmarks in the other formats.
const BOOKMARKS: &str = "Bookmarks are left out. Use .qwp or .docx to keep them.";

/// Whether `doc` has a bookmark that someone would miss: not the one that Word puts
/// where the last edit was.
pub(crate) fn has_bookmarks(doc: &Document) -> bool {
    let all = doc.bookmarks_in_text().into_iter();
    all.filter_map(|id| doc.bookmark(id))
        .any(|own| !own.name.eq_ignore_ascii_case("_GoBack"))
}

/// The question to ask before saving `doc` as `format`, if the file will leave
/// something out. `chosen` is true when the person just picked the format, as
/// in Save As, rather than saving again to the same file.
pub fn save_format_warning(doc: &Document, format: Format, chosen: bool) -> Option<String> {
    // Only Quill's own format keeps a paragraph style's link to a character
    // style; the others keep the formatting it gives.
    let normal = doc.styles.normal_character();
    let linked = chosen
        && !format.is_native()
        && doc
            .styles
            .styles
            .iter()
            .any(|s| s.character != 0 && s.character != normal);
    let link = if linked {
        " Paragraph styles linked to a character style keep its formatting, but not the link."
    } else {
        ""
    };
    let has_fields = !doc.controls_in_text().is_empty();
    let has_marks = has_bookmarks(doc);
    if chosen && format == Format::Rtf {
        let mut notes = Vec::new();
        if doc.annotation_info.values().any(|info| info.done) {
            notes.push(format!(
                "{APP_NAME} keeps resolved comments in RTF. Microsoft Word opens those comments \
                 as unresolved. Use .docx to share their resolved state with Word."
            ));
        }
        if doc.has_citations() {
            notes.push(RTF_CITATIONS.to_owned());
        }
        if doc.has_kept_objects() {
            notes.push(KEPT_OBJECTS.to_owned());
        }
        if has_fields {
            notes.push(FORM_FIELDS.to_owned());
        }
        if has_marks {
            notes.push(BOOKMARKS.to_owned());
        }
        if !notes.is_empty() {
            return Some(format!("{}{link}\n\nSave as RTF anyway?", notes.join(" ")));
        }
    }
    let (limits, keeps_changes) = match format {
        Format::Text => (
            "Plain text does not keep formatting, pictures, tables or other document features.",
            false,
        ),
        Format::Odt | Format::Html => (
            "This format keeps basic text, formatting, tables and pictures, but leaves out advanced layout such as headers, footers, section columns and positioned frames.",
            false,
        ),
        _ if linked => ("", true),
        _ => return None,
    };
    if !linked && !chosen && !doc.has_changes() {
        return None;
    }
    let revisions = if doc.has_changes() && !keeps_changes {
        " Tracked changes will be accepted in the saved file."
    } else {
        ""
    };
    let kept = match format {
        Format::Odt | Format::Html if doc.has_kept_objects() => format!(" {KEPT_OBJECTS}"),
        _ => String::new(),
    };
    let fields = match format {
        Format::Text | Format::Odt | Format::Html if has_fields => format!(" {FORM_FIELDS}"),
        _ => String::new(),
    };
    let marks = match format {
        Format::Text | Format::Odt | Format::Html if has_marks => format!(" {BOOKMARKS}"),
        _ => String::new(),
    };
    let limits = format!("{limits}{kept}{fields}{marks}{revisions}{link}");
    let limits = limits.trim_start();
    Some(format!(
        "{limits}\n\nThe saved file will become the document you're editing. Features left out of the file remain on screen until you close it, but will be gone when you reopen it. Save a .qwp copy first to keep them.\n\nSave as {} anyway?",
        format.name()
    ))
}

/// Settings lost in plain DOCX or when Word rewrites the file.
pub fn docx_word_rewrite_losses(doc: &Document) -> Vec<&'static str> {
    use quill_core::props::{FrameRel, FrameV};
    use quill_core::{Align, StoryId};

    let mut settings = Vec::new();
    if doc.props.live_toc.is_some() && doc.existing_toc().is_none() {
        settings.push("• Table of contents settings without a generated table");
    }
    if doc
        .props
        .bibliography
        .as_ref()
        .is_some_and(|b| b.cited_only)
    {
        settings.push("• Limiting the bibliography to cited sources");
    }
    let custom_tabs = |pap: &quill_core::props::ParaProps| {
        use quill_core::props::{TabAlign, TabLeader};
        pap.tabs.iter().any(|tab| {
            matches!(tab.leader, TabLeader::Char(_))
                || (tab.align == TabAlign::Decimal && tab.on != '.')
        })
    };
    let mut tabs = doc
        .styles
        .styles
        .iter()
        .any(|style| custom_tabs(&style.pap));
    if doc
        .section_props_iter()
        .any(|section| section.margin_page_numbers)
    {
        settings.push("• Margin page numbers");
    }
    // Every stored story: `doc.story` would show only the headers of the
    // section the header pane is on.
    let stories = [StoryId::Main, StoryId::Notes, StoryId::Annotations]
        .into_iter()
        .map(|story| doc.story(story))
        .chain(doc.stored_header_stories());
    let paragraphs = stories.flat_map(|story| story.paras.iter());
    let (mut margin_frame, mut latent_table_indent) = (false, false);
    let mut avoid_body = false;
    let mut table_space = false;
    let mut incomplete_entry = false;
    for paragraph in paragraphs {
        tabs |= custom_tabs(&paragraph.pap);
        if !incomplete_entry && (paragraph.text.contains(".i") || paragraph.text.contains(".c")) {
            incomplete_entry = quill_core::contents::marked_entry_spans(paragraph)
                .iter()
                .any(|mark| !crate::docx::write::whole_mark(paragraph, mark));
        }
        avoid_body |= paragraph.pap.frame.is_some_and(|frame| frame.avoid_body);
        table_space |= paragraph
            .row
            .as_ref()
            .is_some_and(|row| row.spacing.before > 0 || row.spacing.after > 0);
        margin_frame |= paragraph
            .pap
            .frame
            .is_some_and(|frame| frame.v != FrameV::InLine && frame.v_rel == FrameRel::Margin);
        latent_table_indent |= paragraph
            .row
            .as_ref()
            .is_some_and(|row| row.align != Align::Left && row.indent != row.gap / 2);
    }
    if crate::docx::write_fields::leaves_any_out(doc) {
        settings.push("• Form fields with a citation, a picture or an index entry in them");
    }
    if crate::docx::write_bookmarks::leaves_any_out(doc) {
        settings.push("• Some bookmarks, such as ones with an end inside an index entry");
    }
    if incomplete_entry {
        settings.push("• Index or contents entries that Word cannot update");
    }
    if tabs {
        settings.push("• Custom tab leaders and decimal alignment characters");
    }
    if avoid_body {
        settings.push("• Extra room above the body for header drawings");
    }
    if table_space {
        settings.push("• Extra space above or below tables");
    }
    if margin_frame {
        settings.push("• Frame positions relative to the vertical margin");
    }
    if latent_table_indent {
        settings.push("• Stored indents on centered or right-aligned table rows");
    }
    settings
}

#[cfg(test)]
mod tests {
    use super::*;
    use quill_core::{Position, StoryId};

    #[test]
    fn rtf_save_as_warns_about_resolved_comments_in_word() {
        let mut doc = Document::new();
        let id = doc.insert_annotation(
            quill_core::Position::new(0, 0),
            Default::default(),
            Default::default(),
        );
        assert!(save_format_warning(&doc, Format::Rtf, true).is_none());
        doc.set_annotation_done(id, true);
        let warning = save_format_warning(&doc, Format::Rtf, true).unwrap();
        assert!(warning.contains("as unresolved"));
        assert!(save_format_warning(&doc, Format::Rtf, false).is_none());
    }

    #[test]
    fn rtf_save_as_warns_that_citations_become_text() {
        use quill_core::sources::{Citation, CitationEntry};
        let mut doc = Document::new();
        assert!(save_format_warning(&doc, Format::Rtf, true).is_none());
        let chp = doc.main.paras[0].chp_at(0);
        doc.insert_citation(
            quill_core::Position::new(0, 0),
            chp,
            Citation {
                entries: vec![CitationEntry::new("a")],
            },
        )
        .unwrap();
        let warning = save_format_warning(&doc, Format::Rtf, true).unwrap();
        assert!(warning.contains("not the citation itself"), "{warning}");
        assert!(warning.ends_with("Save as RTF anyway?"));
        // The formats that keep citations do not warn.
        for format in [Format::Quill, Format::Docx] {
            assert!(save_format_warning(&doc, format, true).is_none());
        }
        // A later Save to the same file does not ask again.
        assert!(save_format_warning(&doc, Format::Rtf, false).is_none());
    }

    /// RTF keeps each section's own margins, so they are no reason to warn,
    /// on Save As or on a later Save.
    #[test]
    fn rtf_save_does_not_warn_about_section_margins() {
        let mut doc = Document::new();
        doc.section.margins = Some(quill_core::SectionMargins {
            left: 360,
            right: 720,
            top: 400,
            bottom: 1000,
            gutter: 0,
        });
        assert!(save_format_warning(&doc, Format::Rtf, true).is_none());
        assert!(save_format_warning(&doc, Format::Rtf, false).is_none());
    }

    #[test]
    fn a_format_without_bookmarks_says_so() {
        use quill_core::bookmark::{Bookmark, Owner, Side};
        for (name, is_asked) in [("One", true), ("_Toc4", true), ("_GoBack", false)] {
            let mut doc = quill_core::text::from_plain_text("Ada Grace");
            let own = Bookmark {
                part: "word/document.xml".into(),
                number: "4".into(),
                name: name.into(),
                owner: Owner::Body,
            };
            let id = doc.add_bookmark(own).unwrap();
            for (at, side) in [(0, Side::Start), (3, Side::End)] {
                assert!(doc.main.paras[0].bookmarks.push(at, side, id));
            }
            for format in [Format::Rtf, Format::Odt, Format::Html, Format::Text] {
                let warning = save_format_warning(&doc, format, true).unwrap_or_default();
                assert_eq!(warning.contains(BOOKMARKS), is_asked, "{format:?} {name}");
                assert_eq!(warning.is_empty(), format == Format::Rtf && !is_asked);
            }
            let paper = quill_core::DocumentProps::default();
            let lost = crate::markdown::losses(&doc, &paper);
            assert_eq!(lost.contains(&"Bookmarks"), is_asked);
            for format in [Format::Quill, Format::Docx] {
                assert!(save_format_warning(&doc, format, true).is_none());
            }
            assert!(docx_word_rewrite_losses(&doc).is_empty());
        }
    }

    #[test]
    fn a_format_without_form_fields_says_so() {
        use quill_core::control::Control;
        let mut doc = quill_core::text::from_plain_text("Ada Grace");
        let id = doc.add_control(Control::default()).unwrap();
        assert!(doc.main.paras[0].controls.push(id, 0, 3));
        for format in [Format::Rtf, Format::Odt, Format::Html, Format::Text] {
            let warning = save_format_warning(&doc, format, true).unwrap();
            assert!(warning.contains(FORM_FIELDS), "{format:?}");
        }
        let paper = quill_core::DocumentProps::default();
        let lost = crate::markdown::losses(&doc, &paper);
        assert!(lost.contains(&"Form fields (their text is kept)"));
        // Word keeps one, unless something in it goes on outside it.
        assert!(save_format_warning(&doc, Format::Docx, true).is_none());
        assert!(docx_word_rewrite_losses(&doc).is_empty());
        let mut picture = doc.main.paras[0].chp_at(0);
        picture.object = 7;
        doc.main.paras[0].remove(1, 2);
        doc.main.paras[0].insert(1, "d", picture);
        let lost = docx_word_rewrite_losses(&doc);
        assert!(
            lost.iter().any(|loss| loss.contains("Form fields")),
            "{lost:?}"
        );
    }

    #[test]
    fn lossy_save_as_warns_before_adopting_the_file() {
        let mut doc = Document::new();
        for format in [Format::Text, Format::Odt, Format::Html] {
            let warning = save_format_warning(&doc, format, true).unwrap();
            assert!(warning.contains("saved file will become the document"));
            assert!(warning.contains("Save a .qwp copy first"));
            assert!(!warning.contains("Tracked changes"));
            assert!(save_format_warning(&doc, format, false).is_none());
        }
        doc.props.track_changes = true;
        doc.insert_text(
            StoryId::Main,
            Position::new(0, 0),
            "Change",
            Default::default(),
        );
        for format in [Format::Text, Format::Odt, Format::Html] {
            let warning = save_format_warning(&doc, format, false).unwrap();
            assert!(warning.contains("Tracked changes will be accepted"));
        }
        for format in [Format::Quill, Format::Docx, Format::Rtf, Format::Markdown] {
            assert!(save_format_warning(&doc, format, true).is_none());
        }
    }

    #[test]
    fn saving_as_another_format_names_a_lost_character_style_link() {
        let mut doc = quill_core::text::from_plain_text("Body");
        let callout = doc
            .add_character_style(
                "Callout",
                quill_core::character_styles::CharacterFormat::default(),
            )
            .unwrap();
        let (pap, own) = (doc.styles.get(0).pap.clone(), doc.styles.get(0).chp);
        doc.redefine_style_linked(0, pap, own, callout);
        for format in [Format::Docx, Format::Rtf, Format::Odt, Format::Text] {
            let warning = save_format_warning(&doc, format, true).unwrap();
            assert!(
                warning.contains("linked to a character style"),
                "{format:?}"
            );
            assert!(!warning.starts_with(' '));
        }
        assert!(save_format_warning(&doc, Format::Quill, true).is_none());
        // Saving again in the format already chosen does not ask again.
        assert!(save_format_warning(&doc, Format::Docx, false).is_none());
    }

    #[test]
    fn docx_warning_names_only_word_losses_in_use() {
        let mut doc = Document::new();
        assert!(docx_word_rewrite_losses(&doc).is_empty());

        doc.section.margin_page_numbers = true;
        assert_eq!(docx_word_rewrite_losses(&doc), ["• Margin page numbers"]);

        doc.main.paras[0].pap.frame = Some(quill_core::Frame {
            v: quill_core::FrameV::At(720),
            v_rel: quill_core::FrameRel::Margin,
            ..Default::default()
        });
        let mut row = quill_core::RowProps::even(1, 1_000);
        row.align = quill_core::Align::Center;
        row.indent = 360;
        row.gap = 160;
        doc.main.paras[0].row = Some(Box::new(row));
        let losses = docx_word_rewrite_losses(&doc);
        assert!(losses.contains(&"• Frame positions relative to the vertical margin"));
        assert!(losses.contains(&"• Stored indents on centered or right-aligned table rows"));
    }
}
