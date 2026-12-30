//! Comparing what two documents would save, for a save that writes only
//! the changes and has to know that it has all of them.

use super::{Document, DocumentProps};

impl Document {
    /// The first part of this document, other than the main text, that
    /// `other` does not have the same. Both should be as they are saved
    /// (`compact_for_save`), so that what only Undo holds does not count.
    ///
    /// Every field is named here: one added to `Document` does not compile
    /// until it is compared or listed as not saved.
    pub fn saved_difference(&self, other: &Document) -> Option<&'static str> {
        let Document {
            main: _,
            fonts,
            font_alternates,
            styles,
            props,
            section,
            headers,
            summary,
            objects,
            notes,
            note_marks,
            annotations,
            annotation_info,
            sources,
            citations,
            controls: _,
            // These say what a .docx has, and change with nothing else.
            bookmarks: _,
            // Which header the pane shows, text cut from notes, and the
            // state of editing: none of it is in a file.
            header_section: _,
            main_is: _,
            note_bank: _,
            next_note: _,
            author: _,
            palette_hidden: _,
            history: _,
            changes: _,
            main_story_revision: _,
            saved_state: _,
            pruning: _,
            refusal: _,
        } = self;
        // Save notes the view and window it was asked from. They say how the
        // document was looked at, not what is in it.
        let other_props = DocumentProps {
            view: props.view,
            window: props.window,
            ..other.props.clone()
        };
        // Fonts are only ever added, and text in a new one is a change of
        // that text's formatting. A font nothing uses is not.
        let (few, many) = if fonts.len() <= other.fonts.len() {
            (fonts, &other.fonts)
        } else {
            (&other.fonts, fonts)
        };
        [
            ("fonts", many.starts_with(few)),
            ("fonts", *font_alternates == other.font_alternates),
            ("styles", *styles == other.styles),
            ("document settings", *props == other_props),
            ("section settings", *section == other.section),
            ("headers and footers", *headers == other.headers),
            ("summary", *summary == other.summary),
            ("pictures", *objects == other.objects),
            ("footnotes", *notes == other.notes),
            ("footnotes", *note_marks == other.note_marks),
            ("comments", *annotations == other.annotations),
            ("comments", *annotation_info == other.annotation_info),
            ("sources", *sources == other.sources),
            ("citations", *citations == other.citations),
            ("form fields", self.has_same_controls(other)),
        ]
        .into_iter()
        .find(|(_, same)| !same)
        .map(|(part, _)| part)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::SavedView;

    #[test]
    fn only_what_a_file_keeps_is_a_difference() {
        let doc = Document::new();
        let mut same = doc.clone();
        same.props.view = Some(SavedView::Outline);
        same.author = "Someone".into();
        same.font_id("A font nothing uses");
        assert_eq!(doc.saved_difference(&same), None);
        assert_eq!(same.saved_difference(&doc), None);

        type Change = fn(&mut Document);
        let changes: [(&str, Change); 6] = [
            ("document settings", |d| d.props.track_changes = true),
            ("section settings", |d| d.section.columns = 2),
            ("summary", |d| d.summary.title = "Title".into()),
            ("styles", |d| d.styles.styles[0].chp.bold = true),
            ("headers and footers", |d| {
                d.headers[0].paras[0].text.push('x')
            }),
            ("comments", |d| d.annotations.paras[0].text.push('x')),
        ];
        for (part, change) in changes {
            let mut other = doc.clone();
            change(&mut other);
            assert_eq!(doc.saved_difference(&other), Some(part));
        }
    }
}
