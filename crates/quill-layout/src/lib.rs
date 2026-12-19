//! Fonts, glyph rasterising and text layout for Quill.

#![deny(unsafe_code)]

pub mod fonts;
pub mod layout;
mod morx;
pub mod paginate;
pub mod raster;

pub use ab_glyph;
pub use ab_glyph::GlyphId;
pub use fonts::{Catalog, Curve, FaceChoice, FaceId, FaceKey, FontFamilyInfo, FontVariant, Fonts};
pub use layout::{
    BorderBox, Clear, Joins, LayoutOptions, ParaLayout, joins, layout_paragraph,
    layout_paragraph_joined,
};
pub use raster::{GlyphCache, ITALIC_SHEAR, Mask};

#[cfg(test)]
mod tests {
    use super::*;
    use quill_core::props::{Align, CharProps, ParaProps, TabAlign, TabStop};
    use quill_core::{Paragraph, Twips};

    fn fonts() -> Option<Fonts> {
        let f = Fonts::new(Catalog::scan_system());
        (!f.family_names().is_empty()).then_some(f)
    }

    fn names(_: u16) -> String {
        "Times".to_string()
    }

    fn para(text: &str, pap: ParaProps) -> Paragraph {
        Paragraph::with_text(text, CharProps::default(), pap)
    }

    fn lay(p: &Paragraph, width: f32, fonts: &mut Fonts) -> ParaLayout {
        let opts = LayoutOptions {
            width,
            ..Default::default()
        };
        layout_paragraph(p, &names, fonts, &opts)
    }

    #[test]
    fn superscripts_are_drawn_the_way_word_draws_them() {
        let Some(mut f) = fonts() else { return };
        let mut p = para("x2", ParaProps::default());
        p.format_range(1, 2, &mut |c| c.script = quill_core::Script::Super);
        let style_of = |l: &ParaLayout| {
            let g = &l.glyphs[1];
            l.styles[g.style as usize]
        };
        let face = f.resolve("Times", false, false);
        let amounts = f.script_sizes(face);
        let l = lay(&p, 400.0, &mut f);
        let st = style_of(&l);
        // 12 pt text: drawn at the font's own size and raise (65% and at
        // most 35% for the usual fonts).
        assert!((0.5..=0.8).contains(&amounts.super_size));
        assert!(amounts.raise <= 0.35);
        assert_eq!(st.size, (24.0 * amounts.super_size).round() / 2.0);
        assert_eq!(st.raise, (12.0 * amounts.raise).round());
        assert_eq!(st.chp.size, (24.0 * amounts.super_size).round() as u16);
        assert_eq!(p.chp_of_char(1).size, 24);
    }

    #[test]
    fn automatic_spacing_leaves_none_between_paragraphs_of_one_list() {
        let Some(mut f) = fonts() else { return };
        let mut auto = ParaProps::default();
        auto.set_auto_before(true);
        auto.set_auto_after(true);
        let in_list = |list| ParaProps {
            list: Some(quill_core::numbering::ListRef { list, level: 0 }),
            ..auto.clone()
        };
        let paras = [
            para("one", in_list(1)),
            para("two", in_list(1)),
            para("other list", in_list(2)),
            para("plain", auto.clone()),
        ];
        let opts = LayoutOptions {
            width: 400.0,
            ..Default::default()
        };
        let lay = |i: usize, f: &mut Fonts| {
            layout_paragraph_joined(&paras[i], &names, f, &opts, Joins::around(&paras, i))
        };
        let text = |l: &ParaLayout| l.lines.iter().map(|l| l.height).sum::<f32>();
        // 14 pt round a list, none between its own items.
        let first = lay(0, &mut f);
        assert_eq!(first.before, 14.0);
        assert!((first.height - first.before - text(&first)).abs() < 0.01);
        let second = lay(1, &mut f);
        assert_eq!(second.before, 0.0);
        assert!((second.height - text(&second) - 14.0).abs() < 0.01);
        // Between lists the 14 pt after one and before the next are one
        // space.
        assert_eq!(lay(2, &mut f).before, 0.0);
        let mut plain = paras.clone();
        plain[2].pap.after = 0;
        let l = layout_paragraph_joined(&plain[3], &names, &mut f, &opts, Joins::around(&plain, 3));
        assert_eq!(l.before, 14.0);
        // A set value is laid out as it is, in a list or not. Between two
        // paragraphs the larger of the space after one and before the next
        // is used, so a before past the 14 pt after adds only the excess.
        let mut set = paras.clone();
        set[1].pap.before = 400;
        let l = layout_paragraph_joined(&set[1], &names, &mut f, &opts, Joins::around(&set, 1));
        assert_eq!(l.before, 6.0);
    }

    #[test]
    fn contextual_spacing_is_suppressed_only_against_the_same_style() {
        let Some(mut f) = fonts() else { return };
        let pap = ParaProps {
            before: 120,
            after: 200,
            contextual_spacing: true,
            ..Default::default()
        };
        let paras = [
            para("one", pap.clone()),
            para("two", pap.clone()),
            para("three", ParaProps { style: 1, ..pap }),
        ];
        let layout = |i: usize, f: &mut Fonts| {
            layout_paragraph_joined(
                &paras[i],
                &names,
                f,
                &LayoutOptions::default(),
                Joins::around(&paras, i),
            )
        };
        let first = layout(0, &mut f);
        let next = layout(1, &mut f);
        let text_height = first.lines[0].height;
        assert_eq!(first.before, 6.0);
        assert!((first.height - text_height - 6.0).abs() < 0.01);
        assert_eq!(next.before, 0.0);
        assert!((next.height - next.lines[0].height - 10.0).abs() < 0.01);
        // The 6 pt before of a different style is inside the 10 pt after of
        // the paragraph above: the larger of the two is the space between.
        assert_eq!(layout(2, &mut f).before, 0.0);
    }

    #[test]
    fn a_tab_does_not_make_a_line_with_text_taller() {
        let Some(mut f) = fonts() else { return };
        let plain = para("a\tb", ParaProps::default());
        let mut big_tab = plain.clone();
        big_tab.format_range(1, 2, &mut |c| c.size = 96);
        let height = |p: &Paragraph, f: &mut Fonts| lay(p, 400.0, f).lines[0].height;
        assert_eq!(height(&big_tab, &mut f), height(&plain, &mut f));
        // A line of only a tab still has the height of the tab's font.
        let mut alone = para("\t", ParaProps::default());
        alone.format_range(0, 1, &mut |c| c.size = 96);
        assert!(height(&alone, &mut f) > height(&plain, &mut f));
    }

    #[test]
    fn space_between_paragraphs_is_the_larger_of_after_and_before() {
        let Some(mut f) = fonts() else { return };
        let mut paras = [
            para(
                "a",
                ParaProps {
                    after: 240,
                    ..Default::default()
                },
            ),
            para(
                "b",
                ParaProps {
                    before: 120,
                    ..Default::default()
                },
            ),
        ];
        let layout = |paras: &[Paragraph], f: &mut Fonts| {
            layout_paragraph_joined(
                &paras[1],
                &names,
                f,
                &LayoutOptions::default(),
                Joins::around(paras, 1),
            )
        };
        // 6 pt before inside the 12 pt after: nothing more is added.
        assert_eq!(layout(&paras, &mut f).before, 0.0);
        // 18 pt before past a 12 pt after adds 6.
        paras[1].pap.before = 360;
        assert_eq!(layout(&paras, &mut f).before, 6.0);
    }

    #[test]
    fn empty_paragraph_has_one_line_of_height() {
        let Some(mut f) = fonts() else { return };
        let l = lay(&para("", ParaProps::default()), 400.0, &mut f);
        assert_eq!(l.lines.len(), 1);
        assert!(l.height > 10.0 && l.height < 20.0, "{}", l.height);
    }

    #[test]
    fn a_line_break_at_the_end_of_a_paragraph_adds_an_empty_line() {
        use quill_core::para::chars::LINE_BREAK;
        let Some(mut f) = fonts() else { return };
        let plain = lay(&para("abc", ParaProps::default()), 400.0, &mut f);
        let text = format!("abc{LINE_BREAK}");
        let l = lay(&para(&text, ParaProps::default()), 400.0, &mut f);
        assert_eq!(plain.lines.len(), 1);
        assert_eq!(l.lines.len(), 2);
        // The new line is empty, as tall as the first, and holds the end.
        let (first, last) = (&l.lines[0], &l.lines[1]);
        assert_eq!((last.start, last.end), (text.len(), text.len()));
        assert_eq!(last.first, last.last);
        assert!((last.height - first.height).abs() < 0.01);
        assert!((l.height - 2.0 * plain.height).abs() < 0.01);
        assert_eq!(l.caret(text.len(), false).0, 1);
        // A break in the middle adds nothing of the kind.
        let mid = format!("a{LINE_BREAK}b");
        assert_eq!(
            lay(&para(&mid, ParaProps::default()), 400.0, &mut f)
                .lines
                .len(),
            2
        );
        // Two breaks in a row are two empty lines after the text.
        let two = format!("a{LINE_BREAK}{LINE_BREAK}");
        assert_eq!(
            lay(&para(&two, ParaProps::default()), 400.0, &mut f)
                .lines
                .len(),
            3
        );
    }

    #[test]
    fn long_text_wraps_at_spaces() {
        let Some(mut f) = fonts() else { return };
        let text = "The quick brown fox jumps over the lazy dog. ".repeat(6);
        let l = lay(&para(&text, ParaProps::default()), 200.0, &mut f);
        assert!(l.lines.len() > 3);
        for line in &l.lines {
            let g = &l.glyphs[line.first..line.last];
            let last_text = g
                .iter()
                .rev()
                .find(|g| g.kind == layout::Kind::Text)
                .unwrap();
            assert!(last_text.x + last_text.advance <= 200.5, "line overflows");
            // Lines break after a space, so they start with a letter.
            assert_ne!(text.as_bytes()[line.start], b' ');
        }
        // Lines cover the whole text without gaps.
        assert_eq!(l.lines[0].start, 0);
        for w in l.lines.windows(2) {
            assert_eq!(w[0].end, w[1].start);
        }
        assert_eq!(l.lines.last().unwrap().end, text.len());
    }

    #[test]
    fn centered_and_right_aligned() {
        let Some(mut f) = fonts() else { return };
        let mut pap = ParaProps {
            align: Align::Center,
            ..Default::default()
        };
        let c = lay(&para("Hello", pap.clone()), 400.0, &mut f);
        pap.align = Align::Right;
        let r = lay(&para("Hello", pap), 400.0, &mut f);
        let cl = c.lines[0].left;
        let rl = r.lines[0].left;
        assert!(cl > 150.0 && cl < 200.0, "{cl}");
        assert!((r.lines[0].end_x - 400.0).abs() < 0.5);
        assert!(rl > cl);
    }

    #[test]
    fn justified_lines_fill_the_width() {
        let Some(mut f) = fonts() else { return };
        let pap = ParaProps {
            align: Align::Justify,
            ..Default::default()
        };
        let text = "aaa bbb ccc ddd eee fff ggg hhh iii jjj kkk lll mmm nnn ooo ppp";
        let l = lay(&para(text, pap), 150.0, &mut f);
        let first = &l.lines[0];
        let g = &l.glyphs[first.first..first.last];
        let last_text = g
            .iter()
            .rev()
            .find(|g| g.kind == layout::Kind::Text)
            .unwrap();
        assert!((last_text.x + last_text.advance - 150.0).abs() < 0.5);
    }

    #[test]
    fn justified_lines_squeeze_their_spaces_to_take_one_more_word() {
        let Some(mut f) = fonts() else { return };
        let justify = ParaProps {
            align: Align::Justify,
            ..Default::default()
        };
        // Nine spaces before the last word, the only one the width is short of.
        let words = |last: &str| format!("{}{last}", "nnnn ".repeat(9));
        let mut natural = |text: &str| {
            let l = lay(&para(text, ParaProps::default()), 2000.0, &mut f);
            let space = l.glyphs[4].advance;
            (l.lines[0].end_x, space)
        };
        let (long, space) = natural(&words("nnnn"));
        let (short, _) = natural(&words("n"));
        let lines = |f: &mut _, text: &str, width: f32, pap: &ParaProps| {
            lay(&para(text, pap.clone()), width, f)
        };
        // A fifth off each space takes the word, and the line ends at the edge
        // although it is the last of its paragraph.
        let width = long - 9.0 * space * 0.2;
        let l = lines(&mut f, &words("nnnn"), width, &justify);
        assert_eq!(l.lines.len(), 1);
        assert!((l.lines[0].end_x - width).abs() < 0.1);
        // More than a quarter is too much.
        let l = lines(&mut f, &words("nnnn"), long - 9.0 * space * 0.3, &justify);
        assert_eq!(l.lines.len(), 2);
        // Only justified text squeezes.
        let l = lines(&mut f, &words("nnnn"), width, &ParaProps::default());
        assert_eq!(l.lines.len(), 2);
        // Wrapping a short word stretches the others little, so squeezing as
        // much as that would not be worth it.
        let l = lines(&mut f, &words("n"), short - 9.0 * space * 0.2, &justify);
        assert_eq!(l.lines.len(), 2);
        let l = lines(&mut f, &words("n"), short - 9.0 * space * 0.05, &justify);
        assert_eq!(l.lines.len(), 1);
        // The word that squeezed in is the last one the line takes.
        let text = format!("{} nnnn nnnn", words("nnnn"));
        let l = lines(&mut f, &text, width, &justify);
        assert_eq!(l.lines[0].end, words("nnnn").len() + 1);
    }

    #[test]
    fn default_and_custom_tabs() {
        let Some(mut f) = fonts() else { return };
        let l = lay(&para("a\tb", ParaProps::default()), 400.0, &mut f);
        let b = l.glyphs[2];
        assert!(
            (b.x - 36.0).abs() < 0.01,
            "default tab at 0.5 in, got {}",
            b.x
        );

        let mut pap = ParaProps::default();
        let inch: Twips = 1440;
        pap.set_tab(TabStop {
            pos: 2 * inch,
            align: TabAlign::Right,
            ..Default::default()
        });
        let l = lay(&para("a\tright", pap), 400.0, &mut f);
        let last = l.glyphs.last().unwrap();
        assert!(
            (last.x + last.advance - 144.0).abs() < 0.01,
            "right tab ends at 2 in"
        );
    }

    #[test]
    fn decimal_tab_aligns_on_point() {
        let Some(mut f) = fonts() else { return };
        let mut pap = ParaProps::default();
        pap.set_tab(TabStop {
            pos: 1440,
            align: TabAlign::Decimal,
            ..Default::default()
        });
        let l = lay(&para("\t12.50", pap), 400.0, &mut f);
        let point = l.glyphs.iter().find(|g| g.offset == 3).unwrap();
        assert!(
            (point.x - 72.0).abs() < 0.01,
            "point at 1 in, got {}",
            point.x
        );
    }

    /// An optional hyphen takes no room mid-line, but shows as Word's "¬"
    /// with room of its own while marks are shown, and a line can still
    /// end after it then.
    #[test]
    fn an_optional_hyphen_shows_with_marks() {
        let Some(mut f) = fonts() else { return };
        let text = "Supercali\u{00AD}fragilistic";
        let p = para(text, ParaProps::default());
        let hyphen = |l: &ParaLayout| *l.glyphs.iter().find(|g| g.offset == 9).unwrap();
        let hidden = lay(&p, 400.0, &mut f);
        assert_eq!(hyphen(&hidden).advance, 0.0);
        let marks = LayoutOptions {
            width: 400.0,
            show_marks: true,
            ..Default::default()
        };
        let shown = layout_paragraph(&p, &names, &mut f, &marks);
        assert!(hyphen(&shown).advance > 0.0);
        assert_eq!(hyphen(&shown).kind, crate::layout::Kind::Text);
        // Too narrow for the word: it ends the first line.
        let narrow = LayoutOptions {
            width: hyphen(&shown).x + hyphen(&shown).advance + 4.0,
            ..marks
        };
        let l = layout_paragraph(&p, &names, &mut f, &narrow);
        assert_eq!(l.lines.len(), 2);
        assert_eq!(l.glyphs[l.lines[1].first].offset, 11);
    }

    /// An "On" tab lines up on its own character, and its fill text is
    /// the leader drawn before it.
    #[test]
    fn a_tab_lines_up_on_its_character_with_its_own_fill() {
        let Some(mut f) = fonts() else { return };
        let fill = quill_core::props::TabLeader::Char('>');
        let mut pap = ParaProps::default();
        pap.set_tab(TabStop {
            pos: 1440,
            align: TabAlign::Decimal,
            leader: fill,
            on: ',',
        });
        let l = lay(&para("\t1.234,50", pap), 400.0, &mut f);
        let comma = l.glyphs.iter().find(|g| g.offset == 6).unwrap();
        assert!(
            (comma.x - 72.0).abs() < 0.01,
            "comma at 1 in, got {}",
            comma.x
        );
        let text = '>';
        assert!(
            l.rules
                .iter()
                .any(|r| r.kind == crate::layout::RuleKind::Leader(text)),
            "{:?}",
            l.rules
        );
    }

    #[test]
    fn caret_and_hit_testing_agree() {
        let Some(mut f) = fonts() else { return };
        let text = "Hello world, this wraps around a few times for sure.";
        let l = lay(&para(text, ParaProps::default()), 120.0, &mut f);
        for (offset, _) in text.char_indices() {
            let (li, x) = l.caret(offset, false);
            let (hit, _) = l.hit(li, x + 0.1);
            assert_eq!(hit, offset, "offset {offset}");
        }
    }

    #[test]
    fn line_breaks_and_indents() {
        let Some(mut f) = fonts() else { return };
        let pap = ParaProps {
            left: 720,
            first: -360,
            ..Default::default()
        };
        let l = lay(&para("one\u{000B}two", pap), 400.0, &mut f);
        assert_eq!(l.lines.len(), 2);
        assert!((l.lines[0].left - 18.0).abs() < 0.01);
        assert!((l.lines[1].left - 36.0).abs() < 0.01);
    }

    #[test]
    fn right_tab_at_the_margin_does_not_wrap() {
        use quill_core::props::{TabAlign, TabLeader, TabStop};
        let Some(mut f) = fonts() else { return };
        let pap = ParaProps {
            tabs: vec![TabStop {
                pos: 400 * 20,
                align: TabAlign::Right,
                leader: TabLeader::None,
                ..Default::default()
            }],
            ..Default::default()
        };
        let l = lay(&para("Left\tRight", pap), 400.0, &mut f);
        assert_eq!(l.lines.len(), 1);
        let last = l
            .glyphs
            .iter()
            .rfind(|g| g.kind == layout::Kind::Text)
            .unwrap();
        assert!((last.x + last.advance - 400.0).abs() < 0.5, "{}", last.x);
    }

    #[test]
    fn lines_flow_round_a_clear_area() {
        let Some(mut f) = fonts() else { return };
        let text = "word ".repeat(60);
        let p = para(&text, ParaProps::default());
        let names = |_: u16| "Helvetica".to_string();
        // A frame 100 points wide at the left, 30 points tall.
        let opts = LayoutOptions {
            width: 300.0,
            wrap: vec![Clear {
                top: 0.0,
                bottom: 30.0,
                left: 0.0,
                right: 100.0,
            }],
            ..Default::default()
        };
        let l = layout_paragraph(&p, &names, &mut f, &opts);
        assert!(l.lines[0].left >= 100.0, "{}", l.lines[0].left);
        let below = l.lines.iter().find(|ln| ln.top >= 30.0).unwrap();
        assert!(below.left < 1.0);
        // A frame leaving under an inch beside it pushes the lines below it.
        let opts = LayoutOptions {
            wrap: vec![Clear {
                top: 0.0,
                bottom: 30.0,
                left: 0.0,
                right: 250.0,
            }],
            ..opts
        };
        let l = layout_paragraph(&p, &names, &mut f, &opts);
        assert!(l.lines[0].top >= 30.0);
    }
}
