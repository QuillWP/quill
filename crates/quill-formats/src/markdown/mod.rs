//! Markdown: opening and saving it.

mod loss;
mod read;
mod write;

pub use loss::losses;
pub use read::{read, read_trusting};
pub use write::{PictureFile, write, write_with_pictures};

/// The font code is set in.
pub const MONO: &str = "Courier New";

/// Whether a font is a fixed-width one, by its name.
pub fn is_mono(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    [
        "courier",
        "mono",
        "consolas",
        "menlo",
        "lucida console",
        "andale",
        "source code",
        "typewriter",
    ]
    .iter()
    .any(|k| name.contains(k))
}

/// The bullet or number a paragraph's text starts with (before its tab),
/// if it is a typed list item.
pub(crate) fn list_label_of(text: &str) -> Option<(bool, String)> {
    write::list_label(text)
}

/// Take a paragraph out of one level of quote: the indent and rule a
/// Markdown quote gives it. False if it is not in a quote.
pub fn leave_quote(pap: &mut quill_core::ParaProps) -> bool {
    use quill_core::props::BorderStyle;
    let rule = &mut pap.borders.left;
    if rule.style == BorderStyle::None {
        return false;
    }
    let depth = (rule.space / read::QUOTE_GAP).clamp(1, 8);
    if depth == 1 {
        *rule = Default::default();
    } else {
        rule.space = read::QUOTE_GAP * (depth - 1);
    }
    pap.left = (pap.left - read::QUOTE_INDENT).max(0);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use quill_core::Document;
    use quill_core::para::chars;

    /// Each list paragraph's label and text, as `label|text`.
    fn labelled(doc: &Document) -> Vec<String> {
        let labels = quill_core::numbering::labels(&doc.styles.numbering, &doc.main.paras);
        labels
            .iter()
            .zip(&doc.main.paras)
            .map(|(l, p)| match l {
                Some(l) => format!("{}|{}", l.text, p.text),
                None => p.text.clone(),
            })
            .collect()
    }

    #[test]
    fn a_nested_list_of_another_kind_keeps_its_kind() {
        // Bullets after numbers at the same depth, numbers after bullets,
        // and another delimiter: each list keeps its own marks, and the
        // outer list counts on after them.
        let src = "- x\n    1. n1\n    2. n2\n\n    - b1\n    - b2\n\n\
                   1. a\n    - b\n    1) c\n2. d\n";
        let (doc, _) = read(src, None);
        assert_eq!(
            labelled(&doc),
            [
                "\u{2022}|x",
                "1.|n1",
                "2.|n2",
                "\u{25E6}|b1",
                "\u{25E6}|b2",
                "1.|a",
                "\u{25E6}|b",
                "1)|c",
                "2.|d"
            ]
        );
        // Saved and opened again, each list keeps its kind and numbers
        // (Quill writes numbers with "." unless a list must be told from
        // the one before it), and saving again changes nothing.
        let once = write(&doc);
        let back = read(&once, None).0;
        let expected: Vec<String> = labelled(&doc)
            .into_iter()
            .map(|l| l.replace("1)|", "1.|"))
            .collect();
        assert_eq!(labelled(&back), expected);
        assert_eq!(write(&back), once);
    }

    #[test]
    fn a_list_after_one_of_another_kind_starts_again() {
        // In Markdown "1. z" after the ")" list is a list of its own.
        let (doc, _) = read("1. a\n    1. x\n    1) y\n    1. z\n", None);
        assert_eq!(labelled(&doc), ["1.|a", "1.|x", "1)|y", "1.|z"]);
    }

    #[test]
    fn numbers_that_start_again_are_written_as_a_new_list() {
        // A list that starts again after a list inside it, and one whose
        // numbers skip, must not be read back as the list before it, where
        // they would take the next numbers.
        for src in [
            "5. a\n6. b\n    1. n\n0) c\n1) d\n",
            "1. a\n    1. x\n        1. y\n    3) z\n2. b\n",
        ] {
            let (doc, _) = read(src, None);
            let once = write(&doc);
            let back = read(&once, None).0;
            let numbers = |doc: &Document| -> Vec<String> {
                labelled(doc)
                    .into_iter()
                    .map(|l| l.replace(")|", ".|"))
                    .collect()
            };
            assert_eq!(numbers(&back), numbers(&doc), "{once}");
            assert_eq!(write(&back), once);
        }
    }

    #[test]
    fn code_blocks_stay_apart_and_keep_their_quotes() {
        // Each block is written as it was read, so writing again changes
        // nothing: two blocks in a row with something left out between
        // them, a block in a quote after one outside it, and front matter
        // before a block. An item holding only an empty item says nothing.
        for (src, written) in [
            (
                "```\na\n```\n\n-\n\n```\nb\n```\n",
                "```\na\n```\n\n```\nb\n```\n",
            ),
            (
                "```\na\n```\n\n> ```\n> q\n> ```\n",
                "```\na\n```\n\n> ```\n> q\n> ```\n",
            ),
            (
                "---\nt: 1\n---\n\n```\nb\n```\n",
                "---\nt: 1\n---\n\n```\nb\n```\n",
            ),
            ("```\na\n\nb\n```\n", "```\na\n\nb\n```\n"),
            ("1. 2009.\n\nText\n", "Text\n"),
        ] {
            let once = write(&read(src, None).0);
            assert_eq!(once, written, "{src:?}");
            assert_eq!(write(&read(&once, None).0), once, "{src:?}");
        }
    }

    #[test]
    fn control_characters_change_nothing_around_them() {
        // They are not written, so what is beside them reads as it will
        // without them: a "*" before a letter after "." does not close,
        // and a mark and tab start a list item.
        for (src, written) in [
            ("*.\u{1}*B\n", "\\*.\\*B\n"),
            ("a *x\u{1}* b\n", "a *x* b\n"),
            ("\\-\u{1}\tX\n", "- X\n"),
            ("4\\.\u{13}\tX\n", "4. X\n"),
        ] {
            let once = write(&read(src, None).0);
            assert_eq!(once, written, "{src:?}");
            assert_eq!(write(&read(&once, None).0), once, "{src:?}");
        }
    }

    #[test]
    fn text_after_a_line_break_and_spaces_is_escaped_as_a_line_start() {
        // The spaces after a break are not written, so "2. Y" starts the
        // line and must not read back as a list item.
        let mut doc = read("X\\\n2\\. Y\n", None).0;
        let p = &mut doc.main.paras[0];
        let at = p.text.find('2').unwrap();
        let chp = p.chp_of_char(at);
        p.insert(at, "  ", chp);
        let once = write(&doc);
        assert_eq!(once, "X\\\n2\\. Y\n");
        assert_eq!(write(&read(&once, None).0), once);
    }

    #[test]
    fn a_backslash_after_a_bare_address_escapes_what_follows() {
        // The address ends before it: "\\<", "\\*" and a line break stay
        // what they are, and the text is written the same twice.
        for (src, address) in [
            ("see www.quillwp.com\\<b> now\n", "http://www.quillwp.com"),
            ("http://x.org/a\\*\\* end\n", "http://x.org/a"),
            ("http://x.org/s\\\nnext\n", "http://x.org/s"),
        ] {
            let (doc, _) = read(src, None);
            let p = &doc.main.paras[0];
            let at = p.text.find(['w', 'h']).unwrap();
            assert_eq!(
                quill_core::link::url(p.chp_of_char(at).link),
                address,
                "{src:?}"
            );
            assert!(!p.text.contains('\\'), "{src:?}");
            let once = write(&doc);
            assert_eq!(once, src, "{src:?}");
            assert_eq!(write(&read(&once, None).0), once, "{src:?}");
        }
    }

    #[test]
    fn code_split_in_two_is_written_as_one_span() {
        // Two spans side by side read back as one with "``" in it, so
        // code split by a change Markdown does not keep is one span.
        let mut doc = read("a `x y` b\n", None).0;
        let p = &mut doc.main.paras[0];
        let at = p.text.find('y').unwrap();
        p.format_range(at, at + 1, &mut |c| {
            c.color = quill_core::props::Rgb(0xC80000)
        });
        let once = write(&doc);
        assert_eq!(once, "a `x y` b\n");
        assert_eq!(write(&read(&once, None).0), once);
    }

    #[test]
    fn an_address_with_escaped_characters_is_written_bare() {
        // Read back, "\\~" in the address is "~", so the link's text is
        // its address and it is written as it was.
        let src = "see http://x.org/a\\~b\\\\c now\n";
        let (doc, _) = read(src, None);
        let once = write(&doc);
        assert_eq!(once, src);
        assert_eq!(write(&read(&once, None).0), once);
    }

    #[test]
    fn a_mark_that_would_run_into_the_last_is_written_as_html() {
        // Bold italic then italic would be "***a****b*", one run of four;
        // the italic opens as <em> instead. Marks opened together, or
        // apart, are written as usual.
        for (src, written) in [
            ("x ***a***<em>b</em> y\n", "x ***a***<em>b</em> y\n"),
            ("*a*<strong>b</strong>\n", "*a*<strong>b</strong>\n"),
            ("***a***\n", "***a***\n"),
            ("**a*b*c**\n", "**a*b*c**\n"),
            ("**a** *b*\n", "**a** *b*\n"),
        ] {
            let (doc, _) = read(src, None);
            let once = write(&doc);
            assert_eq!(once, written, "{src:?}");
            let back = read(&once, None).0;
            assert_eq!(back.main.paras[0].runs, doc.main.paras[0].runs, "{src:?}");
            assert_eq!(write(&back), once, "{src:?}");
        }
    }

    #[test]
    fn a_link_after_an_exclamation_mark_stays_a_link() {
        // "!" right before "[" would make the link a picture.
        for src in ["Hi\\![x](http://a.org)\n", "a\\\\\\![x](http://a.org)\n"] {
            let (doc, _) = read(src, None);
            let once = write(&doc);
            assert_eq!(once, src);
            let back = read(&once, None).0;
            assert_eq!(back.main.paras[0].text, doc.main.paras[0].text);
            assert_eq!(write(&back), once);
        }
    }

    #[test]
    fn control_characters_in_an_address_are_percent_encoded() {
        // Neither form of address can hold them; encoded, the link reads
        // back and is written the same again.
        let (doc, _) = read("[x](<a\u{1}b>)\n", None);
        let once = write(&doc);
        assert_eq!(once, "[x](a%01b)\n");
        assert_eq!(write(&read(&once, None).0), once);
    }

    #[test]
    fn link_addresses_write_the_same_way_twice() {
        // A "<" is written as %3C; only spaces or parentheses that would
        // end the address early need angle brackets, so writing the
        // address again does not take them away.
        for (src, written) in [
            (
                "[data](data:text/html,<b>x</b>)\n",
                "[data](data:text/html,%3Cb>x%3C/b>)\n",
            ),
            ("[sp](<a b.md>)\n", "[sp](<a b.md>)\n"),
            ("[unbalanced](<a(b>)\n", "[unbalanced](<a(b>)\n"),
            ("[gt](a>b)\n", "[gt](a>b)\n"),
        ] {
            let once = write(&read(src, None).0);
            assert_eq!(once, written, "{src:?}");
            assert_eq!(write(&read(&once, None).0), once, "{src:?}");
        }
    }

    #[test]
    fn headings_keep_their_look_when_opened_and_write_back_plain() {
        // Opening a file links every style to the default character style
        // and builds it again from its own formatting, so the reader's
        // heading sizes and weight must be that formatting. Heading 4 and
        // 6 are not bold by default; written back they must not gain "**".
        let src = "# One\n\n#### Four\n\n###### Six\n";
        let (mut doc, _) = read(src, None);
        doc.keep_in_bounds();
        for (level, size) in [(1, 40), (4, 26), (6, 24)] {
            let id = doc.styles.find(&format!("heading {level}")).unwrap();
            let chp = doc.styles.get(id).chp;
            assert!(chp.bold && chp.size == size, "heading {level}");
        }
        assert_eq!(write(&doc), src);
    }

    #[test]
    fn quotes_and_lists_inside_list_items_stay_there() {
        // Each is written as it reads, and writing it again changes
        // nothing. A quote inside an item has the item's indent before its
        // mark; the other way round would read back as code. A list that
        // starts an item starts at its usual column ("1.  - a"), so the
        // lists under it stay in it ("-   - x" then "        - y").
        for (src, written) in [
            ("- > a quote in an item\n", "- > a quote in an item"),
            (
                "- item\n\n    > quote under the item\n",
                "- item\n\n    > quote under the item",
            ),
            (
                "1. one\n    > quoted\n2. two\n",
                "1. one\n\n    > quoted\n\n2. two",
            ),
            (
                "> - in a quote\n>\n>     continued in the item\n",
                "> - in a quote\n>\n>     continued in the item",
            ),
            ("1. - a\n   - b\n2. c\n", "1.  - a\n    - b\n\n2. c"),
            ("- - x\n      - y\n", "-   - x\n        - y"),
        ] {
            let (doc, _) = read(src, None);
            let once = write(&doc);
            assert_eq!(once.trim_end(), written, "{src:?}");
            let back = read(&once, None).0;
            assert_eq!(labelled(&back), labelled(&doc), "{src:?}");
            assert!(
                back.main
                    .paras
                    .iter()
                    .all(|p| p.pap.shading_color.is_none()),
                "{once}"
            );
            assert_eq!(write(&back), once, "{src:?}");
        }
    }

    #[test]
    fn lists_are_lists_and_save_back_as_markdown_lists() {
        let src =
            "- one\n- two\n  1. inner\n  2. inner two\n- three\n\nBetween\n\n3. three\n4. four\n";
        let (doc, report) = read(src, None);
        assert!(report.is_empty(), "{:?}", report.notes());
        let labels = quill_core::numbering::labels(&doc.styles.numbering, &doc.main.paras);
        let shown: Vec<String> = labels
            .iter()
            .zip(&doc.main.paras)
            .map(|(l, p)| match l {
                Some(l) => format!("{}|{}", l.text, p.text),
                None => p.text.clone(),
            })
            .collect();
        assert_eq!(
            shown,
            [
                "\u{2022}|one",
                "\u{2022}|two",
                "1.|inner",
                "2.|inner two",
                "\u{2022}|three",
                "Between",
                "3.|three",
                "4.|four"
            ]
        );
        let out = write(&doc);
        assert!(out.contains("- one\n- two\n"), "{out}");
        assert!(out.contains("\n    1. inner\n    2. inner two\n"), "{out}");
        assert!(out.contains("\n- three\n"), "{out}");
        assert!(out.contains("3. three\n4. four"), "{out}");
        assert!(
            losses(&doc, &doc.props).is_empty(),
            "{:?}",
            losses(&doc, &doc.props)
        );
        let (back, _) = read(&out, None);
        assert_eq!(texts(&back), texts(&doc));
    }

    #[test]
    fn leaving_a_quote_takes_off_one_level() {
        let (doc, _) = read("> > deep\n", None);
        let mut pap = doc.main.paras[0].pap.clone();
        assert!(leave_quote(&mut pap));
        let mut one = Document::new();
        one.main.paras[0].pap = pap.clone();
        one.main.paras[0].insert(0, "deep", one.styles.get(0).chp);
        assert_eq!(write(&one).trim(), "> deep");
        assert!(leave_quote(&mut pap));
        assert_eq!(
            (pap.left, pap.borders.left.style),
            (0, quill_core::props::BorderStyle::None)
        );
        assert!(!leave_quote(&mut pap));
    }

    /// Each paragraph's text, with a list item's number or bullet before
    /// it as Quill shows it.
    fn texts(doc: &Document) -> Vec<String> {
        doc.with_list_numbers_as_text()
            .main
            .paras
            .iter()
            .map(|p| p.text.clone())
            .collect()
    }

    const SAMPLE: &str = "\
# Title

Some *italic*, **bold**, ***both***, ~~struck~~ and `code` text with a [link](https://example.com/a_b) and <u>under</u>.

## Lists

- one
- two
    - nested
- three

1. first
2. second

> quoted text
> over two lines

---

```
fn main() {}
```

| Name | Count |
| --- | ---: |
| apples | 3 |
| pears | 12 |
";

    #[test]
    fn reads_the_blocks_of_a_document() {
        let (doc, report) = read(SAMPLE, None);
        assert!(report.is_empty(), "{:?}", report.notes());
        let t = texts(&doc);
        assert_eq!(t[0], "Title");
        assert_eq!(
            doc.styles.heading_level(doc.main.paras[0].pap.style),
            Some(1)
        );
        assert_eq!(
            t[1],
            "Some italic, bold, both, struck and code text with a link and under."
        );
        assert_eq!(
            doc.styles.heading_level(doc.main.paras[2].pap.style),
            Some(2)
        );
        assert_eq!(
            &t[3..6],
            ["\u{2022}\tone", "\u{2022}\ttwo", "\u{25E6}\tnested"]
        );
        assert_eq!(t[6], "\u{2022}\tthree");
        assert_eq!(&t[7..9], ["1.\tfirst", "2.\tsecond"]);
        assert_eq!(t[9], "quoted text over two lines");
        assert_eq!(
            doc.main.paras[9].pap.borders.left.style,
            quill_core::props::BorderStyle::Single
        );
        assert!(doc.main.paras[10].text.is_empty());
        assert_eq!(t[11], "fn main() {}");
        assert!(doc.main.paras[11].pap.shading_color.is_some());
        // The table: two rows of two cells and a row end each, then the
        // paragraph a document ends with.
        let table: Vec<_> = doc.main.paras[12..]
            .iter()
            .map(|p| (p.text.as_str(), p.mark))
            .collect();
        use quill_core::Mark::*;
        assert_eq!(
            table,
            [
                ("Name", CellEnd),
                ("Count", CellEnd),
                ("", RowEnd),
                ("apples", CellEnd),
                ("3", CellEnd),
                ("", RowEnd),
                ("pears", CellEnd),
                ("12", CellEnd),
                ("", RowEnd),
                ("", Paragraph),
            ]
        );
        assert_eq!(doc.main.paras[13].pap.align, quill_core::Align::Right);
    }

    #[test]
    fn reads_character_formats_and_links() {
        let (doc, _) = read("a *b* **c** ~~d~~ [e](https://x.org/) `f`", None);
        let p = &doc.main.paras[0];
        let look = |s: &str| p.chp_of_char(p.text.find(s).unwrap());
        assert!(look("b").italic && !look("b").bold);
        assert!(look("c").bold);
        assert!(look("d").strike);
        assert_eq!(quill_core::link::url(look("e").link), "https://x.org/");
        assert!(is_mono(doc.font_name(look("f").font)));
        assert!(!look("a").italic);
    }

    #[test]
    fn reference_links_escapes_entities_and_breaks() {
        let (doc, _) = read(
            "[site][s] and [s] \\*not\\* &amp; &#65;\nsoft  \nhard\\\nlast\n\n[s]: https://s.example/ \"title\"\n",
            None,
        );
        let p = &doc.main.paras[0];
        assert_eq!(
            p.text,
            format!(
                "site and s *not* & A soft{b}hard{b}last",
                b = chars::LINE_BREAK
            )
        );
        let link = p.chp_of_char(0).link;
        assert_eq!(quill_core::link::url(link), "https://s.example/");
        assert_eq!(doc.main.paras.len(), 1);
    }

    #[test]
    fn setext_headings_and_indented_code_and_lazy_quotes() {
        let (doc, _) = read(
            "Big\n===\n\nSmall\n---\n\n    code line\n\n> lazy\ncontinued\n",
            None,
        );
        let level = |i: usize| doc.styles.heading_level(doc.main.paras[i].pap.style);
        assert_eq!((level(0), level(1)), (Some(1), Some(2)));
        assert_eq!(doc.main.paras[2].text, "code line");
        assert_eq!(doc.main.paras[3].text, "lazy continued");
    }

    #[test]
    fn html_and_footnote_markers_are_kept_as_text_and_reported() {
        let (doc, report) = read(
            "<div>raw</div>\n\nText with <span>tag</span>[^1]\n\n[^1]: note\n",
            None,
        );
        assert_eq!(doc.main.paras[0].text, "<div>raw</div>");
        assert!(report.notes().contains(&crate::report::MARKDOWN_HTML));
        assert!(report.notes().contains(&crate::report::MARKDOWN_NOTES));
    }

    #[test]
    fn front_matter_is_kept_and_written_back_unfenced() {
        let text = "---\ntitle: Hi\n---\n\n# Head\n";
        let (doc, _) = read(text, None);
        assert_eq!(doc.main.paras[0].text, "---");
        assert_eq!(write(&doc), text);
    }

    #[test]
    fn what_is_written_reads_back_the_same() {
        let (doc, _) = read(SAMPLE, None);
        let first = write(&doc);
        let (again, report) = read(&first, None);
        assert!(report.is_empty());
        assert_eq!(texts(&doc), texts(&again));
        assert_eq!(write(&again), first);
    }

    #[test]
    fn writes_the_marks_the_text_needs() {
        let (doc, _) = read(
            "# Head\n\nA **bold *and italic* run**, `` a ` b `` tick, snake_case, a\\_b.\n\n1\\. not a list\n\n\\# no\n\n1. one\n2. two\n\n- x\n  more\n",
            None,
        );
        let out = write(&doc);
        let (back, _) = read(&out, None);
        assert_eq!(texts(&back), texts(&doc), "{out}");
        assert!(out.contains("**bold *and italic* run**"), "{out}");
        assert!(out.contains("snake_case"), "{out}");
        assert!(out.contains("\n1\\. not a list"), "{out}");
        assert!(out.contains("\n\\# no"), "{out}");
        assert!(out.contains("``a ` b``"), "{out}");
    }

    #[test]
    fn spaces_stay_outside_marks() {
        let mut doc = Document::new();
        let bold = quill_core::CharProps {
            bold: true,
            ..doc.styles.get(0).chp
        };
        let plain = doc.styles.get(0).chp;
        let mut p = quill_core::Paragraph::new(doc.styles.get(0).pap.clone(), plain);
        p.insert(0, "a", plain);
        p.insert(1, " word ", bold);
        p.insert(7, "b", plain);
        doc.main.paras = vec![p];
        assert_eq!(write(&doc), "a **word** b\n");
    }

    #[test]
    fn nested_lists_quotes_and_continuations() {
        let text = "- a\n    - b\n\n    para in b\n- c\n\n> q1\n>\n> q2\n>\n> > deeper\n";
        let (doc, _) = read(text, None);
        let out = write(&doc);
        let (back, _) = read(&out, None);
        assert_eq!(texts(&back), texts(&doc), "{out}");
        assert_eq!(write(&back), out);
    }

    #[test]
    fn tables_keep_alignment_and_header() {
        let text = "| L | C | R |\n| :--- | :---: | ---: |\n| a | b | c |\n";
        let (doc, _) = read(text, None);
        let out = write(&doc);
        assert_eq!(
            out,
            "| L | C | R |\n| --- | :---: | ---: |\n| a | b | c |\n"
        );
    }

    #[test]
    fn pictures_are_kept_as_reference_definitions() {
        // A 1 x 1 PNG.
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
        let text = format!("Look: ![dot][d] here\n\n[d]: data:image/png;base64,{png}\n");
        let (doc, report) = read(&text, None);
        assert!(report.is_empty(), "{:?}", report.notes());
        assert_eq!(doc.objects.len(), 1);
        assert!(doc.main.paras[0].text.contains(chars::OBJECT));
        let out = write(&doc);
        assert!(out.starts_with("Look: ![Picture][img1] here\n\n[img1]: data:image/png;base64,"));
        let (back, _) = read(&out, None);
        assert_eq!(back.objects.len(), 1);
    }

    #[test]
    fn a_picture_that_is_not_found_leaves_its_description() {
        let dir = picture_tree("missing-description");
        let (doc, report) = read(
            "![a cat](missing.png) and ![](https://x.org/a.png)",
            Some(&dir.join("doc")),
        );
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(doc.main.paras[0].text, "a cat and [image]");
        assert!(report.notes().contains(&crate::report::MARKDOWN_PICTURES));
        assert!(
            report
                .notes()
                .contains(&crate::report::MARKDOWN_LINKED_PICTURES)
        );
    }

    #[test]
    fn a_picture_on_the_web_stays_a_link_to_it() {
        let text = "A ![logo [v2]](https://x.org/a_b.png) and ![](https://x.org/c.png).\n";
        let (doc, _) = read(text, None);
        assert_eq!(doc.objects.len(), 0);
        let p = &doc.main.paras[0];
        assert_eq!(p.text, "A [image: logo [v2]] and [image].");
        let link = p.chp_at(3).link;
        assert_ne!(link, 0);
        assert_eq!(quill_core::link::url(link), "https://x.org/a_b.png");
        // Written back as the same picture references, not as text links.
        let out = write(&doc);
        assert_eq!(
            out,
            "A ![logo \\[v2\\]](https://x.org/a_b.png) and ![](https://x.org/c.png).\n"
        );
        let (again, _) = read(&out, None);
        assert_eq!(write(&again), out);
    }

    #[test]
    fn bare_web_addresses_become_links() {
        let text = "See https://example.com/a_b?x=1, www.example.org. (http://x.io/p) and **https://b.com**.\n";
        let (doc, _) = read(text, None);
        let p = &doc.main.paras[0];
        let links: Vec<(String, String)> = p
            .runs
            .iter()
            .scan(0, |at, run| {
                let seg = p.text[*at..*at + run.len].to_string();
                *at += run.len;
                Some((seg, run.chp.link))
            })
            .filter(|(_, l)| *l != 0)
            .map(|(t, l)| (t, quill_core::link::url(l)))
            .collect();
        assert_eq!(
            links,
            [
                (
                    "https://example.com/a_b?x=1".into(),
                    "https://example.com/a_b?x=1".into()
                ),
                ("www.example.org".into(), "http://www.example.org".into()),
                ("http://x.io/p".into(), "http://x.io/p".into()),
                ("https://b.com".into(), "https://b.com".into()),
            ]
        );
        assert!(p.text.contains(", "));
        // Inside a link's own text an address is not linked a second time, and
        // a word that merely ends in "www." or "http" is left alone.
        let (doc, _) = read(
            "[https://a.org](https://b.org) awww.example xhttp://y.org",
            None,
        );
        let p = &doc.main.paras[0];
        assert_eq!(
            quill_core::link::url(p.chp_of_char(0).link),
            "https://b.org"
        );
        assert_eq!(p.chp_at(p.text.len() - 1).link, 0);
        // Written and read again, an address is stable.
        let (doc, _) = read("go to http://a.org/x now\n", None);
        let out = write(&doc);
        assert_eq!(out, "go to http://a.org/x now\n");
        assert_eq!(write(&read(&out, None).0), out);
    }

    #[test]
    fn the_same_picture_at_two_sizes_is_one_file() {
        // A picture shown twice at different sizes is two objects with the
        // same bytes. Opened again it is one picture, so it is written as
        // one file (or one embedded copy), and the second save matches.
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
        let (mut doc, _) = read(
            &format!("![a][d] and ![b][d]\n\n[d]: data:image/png;base64,{png}\n"),
            None,
        );
        let p = &doc.main.paras[0];
        let at = p.text.rfind(quill_core::para::chars::OBJECT).unwrap();
        let mut pic = doc.picture(p.chp_of_char(at).object).unwrap().clone();
        pic.size = (pic.size.0 * 2, pic.size.1 * 2);
        doc.set_picture(
            quill_core::StoryId::Main,
            quill_core::Position::new(0, at),
            pic,
        );
        let p = &doc.main.paras[0];
        assert_ne!(p.chp_of_char(0).object, p.chp_of_char(at).object);
        let (text, files) = write_with_pictures(&doc, "Two_images");
        assert_eq!(files.len(), 1);
        let name = &files[0].name;
        assert_eq!(
            text,
            format!("![Picture](Two_images/{name}) and ![Picture](Two_images/{name})\n")
        );
        let embedded = write(&doc);
        assert_eq!(embedded.matches("[img1]").count(), 3, "{embedded}");
        assert!(!embedded.contains("[img2]"));
        assert_eq!(write(&read(&embedded, None).0), embedded);
    }

    #[test]
    fn saving_copies_the_pictures_into_a_folder_beside_the_file() {
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
        let (doc, _) = read(
            &format!("One ![a][d] and ![b][d].\n\n[d]: data:image/png;base64,{png}\n"),
            None,
        );
        let (text, files) = write_with_pictures(&doc, "Trip_images");
        assert_eq!(files.len(), 1);
        let name = &files[0].name;
        assert!(name.starts_with("image1-") && name.ends_with(".png"));
        assert_eq!(
            text,
            format!("One ![Picture](Trip_images/{name}) and ![Picture](Trip_images/{name}).\n")
        );
        // Through save: the folder is made and the Markdown opens with the pictures.
        let dir = std::env::temp_dir().join(format!("quill-md-pictures-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Trip 2026.md");
        crate::save(&doc, &path, crate::Format::Markdown).unwrap();
        assert!(dir.join("Trip_2026_images").join(name).is_file());
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(
            saved.contains(&format!("(Trip_2026_images/{name})")),
            "{saved}"
        );
        assert!(!saved.contains("base64"));
        let (back, report) = read(&saved, Some(&dir));
        assert!(report.is_empty(), "{:?}", report.notes());
        assert_eq!(back.objects.len(), 1);
        // A document with no pictures makes no folder.
        let plain = dir.join("Plain.md");
        crate::save(
            &read("Just text\n", None).0,
            &plain,
            crate::Format::Markdown,
        )
        .unwrap();
        assert!(!dir.join("Plain_images").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A folder with a document folder inside it and a picture in each.
    fn picture_tree(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("quill-md-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("doc/sub")).unwrap();
        std::fs::create_dir_all(dir.join("private")).unwrap();
        let png = crate::odt_read::base64_decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==").unwrap();
        // Different trailing bytes keep the pictures from merging into one
        // object when they are loaded.
        for (n, p) in ["doc/inside.png", "doc/sub/deeper.png", "private/photo.png"]
            .into_iter()
            .enumerate()
        {
            let mut bytes = png.clone();
            bytes.push(n as u8);
            std::fs::write(dir.join(p), &bytes).unwrap();
        }
        let dir = dir.canonicalize().unwrap();
        // Windows canonicalizes to a verbatim path (\\?\C:\...), whose
        // backslashes Markdown reads as escapes. Use the ordinary form.
        #[cfg(windows)]
        let dir = std::path::PathBuf::from(dir.to_string_lossy().trim_start_matches(r"\\?\"));
        dir
    }

    #[test]
    fn pictures_outside_the_folder_wait_for_permission() {
        let dir = picture_tree("outside");
        let doc = dir.join("doc");
        let absolute = dir.join("private/photo.png");
        // Elsewhere the link is simply missing, and missing pictures are not
        // asked about.
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.join("private"), doc.join("link")).unwrap();
        let text = format!(
            "![a](inside.png)\n\n![b](sub/deeper.png)\n\n![c](../private/photo.png)\n\n\
             ![d]({})\n\n![e](file://{})\n\n![f](link/photo.png)\n\n![g](..%2Fprivate%2Fphoto.png)\n\n\
             ![h](sub/../inside.png)",
            absolute.display(),
            absolute.display()
        );
        let (doc_in, report) = read(&text, Some(&doc));
        // Inside, in a subfolder, and wandering back in with "..": loaded.
        assert_eq!(doc_in.objects.len(), 2);
        assert!(
            report
                .notes()
                .contains(&crate::report::MARKDOWN_OUTSIDE_PICTURES)
        );
        // One outside file, however it was named (relative, absolute, file
        // URL, through a symlink, percent-encoded), named as the system
        // spells it in full (on Windows, the verbatim \\?\ form).
        assert_eq!(
            report.outside_pictures,
            vec![absolute.canonicalize().unwrap()]
        );
        // With permission they all load.
        let (doc_all, report) = read_trusting(&text, Some(&doc), true);
        assert_eq!(doc_all.objects.len(), 3);
        assert!(report.outside_pictures.is_empty());
        assert!(
            !report
                .notes()
                .contains(&crate::report::MARKDOWN_OUTSIDE_PICTURES)
        );
        // No folder to be inside of: nothing local is read unasked.
        let (none, report) = read(&format!("![x]({})", absolute.display()), None);
        assert_eq!(none.objects.len(), 0);
        assert!(report.outside_pictures.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_pictures_are_not_asked_about() {
        let dir = picture_tree("missing");
        let (_, report) = read("![x](../private/nope.png)", Some(&dir.join("doc")));
        assert!(report.outside_pictures.is_empty());
        assert!(report.notes().contains(&crate::report::MARKDOWN_PICTURES));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn markdown_and_its_backups_open_by_name() {
        let dir = picture_tree("open");
        for extension in ["md", "MARKDOWN", "md-backup", "markdown-backup"] {
            assert!(crate::READABLE.contains(&extension.to_ascii_lowercase().as_str()));
            let path = dir.join("doc/Notes").with_extension(extension);
            std::fs::write(&path, "# Release notes\n\nSome *words*.\n").unwrap();
            let (doc, report) = crate::load_reported(&path, true).unwrap();
            assert_eq!(report.source, Some(crate::Format::Markdown), "{extension}");
            assert_eq!(doc.main.paras[0].text, "Release notes");
            assert!(doc.main.paras[1].chp_of_char(5).italic);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_file_opens_in_the_default_font_and_loads_outside_pictures_only_if_trusted() {
        let dir = picture_tree("trusting");
        let file = dir.join("doc/Notes.md");
        std::fs::write(&file, "Text\n\n![c](../private/photo.png)\n").unwrap();
        let (doc, report) = crate::load_reported(&file, true).unwrap();
        let body = doc.main.paras[0].chp_of_char(0);
        assert_eq!(
            (doc.font_name(body.font), body.size),
            (quill_core::default_font(), 24)
        );
        // A picture outside the file's folder is left out, and listed.
        assert_eq!(doc.objects.len(), 0);
        assert_eq!(report.outside_pictures.len(), 1);
        // Trusting the file loads it.
        let (doc, report) = crate::load_reported_trusting(&file, true, true).unwrap();
        assert_eq!(doc.objects.len(), 1);
        assert!(report.outside_pictures.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_file_too_big_for_quill_is_refused_before_it_is_built() {
        let dir = std::env::temp_dir().join(format!("quill-md-big-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("big.md");
        std::fs::write(&path, "x\n".repeat(quill_core::limits::MAX_PARAGRAPHS + 1)).unwrap();
        let error = crate::load(&path).unwrap_err();
        assert!(matches!(error, crate::LoadError::TooLarge(_)), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_save_does_not_replace_pictures_used_by_the_old_markdown() {
        let dir = std::env::temp_dir().join(format!("quill-md-failed-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Notes.md");
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
        let (doc, _) = read(&format!("![a](data:image/png;base64,{png})"), None);
        crate::save(&doc, &path, crate::Format::Markdown).unwrap();
        let (_, files) = write_with_pictures(&doc, "Notes_images");
        let picture = dir.join("Notes_images").join(&files[0].name);
        let original = std::fs::read(&picture).unwrap();
        let mut changed = doc.clone();
        let quill_core::Object::Picture(pic) = &mut changed.objects[0] else {
            panic!("expected a picture")
        };
        // A PNG with trailing bytes is still readable but has different content.
        let mut bytes = pic.data.to_vec();
        bytes.push(0);
        pic.data = bytes.into();
        let (_, changed_files) = write_with_pictures(&changed, "Notes_images");
        assert_ne!(files[0].name, changed_files[0].name);
        // A directory at the final destination makes the final replace fail.
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(crate::save(&changed, &path, crate::Format::Markdown).is_err());
        assert_eq!(std::fs::read(&picture).unwrap(), original);
        // A conflicting user-owned file must also survive an otherwise valid save.
        std::fs::remove_dir(&path).unwrap();
        std::fs::write(&path, b"old Markdown").unwrap();
        std::fs::write(&picture, b"keep this existing file").unwrap();
        assert!(crate::save(&doc, &path, crate::Format::Markdown).is_err());
        assert_eq!(std::fs::read(&picture).unwrap(), b"keep this existing file");
        assert_eq!(std::fs::read(&path).unwrap(), b"old Markdown");
        #[cfg(unix)]
        {
            let other = dir.join("Other.md");
            let outside = dir.join("outside");
            std::fs::create_dir(&outside).unwrap();
            std::os::unix::fs::symlink(&outside, dir.join("Other_images")).unwrap();
            assert!(crate::save(&doc, &other, crate::Format::Markdown).is_err());
            assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_document_from_markdown_loses_nothing() {
        let (doc, _) = read(SAMPLE, None);
        assert_eq!(
            losses(&doc, &quill_core::DocumentProps::default()),
            Vec::<&str>::new()
        );
    }

    #[test]
    fn features_markdown_cannot_carry_are_named() {
        let mut doc = Document::new();
        let font = doc.font_id("Zapfino");
        let mut chp = doc.styles.get(0).chp;
        chp.font = font;
        chp.color = quill_core::Rgb(0xFF0000);
        chp.small_caps = true;
        let mut pap = doc.styles.get(0).pap.clone();
        pap.align = quill_core::Align::Center;
        pap.tabs.push(quill_core::TabStop {
            pos: 1440,
            ..Default::default()
        });
        doc.main.paras = vec![quill_core::Paragraph::with_text("Styled", chp, pap)];
        doc.props.page_width = 11906;
        doc.summary.author = "Someone".into();
        let found = losses(&doc, &quill_core::DocumentProps::default());
        for expected in [
            loss::FONTS,
            loss::COLORS,
            loss::EFFECTS,
            loss::ALIGNMENT,
            loss::TABS,
            loss::PAGE,
            loss::SUMMARY,
        ] {
            assert!(
                found.contains(&expected),
                "{expected} missing from {found:?}"
            );
        }
        assert!(!found.contains(&loss::HEADERS));
    }

    #[test]
    fn headers_footnotes_changes_and_text_boxes_are_named() {
        let mut doc = Document::new();
        let n = doc.styles.get(0).clone();
        let mut framed = quill_core::Paragraph::with_text("Boxed", n.chp, n.pap.clone());
        framed.pap.frame = Some(Default::default());
        let mut broken = quill_core::Paragraph::with_text("Next", n.chp, n.pap.clone());
        broken.pap.page_break_before = true;
        doc.main.paras = vec![framed, broken];
        doc.headers[0].paras = vec![quill_core::Paragraph::with_text(
            "Running head",
            n.chp,
            n.pap.clone(),
        )];
        let found = losses(&doc, &quill_core::DocumentProps::default());
        assert!(found.contains(&loss::FRAMES), "{found:?}");
        assert!(found.contains(&loss::BREAKS), "{found:?}");
        assert!(found.contains(&loss::HEADERS), "{found:?}");
    }

    #[test]
    fn saves_and_opens_files_by_extension() {
        let dir = std::env::temp_dir().join(format!("quill-md-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["a.md", "b.markdown"] {
            let path = dir.join(name);
            std::fs::write(&path, SAMPLE).unwrap();
            let doc = crate::load(&path).unwrap();
            assert_eq!(doc.main.paras[0].text, "Title");
            let out = dir.join(format!("out-{name}"));
            crate::save(&doc, &out, crate::Format::Markdown).unwrap();
            let text = std::fs::read_to_string(&out).unwrap();
            assert_eq!(text, write(&doc));
            assert_eq!(
                crate::load(&out).unwrap().main.paras.len(),
                doc.main.paras.len()
            );
        }
        assert_eq!(
            crate::Format::from_path(std::path::Path::new("x.MD")),
            Some(crate::Format::Markdown)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hostile_input_stays_bounded() {
        let deep = "> ".repeat(500) + "x";
        let (doc, _) = read(&deep, None);
        assert!(!doc.main.paras.is_empty());
        let list = (0..200)
            .map(|k| format!("{}- x", " ".repeat(k * 2)))
            .collect::<Vec<_>>()
            .join("\n");
        let _ = read(&list, None);
        let brackets = "[".repeat(5000) + &"]".repeat(5000);
        let _ = read(&brackets, None);
        let _ = read(&"*a ".repeat(5000), None);
        let wide = format!(
            "{}\n{}\n{}",
            "|a".repeat(400) + "|",
            "|-".repeat(400) + "|",
            "|b".repeat(400) + "|"
        );
        let (doc, _) = read(&wide, None);
        assert!(doc.main.paras.len() < 2000);
    }
}
