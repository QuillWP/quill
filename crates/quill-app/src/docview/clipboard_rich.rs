//! A selection plus the font/style tables its numeric references belong to.

use quill_core::para::{Mark, Paragraph, chars};
use quill_core::props::CharProps;
use quill_core::styles::StyleSheet;
use quill_core::{Document, Fragment, Position, StoryId};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone)]
pub struct RichContent {
    pub fragment: Fragment,
    fonts: Vec<String>,
    styles: StyleSheet,
    /// Copied from another application, not from a Quill document.
    external: bool,
}

impl RichContent {
    pub fn new(source: &Document, fragment: Fragment) -> Self {
        Self {
            fragment,
            fonts: source.fonts.clone(),
            styles: source.styles.clone(),
            external: false,
        }
    }

    /// Only fonts actually used by an external selection need a decision.
    pub fn missing_fonts(&self, installed: impl Fn(&str) -> bool) -> Vec<String> {
        if !self.external {
            return Vec::new();
        }
        let mut used = BTreeSet::new();
        let mut fragment = self.fragment.clone();
        each_para(&mut fragment, &mut |p| {
            used.extend(p.runs.iter().filter(|r| r.len > 0).map(|r| r.chp.font));
        });
        let mut missing = Vec::new();
        for id in used {
            if let Some(name) = self.fonts.get(id as usize)
                && !installed(name)
                && !missing.contains(name)
            {
                missing.push(name.clone());
            }
        }
        missing
    }

    /// The private system fonts (names that start with a dot) an external
    /// selection uses. They paste as they are, since they are the Mac's own,
    /// but other systems do not have them, so the person is told.
    pub fn private_fonts(&self) -> Vec<String> {
        if !self.external {
            return Vec::new();
        }
        let mut used = BTreeSet::new();
        let mut fragment = self.fragment.clone();
        each_para(&mut fragment, &mut |p| {
            used.extend(p.runs.iter().filter(|r| r.len > 0).map(|r| r.chp.font));
        });
        let mut out: Vec<String> = Vec::new();
        for id in used {
            if let Some(name) = self.fonts.get(id as usize)
                && name.starts_with('.')
                && !out.contains(name)
            {
                out.push(name.clone());
            }
        }
        out
    }

    /// Ask before changing the selection. None cancels the entire paste;
    /// false keeps the font names, and true replaces only the missing ones.
    pub fn resolve_missing_fonts(
        &mut self,
        font: &str,
        installed: impl Fn(&str) -> bool,
        choose: impl FnOnce(&[String], &str) -> Option<bool>,
    ) -> Option<Vec<String>> {
        let missing = self.missing_fonts(installed);
        if missing.is_empty() || !choose(&missing, font)? {
            return Some(Vec::new());
        }
        for name in &mut self.fonts {
            if missing.contains(name) {
                *name = font.to_string();
            }
        }
        Some(missing)
    }

    pub fn from_document(mut doc: Document, plain: Option<&str>) -> Self {
        plain_screen_text(&mut doc);
        let last = doc.main.paras.len() - 1;
        let mut frag = doc.copy(
            StoryId::Main,
            Position::new(0, 0),
            Position::new(last, doc.main.paras[last].len()),
        );
        // Word makes a line break of an empty cell pasted from HTML, and
        // copies it out again. Such a cell is empty.
        let broken = chars::LINE_BREAK.to_string();
        for p in &mut frag.paras {
            if p.mark == Mark::CellEnd && p.text == broken {
                p.remove(0, p.len());
            }
        }
        frag.ends_with_mark = plain.is_some_and(|text| text.ends_with(['\n', '\r']));
        if let Some(plain) = plain {
            let plain = plain.replace("\r\n", "\n").replace('\r', "\n");
            if frag.paras.len() > 1 && frag.paras.last().is_some_and(Paragraph::is_empty) {
                let mut trimmed = frag.clone();
                trimmed.paras.pop();
                // Plain text has list numbers written in, which the
                // paragraphs do not, so for a list the lines are counted.
                let text = trimmed.plain_text();
                let listed = trimmed.paras.iter().any(|p| p.pap.list.is_some());
                if text == plain
                    || (listed && text.matches('\n').count() == plain.matches('\n').count())
                {
                    frag = trimmed;
                }
            }
        }
        Self {
            external: true,
            ..Self::new(&doc, frag)
        }
    }

    pub fn document(&self) -> Document {
        let mut doc = Document::new();
        doc.fonts = self.fonts.clone();
        doc.styles = self.styles.clone();
        // A fragment that starts in a table goes into an ordinary paragraph:
        // inside a table cell, pasting would turn the table into text.
        let table = self.fragment.paras.first().is_some_and(|p| p.pap.in_table);
        if let Some(first) = self.fragment.paras.first()
            && !table
        {
            doc.main.paras[0] = Paragraph::new(first.pap.clone(), first.mark_chp);
        }
        doc.insert_fragment(StoryId::Main, Position::new(0, 0), &self.fragment);
        // The paragraph a table needs after it is not part of the copy,
        // unless the copy ran on into it.
        let trailing = if table {
            doc.main
                .paras
                .last()
                .is_some_and(|p| !p.pap.in_table && p.is_empty())
        } else {
            self.fragment.ends_with_mark
        };
        if trailing && doc.main.paras.len() > 1 {
            doc.main.paras.pop();
        }
        doc.forget_history();
        doc
    }

    /// Call inside the paste undo transaction. Existing styles are never
    /// overwritten; conflicting names receive a reusable Pasted variant.
    pub fn prepare(&self, target: &mut Document) -> Fragment {
        let fonts: Vec<_> = self.fonts.iter().map(|name| target.font_id(name)).collect();
        let font = |chp: &mut CharProps| {
            chp.font = fonts.get(chp.font as usize).copied().unwrap_or(0);
        };
        let mut fragment = self.fragment.clone();
        let mut used = BTreeSet::new();
        let mut character_ids = BTreeSet::new();
        each_para(&mut fragment, &mut |p| {
            used.insert(p.pap.style);
            // The style a list item goes back to when its list ends comes
            // along too, so it means the same style here.
            if p.pap.list_back != 0 {
                used.insert(p.pap.list_back);
            }
            for c in p.runs.iter().map(|r| &r.chp).chain([&p.mark_chp]) {
                character_ids.insert(c.character_style);
            }
        });
        let mut characters = BTreeMap::new();
        for id in character_ids {
            let Some(source) = self.styles.character(id) else {
                continue;
            };
            let mapped = target.import_character_style(source, &self.fonts, true);
            characters.insert(id, mapped);
        }
        // Lists: the same document's mean the same here; another's are
        // copied in, each used one once.
        let same_lists = self.styles.numbering == target.styles.numbering;
        let mut lists: BTreeMap<u32, Option<u32>> = BTreeMap::new();
        if !same_lists {
            let mut used_lists = BTreeSet::new();
            each_para(&mut fragment, &mut |p| {
                used_lists.extend(p.pap.list.map(|r| r.list));
            });
            // And those of the styles they bring.
            used_lists.extend(
                used.iter()
                    .filter_map(|&s| self.styles.get(s).pap.list.map(|r| r.list)),
            );
            for id in used_lists {
                lists.insert(id, target.import_list(&self.styles.numbering, id));
            }
        }
        let map_list = |r: Option<quill_core::numbering::ListRef>| {
            if same_lists {
                return r;
            }
            let r = r?;
            Some(quill_core::numbering::ListRef {
                list: lists.get(&r.list).copied().flatten()?,
                ..r
            })
        };
        let mut styles = BTreeMap::new();
        for id in used {
            let source = self.styles.get(id);
            let mut pap = source.pap.clone();
            pap.style = 0;
            pap.list = map_list(pap.list);
            let mut chp = source.chp;
            font(&mut chp);
            let mut name = source.name.clone();
            let mut suffix = 0;
            let mapped = loop {
                if let Some(existing) = target.styles.find(&name) {
                    let other = target.styles.get(existing);
                    let mut other_pap = other.pap.clone();
                    other_pap.style = 0;
                    if other_pap == pap && other.chp == chp {
                        break existing;
                    }
                    suffix += 1;
                    name = if suffix == 1 {
                        format!("{} (Pasted)", source.name)
                    } else {
                        format!("{} (Pasted {suffix})", source.name)
                    };
                } else if target.styles.styles.len() < u16::MAX as usize {
                    break target.add_style(&name, 0, None, pap, chp);
                } else {
                    break 0;
                }
            };
            styles.insert(id, mapped);
        }
        each_para(&mut fragment, &mut |p| {
            p.pap.style = styles.get(&p.pap.style).copied().unwrap_or(0);
            p.pap.list_back = styles.get(&p.pap.list_back).copied().unwrap_or(0);
            p.pap.list = map_list(p.pap.list);
            let mut remap = |c: &mut CharProps| {
                font(c);
                c.character_style = characters.get(&c.character_style).copied().unwrap_or(0);
                if c.character_style == 0 {
                    c.direct_format = 0;
                }
            };
            remap(&mut p.mark_chp);
            // Two fonts can arrive as one, so runs may need to merge.
            let len = p.len();
            p.format_range(0, len, &mut remap);
        });
        fragment
    }
}

/// Every paragraph a fragment carries: its own, its notes', and the headers
/// and footers that come with the section breaks in it.
fn each_para(fragment: &mut Fragment, f: &mut impl FnMut(&mut Paragraph)) {
    for p in fragment
        .paras
        .iter_mut()
        .chain(fragment.notes.iter_mut().flat_map(|note| &mut note.paras))
    {
        if let Some(headers) = p.section.as_mut().and_then(|s| s.headers.as_mut()) {
            for story in std::sync::Arc::make_mut(headers) {
                story.paras.iter_mut().for_each(&mut *f);
            }
        }
        f(p);
    }
}

/// Turn the text color an app shows on a dark screen back into ordinary
/// text color. In dark mode, Notes, Mail and other apps copy their text
/// white or light gray, the color it has on their dark background; kept,
/// it is invisible on a white page and, turned over like every color in
/// Quill's dark mode, near-black on a dark one. Light neutral text is
/// kept where the paragraph or its row has a background of its own,
/// since there it was chosen to stand out from that background.
fn plain_screen_text(doc: &mut Document) {
    let screen_text = |c: quill_core::props::Rgb| {
        let [_, r, g, b] = c.0.to_be_bytes();
        r.min(g).min(b) >= 0xC0 && r.max(g).max(b) - r.min(g).min(b) <= 0x18
    };
    let mut shaded_row = false;
    for p in doc.main.paras.iter_mut().rev() {
        // A row's properties sit on its last paragraph, which comes first
        // going backwards.
        if let Some(row) = &p.row {
            shaded_row = row.cells.iter().any(|c| c.shading_color.is_some());
        } else if !p.pap.in_table {
            shaded_row = false;
        }
        if p.pap.shading_color.is_some() || (p.pap.in_table && shaded_row) {
            continue;
        }
        p.format_range(0, p.len(), &mut |c| {
            if screen_text(c.color) {
                c.color = quill_core::props::Rgb::BLACK;
            }
        });
        if screen_text(p.mark_chp.color) {
            p.mark_chp.color = quill_core::props::Rgb::BLACK;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quill_core::Selection;
    use quill_core::character_styles::CharacterFormat;

    #[test]
    fn an_empty_cell_pasted_from_another_program_has_no_line_break() {
        let rtf =
            br"{\rtf1 \trowd\cellx2000\cellx4000 \pard\intbl\line\cell a\line\cell\row \pard\par}";
        let doc = quill_formats::rtf::read(rtf).unwrap();
        let paras = RichContent::from_document(doc, None).fragment.paras;
        assert_eq!(paras[0].text, "");
        // A break after text stays.
        assert_eq!(paras[1].text.chars().count(), 2);
    }

    #[test]
    fn words_from_a_table_cell_are_published_as_words() {
        let rtf = br"{\rtf1 \trowd\cellx3000 \pard\intbl some words\cell\row \pard After\par}";
        let source = quill_formats::rtf::read(rtf).unwrap();
        let end = Position::new(0, 4);
        let content = RichContent::new(
            &source,
            source.copy(StoryId::Main, Position::new(0, 0), end),
        );
        let doc = content.document();
        let html = quill_formats::html::write_clipboard(&doc, content.fragment.ends_with_mark);
        assert!(!html.contains("<p") && !html.contains("<table"), "{html}");
    }

    #[test]
    fn a_copy_from_a_table_into_the_text_after_it_keeps_that_text() {
        let rtf = br"{\rtf1 \trowd\cellx3000 \pard\intbl a\cell\row \pard After\par}";
        let source = quill_formats::rtf::read(rtf).unwrap();
        let published = |end: Position| {
            let fragment = source.copy(StoryId::Main, Position::new(0, 0), end);
            let doc = RichContent::new(&source, fragment).document();
            let text = doc.main.paras.iter().map(|p| p.text.clone());
            text.collect::<Vec<_>>()
        };
        assert_eq!(published(Position::new(2, 3)), ["a", "", "Aft"]);
        // The table alone brings no paragraph after it.
        assert_eq!(published(Position::new(2, 0)), ["a", ""]);
    }

    #[test]
    fn character_style_name_conflicts_preserve_both_definitions_and_reuse_pasted_styles() {
        let mut source = quill_core::text::from_plain_text("Styled");
        let props = CharProps {
            italic: true,
            ..Default::default()
        };
        let id = source
            .add_character_style("Emphasis", CharacterFormat::new(props, 1 << 3))
            .unwrap();
        source.apply_character_style(StoryId::Main, Position::new(0, 0), Position::new(0, 6), id);
        let fragment = source.copy(StoryId::Main, Position::new(0, 0), Position::new(0, 6));
        let rich = RichContent::new(&source, fragment);
        let mut target = Document::new();
        let original = target
            .add_character_style(
                "Emphasis",
                CharacterFormat::new(
                    CharProps {
                        bold: true,
                        ..Default::default()
                    },
                    1 << 2,
                ),
            )
            .unwrap();
        target.commit(Selection::default());
        target.begin("Paste", Selection::default());
        let fragment = rich.prepare(&mut target);
        let mapped = fragment.paras[0].chp_of_char(0).character_style;
        assert_ne!(mapped, original);
        assert_eq!(
            target.styles.character(original).unwrap().format.mask,
            1 << 2
        );
        assert_eq!(target.styles.character(mapped).unwrap().format.mask, 1 << 3);
        let count = target.styles.characters.len();
        assert_eq!(
            rich.prepare(&mut target).paras[0]
                .chp_of_char(0)
                .character_style,
            mapped
        );
        assert_eq!(target.styles.characters.len(), count);
        target.commit(Selection::default());
        target.undo();
        assert_eq!(target.styles.characters.len(), 2);
    }

    /// The 2026-11-07 clipboard fuzz run saved this input after a deadly
    /// signal. Current code handles it; keep the original artifact (copied from the
    /// ignored fuzz run folder) in the ordinary test suite so that the old failure cannot return unnoticed.
    #[test]
    fn saved_clipboard_fuzz_artifact_pastes_and_undoes() {
        let input = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/clipboard-crash-20261107.rtf.bin"
        ));
        let (&choice, body) = input.split_first().unwrap();
        assert_eq!(choice & 1, 0, "the saved input is RTF");
        let mut source = quill_formats::rtf::read(body).unwrap();
        source.keep_in_bounds();
        let mut rich = RichContent::from_document(source, None);
        let replace = choice & 2 != 0;
        rich.resolve_missing_fonts("Georgia", |name| name.len() % 3 != 0, |_, _| Some(replace))
            .unwrap();

        let mut target = quill_core::text::from_plain_text("Existing text");
        let props = CharProps {
            bold: true,
            ..Default::default()
        };
        for name in ["Emphasis", "Hyperlink", "Code"] {
            target.add_character_style(name, CharacterFormat::new(props, 1 << 2));
        }
        target.forget_history();
        let selection = Selection::caret(Position::new(0, 4));
        target.begin("Paste", selection);
        let fragment = rich.prepare(&mut target);
        target.insert_fragment(StoryId::Main, Position::new(0, 4), &fragment);
        target.commit(selection);
        target.undo();

        assert_eq!(target.main.paras[0].text, "Existing text");
        assert_eq!(target.styles.characters.len(), 4);
    }

    #[test]
    fn replacing_missing_fonts_preserves_installed_fonts_and_other_formatting() {
        let installed = |name: &str| name != "Google Sans";
        let mut source = Document::new();
        let web = source.font_id("Google Sans");
        let georgia = source.font_id("Georgia");
        let base = source.styles.get(0).chp;
        let bold_web = quill_core::CharProps {
            font: web,
            bold: true,
            ..base
        };
        let plain = quill_core::CharProps {
            font: georgia,
            ..base
        };
        source.main.paras[0].insert(0, "web", bold_web);
        source.main.paras[0].insert(3, "kept", plain);
        let fragment = source.copy(
            StoryId::Main,
            Position::new(0, 0),
            Position::new(0, source.main.paras[0].len()),
        );

        // A copy within Quill keeps its fonts.
        let mut own = RichContent::new(&source, fragment);
        assert!(
            own.resolve_missing_fonts("Times", installed, |_, _| panic!("internal copy"))
                .unwrap()
                .is_empty()
        );

        let mut rich = RichContent::from_document(source, None);
        assert_eq!(
            rich.resolve_missing_fonts("Times", installed, |_, _| Some(true))
                .unwrap(),
            ["Google Sans"]
        );
        let mut target = Document::new();
        target.begin("Paste", Selection::default());
        let pasted = rich.prepare(&mut target);
        let c = pasted.paras[0].chp_of_char(0);
        assert_eq!(target.font_name(c.font), "Times");
        assert!(c.bold, "only the font changes");
        let c = pasted.paras[0].chp_of_char(3);
        assert_eq!(target.font_name(c.font), "Georgia");
    }

    #[test]
    fn text_copied_from_a_dark_screen_pastes_in_ordinary_color() {
        // White and light gray text, as apps in dark mode copy it, becomes
        // ordinary text color; other colors, and light text on a
        // background of its own, stay.
        let rtf = br"{\rtf1\ansi{\fonttbl\f0 Helvetica;}{\colortbl;\red255\green255\blue255;\red223\green223\blue223;\red200\green0\blue0;\red0\green0\blue128;}\f0\cf1 White \cf2 gray \cf3 red\par\pard\cbpat4\cf1 On navy\par}";
        let doc = quill_formats::rtf::read(rtf).unwrap();
        let rich = RichContent::from_document(doc, None);
        let paras = &rich.fragment.paras;
        let color = |p: usize, at: usize| paras[p].chp_of_char(at).color.0;
        assert_eq!(color(0, 0), 0x000000, "white");
        assert_eq!(color(0, 6), 0x000000, "light gray");
        assert_eq!(color(0, 11), 0xC80000, "red stays");
        assert_eq!(color(1, 0), 0xFFFFFF, "white on navy stays");
    }

    #[test]
    fn external_rtf_replaces_its_web_font_after_the_choice() {
        let rtf = br"{\rtf1\ansi{\fonttbl\f0\fnil Google Sans;}\f0\fs24 Hello}";
        let doc = quill_formats::rtf::read(rtf).unwrap();
        let mut rich = RichContent::from_document(doc, Some("Hello"));
        let dropped = rich
            .resolve_missing_fonts("Georgia", |name| name != "Google Sans", |_, _| Some(true))
            .unwrap();
        assert_eq!(dropped, ["Google Sans"]);
        let mut target = Document::new();
        target.begin("Paste", Selection::default());
        let pasted = rich.prepare(&mut target);
        let chp = pasted.paras[0].chp_of_char(0);
        assert_eq!(target.font_name(chp.font), "Georgia");
    }

    #[test]
    fn missing_font_choice_keeps_names_or_cancels_without_replacing_them() {
        let bytes = br"{\rtf1\ansi{\fonttbl{\f0 Garamond;}{\f1 Georgia;}{\f2 Unused;}}\f0\b Missing\f1\b0  installed}";
        for choice in [Some(false), None] {
            let doc = quill_formats::rtf::read(bytes).unwrap();
            let mut rich = RichContent::from_document(doc, None);
            let before = rich.fonts.clone();
            let answer = rich.resolve_missing_fonts(
                "Times",
                |name| name == "Georgia",
                |missing, replacement| {
                    assert_eq!(missing, ["Garamond"]);
                    assert_eq!(replacement, "Times");
                    choice
                },
            );
            assert_eq!(answer, choice.map(|_| Vec::<String>::new()));
            assert_eq!(rich.fonts, before);
            let mut target = Document::new();
            let fragment = rich.prepare(&mut target);
            let chp = fragment.paras[0].chp_of_char(0);
            assert_eq!(target.font_name(chp.font), "Garamond");
            assert!(chp.bold);
        }
    }

    #[test]
    fn private_system_fonts_are_listed_for_the_paste_warning_and_kept() {
        let bytes = br"{\rtf1\ansi{\fonttbl{\f0 .SFNS-Regular;}{\f1 Times;}}\f0 One\f1  two}";
        let doc = quill_formats::rtf::read(bytes).unwrap();
        let mut rich = RichContent::from_document(doc, None);
        assert_eq!(rich.private_fonts(), [".SFNS-Regular"]);
        // They are not "missing": no question about replacing them.
        let asked = rich
            .resolve_missing_fonts(
                "Georgia",
                |name| name.starts_with('.') || name == "Times",
                |_, _| panic!("a private font is not missing"),
            )
            .unwrap();
        assert!(asked.is_empty());
        let mut target = Document::new();
        let fragment = rich.prepare(&mut target);
        assert_eq!(
            target.font_name(fragment.paras[0].chp_of_char(0).font),
            ".SFNS-Regular"
        );
        // Text copied inside Quill is never asked about.
        let doc = quill_formats::rtf::read(bytes).unwrap();
        let own = RichContent::new(
            &doc,
            doc.copy(StoryId::Main, Position::new(0, 0), Position::new(0, 3)),
        );
        assert!(own.private_fonts().is_empty());
    }

    #[test]
    fn two_missing_fonts_replaced_by_one_become_one_run() {
        let bytes = br"{\rtf1\ansi{\fonttbl{\f0 Garamond;}{\f1 Aptos;}}\f0 One\f1  two}";
        let doc = quill_formats::rtf::read(bytes).unwrap();
        let mut rich = RichContent::from_document(doc, None);
        rich.resolve_missing_fonts("Georgia", |_| false, |_, _| Some(true))
            .unwrap();
        let fragment = rich.prepare(&mut Document::new());
        assert_eq!(fragment.paras[0].runs.len(), 1);
    }

    /// Found by fuzzing: a pasted section break's footer kept the source's
    /// style number, past the end of this document's styles, and Save As
    /// .docx then crashed looking it up.
    #[test]
    fn a_pasted_section_breaks_footer_uses_this_documents_styles_and_fonts() {
        let mut stylesheet = String::from(r"{\s0 Normal;}");
        for k in 1..40 {
            stylesheet.push_str(&format!(r"{{\s{k} Filler {k};}}"));
        }
        stylesheet.push_str(r"{\s40\i Footer Style;}");
        let rtf = format!(
            r"{{\rtf1\ansi{{\fonttbl{{\f0 Times;}}{{\f1 Garamond;}}}}{{\stylesheet{stylesheet}}}{body}}}",
            body = r"\pard\plain One\sect\sectd{\footer\pard\plain\s40\f1 Footer\par}\pard\plain Two\sect\sectd\pard\plain Three\par"
        );
        let doc = quill_formats::rtf::read(rtf.as_bytes()).unwrap();
        let rich = RichContent::from_document(doc, None);
        let fonts = rich.missing_fonts(|name| name == "Times");
        assert_eq!(fonts, ["Garamond"], "the footer's font is asked about");
        let mut target = Document::new();
        target.begin("Paste", Selection::default());
        let fragment = rich.prepare(&mut target);
        target.insert_fragment(StoryId::Main, Position::new(0, 0), &fragment);
        target.commit(Selection::default());
        let footer = target
            .main
            .paras
            .iter()
            .find_map(|p| p.section.as_ref()?.headers.as_ref())
            .and_then(|h| h.iter().find(|s| s.paras[0].text == "Footer"))
            .expect("the pasted footer");
        let p = &footer.paras[0];
        assert_eq!(target.styles.get(p.pap.style).name, "Footer Style");
        assert_eq!(target.font_name(p.chp_of_char(0).font), "Garamond");
        quill_formats::docx::read(&quill_formats::docx::write(&target, 0)).unwrap();
    }

    #[test]
    fn installed_fonts_paste_without_asking() {
        let doc = quill_core::text::from_plain_text("Installed");
        let mut rich = RichContent::from_document(doc, None);
        assert_eq!(
            rich.resolve_missing_fonts("Georgia", |_| true, |_, _| panic!("installed font")),
            Some(Vec::new())
        );
    }

    #[test]
    fn a_pasted_list_item_goes_back_to_the_same_style_in_the_other_document() {
        let mut source = Document::new();
        let pap = source.main.paras[0].pap.clone();
        let chp = source.main.paras[0].chp_at(0);
        let quote = source.add_style("Quote", 0, None, pap.clone(), chp);
        source.main.paras[0].insert(0, "item", chp);
        source.apply_style(StoryId::Main, 0, 0, quote);
        quill_core::tools::bullet(&mut source, StoryId::Main, 0, 0);
        assert_eq!(source.main.paras[0].pap.list_back, quote);
        let fragment = source.copy(
            StoryId::Main,
            Position::new(0, 0),
            Position::new(0, source.main.paras[0].len()),
        );
        let rich = RichContent::new(&source, fragment);
        // The other document has a style of its own at Quote's number.
        let mut target = Document::new();
        let other = target.add_style("Other", 0, None, pap, chp);
        assert_eq!(other, quote);
        target.begin("Paste", Selection::default());
        let pasted = rich.prepare(&mut target);
        let back = pasted.paras[0].pap.list_back;
        assert_eq!(target.styles.get(back).name, "Quote");
        assert_eq!(
            target.styles.get(pasted.paras[0].pap.style).name,
            "List Paragraph"
        );
    }

    #[test]
    fn cross_document_paste_remaps_fonts_and_reuses_conflicting_styles() {
        let mut source = Document::new();
        let font = source.font_id("Clipboard Test Font");
        source.styles.styles[0].chp.font = font;
        let chp = source.styles.get(0).chp;
        source.main.paras[0].insert(0, "Café \u{2764}\u{fe0f}", chp);
        let fragment = source.copy(
            StoryId::Main,
            Position::new(0, 0),
            Position::new(0, source.main.paras[0].len()),
        );
        let rich = RichContent::new(&source, fragment);
        let mut target = Document::new();
        target.font_id("A different font at the same numeric index");
        let original = target.styles.get(0).clone();
        target.begin("Paste", Selection::default());
        let pasted = rich.prepare(&mut target);
        let chp = pasted.paras[0].chp_of_char(0);
        assert_eq!(target.font_name(chp.font), "Clipboard Test Font");
        assert_eq!(target.styles.get(0), &original);
        let count = target.styles.styles.len();
        assert!(
            target
                .styles
                .get(pasted.paras[0].pap.style)
                .name
                .contains("Pasted")
        );
        let _ = rich.prepare(&mut target);
        assert_eq!(target.styles.styles.len(), count);
        let end = target.insert_fragment(StoryId::Main, Position::new(0, 0), &pasted);
        target.commit(Selection::caret(end));
        assert_eq!(target.main.paras[0].text, "Café \u{2764}\u{fe0f}");
        target.undo();
        assert!(target.main.paras[0].is_empty());
        assert_eq!(target.styles.styles.len(), count - 1);
    }

    #[test]
    fn copied_table_keeps_its_rows_for_other_programs() {
        let mut d = Document::new();
        d.insert_table(StoryId::Main, Position::new(0, 0), 2, 2, 6000);
        let chp = d.styles.get(0).chp;
        for (para, text) in [(0, "a"), (1, "b"), (3, "c"), (4, "")] {
            d.main.paras[para].insert(0, text, chp);
        }
        let last = d.main.paras.len() - 1;
        let frag = d.copy(
            StoryId::Main,
            Position::new(0, 0),
            Position::new(last, d.main.paras[last].len()),
        );
        assert_eq!(frag.plain_text(), "a\tb\nc\t\n");
        let doc = RichContent::new(&d, frag).document();
        let html = quill_formats::html::write_clipboard(&doc, false);
        assert_eq!(html.matches("<tr>").count(), 2);
        assert_eq!(html.matches("<td").count(), 4);
        let rtf =
            String::from_utf8_lossy(&quill_formats::rtf::write_clipboard(&doc, false)).into_owned();
        assert_eq!(rtf.matches("\\trowd").count(), 2);
        assert!(rtf.contains("\\cell"));
    }
}
