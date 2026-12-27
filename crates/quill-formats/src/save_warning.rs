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
    let limits = format!("{limits}{revisions}{link}");
    let limits = limits.trim_start();
    Some(format!(
        "{limits}\n\nThe saved file will become the document you're editing. Features left out of the file remain on screen until you close it, but will be gone when you reopen it. Save a .qwp copy first to keep them.\n\nSave as {} anyway?",
        format.name()
    ))
}

/// Settings Quill can keep in DOCX only as private ignorable XML. Current
/// Microsoft Word removes that XML when it rewrites the document.
pub fn docx_word_rewrite_losses(doc: &Document) -> Vec<&'static str> {
    use quill_core::props::{FrameRel, FrameV};
    use quill_core::{Align, StoryId};

    let mut settings = Vec::new();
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
    for paragraph in paragraphs {
        margin_frame |= paragraph
            .pap
            .frame
            .is_some_and(|frame| frame.v != FrameV::InLine && frame.v_rel == FrameRel::Margin);
        latent_table_indent |= paragraph
            .row
            .as_ref()
            .is_some_and(|row| row.align != Align::Left && row.indent != row.gap / 2);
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
