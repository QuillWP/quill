//! Build documents for the features changed since 0.30, for test documents
//! and fuzz seeds:
//! `cargo run -p quill-formats --example citation_seeds <out>`.
//!
//! Sources read from a .bib and a .ris written here, cited in the text and
//! in footnotes in each bibliography style, with a bibliography; citations
//! pasted into another document whose tags clash, and into a header and
//! footnotes; footnotes holding pictures; "Page X of Y" headers and footers;
//! column breaks; and documents with hundreds of lists, some of them unused
//! by the time they are saved. Each is saved to `<out>/quill` in every
//! format, and the reference files to `<out>/refs`.

use quill_core::bibstyle::BibStyle;
use quill_core::para::chars;
use quill_core::picture::Picture;
use quill_core::sources::{BibliographyOptions, Citation, CitationEntry};
use quill_core::{Document, Position, Selection, StoryId};
use quill_formats::Format;
use std::path::Path;

const BIB: &str = r#"
@string{jml = "Journal of Machine Lettering"}
@string{press = {Harbor {\&} Finch Press}}

@book{knuth1984,
  author = {Knuth, Donald E.},
  title = {The {\TeX}book},
  publisher = {Addison-Wesley},
  address = {Reading, MA},
  year = 1984,
  edition = {First}
}

@article{garcia-2019,
  author = {Garc{\'\i}a M{\'a}rquez, Ana and O'Neil, Patrick and {World Health Organization}},
  title = {Spacing, kerning and the reader's eye: a {Bayesian} view},
  journal = jml,
  volume = {12},
  number = {3},
  pages = {101--129},
  month = mar,
  year = {2019},
  doi = {https://doi.org/10.1000/xyz.2019.03}
}

@incollection{chen2021,
  author = {Chen, Wei and van der Berg, Johannes, Jr.},
  title = {Footnotes in the age of the screen},
  booktitle = {Essays on Typesetting},
  editor = {Smith, Jane and Doe, John},
  publisher = press,
  pages = {33--58},
  year = {2021}
}

@inproceedings{lee:2022,
  author = {Lee, Min-jun},
  title = {Fast hyphenation with tries},
  booktitle = {Proceedings of the Conference on Document Engineering},
  pages = {1-10},
  year = {2022},
  month = {oct},
  url = {https://example.org/papers/lee2022.pdf}
}

@techreport{nist_1999,
  author = {{National Institute of Standards and Technology}},
  title = {Fonts, glyphs and ~tildes~ in reports},
  institution = {NIST},
  year = {1999},
  number = {TR--1234}
}

@misc{web_2024,
  title = {How to cite a website},
  howpublished = {\url{https://example.com/cite}},
  year = {2024},
  note = {Accessed 2024-05-01}
}

@book{anon,
  title = {Anonymous Works of the Seventeenth Century},
  year = {n.d.}
}
"#;

const RIS: &str = "TY  - JOUR\r\nAU  - Okafor, Chidi\r\nAU  - Nakamura, Yuki\r\nTI  - Reading speed on paper and on screen\r\nT2  - Journal of Reading Research\r\nPY  - 2018/06/15\r\nVL  - 41\r\nIS  - 2\r\nSP  - 210\r\nEP  - 231\r\nDO  - 10.1000/jrr.2018.41\r\nER  - \r\n\
TY  - BOOK\r\nAU  - Dubois, Marie-Claire\r\nTI  - Typographie et lecture\r\nPB  - Gallimard\r\nCY  - Paris\r\nPY  - 2005\r\nKW  - typography\r\nN1  - A long note that continues\r\n  on the next line\r\nER  - \r\n\
TY  - CHAP\r\nAU  - Ivanov, Sergei\r\nED  - Petrova, Olga\r\nTI  - Cyrillic type design\r\nBT  - Alphabets of the World\r\nSP  - 77\r\nEP  - 99\r\nPY  - 2011\r\nER  - \r\n\
TY  - ELEC\r\nTI  - The style guide\r\nUR  - https://example.net/style\r\nY2  - 2023/11/02\r\nER  - \r\n";

/// The words cited, in order, with what each citation adds.
const CITES: [(&[&str], &str, &str, &str); 8] = [
    (&["knuth1984"], "", "", "12"),
    (&["garcia-2019", "chen2021"], "see", "", ""),
    (&["lee:2022"], "", "for a survey", "3-4"),
    (&["nist_1999"], "", "", ""),
    (&["web_2024"], "cf.", "", ""),
    (&["anon"], "", "", "ix"),
    (&["OkaforNakamura2018"], "", "", "212"),
    (&["Dubois2005", "Ivanov2011", "knuth1984"], "", "", ""),
];

fn picture(seed: u32) -> Picture {
    let pixels: Vec<u32> = (0..64u32)
        .map(|i| (i * 0x0304_0506).wrapping_add(seed * 0x0101_0101) & 0x00FF_FFFF)
        .collect();
    Picture::from_bytes(quill_formats::png::encode(8, 8, &pixels)).expect("a PNG")
}

/// Sources from the .bib and .ris above, with the RIS tags made predictable.
fn sources() -> Vec<quill_core::sources::Source> {
    let mut list = quill_formats::bibtex::parse(BIB).sources;
    let mut ris = quill_formats::ris::parse(RIS).sources;
    for (s, tag) in ris.iter_mut().zip([
        "OkaforNakamura2018",
        "Dubois2005",
        "Ivanov2011",
        "style_2023",
    ]) {
        s.tag = tag.into();
    }
    list.extend(ris);
    list
}

fn cite(
    doc: &mut Document,
    at: Position,
    (tags, prefix, suffix, pages): (&[&str], &str, &str, &str),
) {
    let entries = tags
        .iter()
        .enumerate()
        .map(|(i, tag)| CitationEntry {
            prefix: if i == 0 { prefix.into() } else { String::new() },
            suffix: if i + 1 == tags.len() {
                suffix.into()
            } else {
                String::new()
            },
            pages: if i == 0 { pages.into() } else { String::new() },
            no_year: tag == &"anon",
            ..CitationEntry::new(tag)
        })
        .collect();
    let chp = doc.main.paras[at.para].chp_at(at.offset);
    doc.insert_citation(at, chp, Citation { entries });
}

/// "Page X of Y" in the header and the date in the footer.
fn page_fields(doc: &mut Document) {
    let header = StoryId::Header.header_index();
    let footer = StoryId::Footer.header_index();
    let text = format!("Page {} of {}", chars::FIELD_PAGE, chars::FIELD_PAGES);
    doc.headers[header] = quill_core::text::from_plain_text(&text).main;
    let text = format!(
        "{} pages, printed {}",
        chars::FIELD_PAGES,
        chars::FIELD_DATE
    );
    doc.headers[footer] = quill_core::text::from_plain_text(&text).main;
}

/// A paper in `style`: a paragraph per citation, a footnote on every other
/// one holding a citation of its own and, on two, a picture.
fn paper(style: BibStyle) -> Document {
    let body: Vec<String> = (0..CITES.len())
        .map(|i| {
            format!(
                "Paragraph {i}: the reader's eye moves along the line and the citation follows this sentence. \
                 It goes on for a while so the paragraph wraps across several lines of the page."
            )
        })
        .collect();
    let mut doc = quill_core::text::from_plain_text(&body.join("\n"));
    doc.props.citation_style = style;
    doc.import_sources(sources());
    for (i, &c) in CITES.iter().enumerate() {
        let end = doc.main.paras[i].text.find(" follows").unwrap();
        cite(&mut doc, Position::new(i, end), c);
        if i % 2 == 0 {
            let at = Position::new(i, doc.main.paras[i].len());
            let chp = doc.main.paras[i].chp_at(0);
            let id = doc.insert_note(at, chp, (i == 4).then(|| "*".to_string()));
            doc.reconcile_notes();
            let start = doc.note_text_start(id).unwrap();
            doc.insert_text(StoryId::Notes, start, "As argued elsewhere ", chp);
            if i % 4 == 2 {
                let start = doc.note_text_start(id).unwrap();
                doc.insert_picture(StoryId::Notes, start, picture(i as u32), chp);
            }
        }
    }
    page_fields(&mut doc);
    let last = doc.main.paras.len() - 1;
    let end = Position::new(last, doc.main.paras[last].len());
    let chp = doc.main.paras[last].chp_at(0);
    doc.insert_plain(StoryId::Main, end, "\n", chp);
    doc.make_bibliography(BibliographyOptions::default());
    doc
}

/// Everything in the main text.
fn whole(doc: &Document) -> quill_core::document::Fragment {
    let last = doc.main.paras.len() - 1;
    doc.copy(
        StoryId::Main,
        Position::new(0, 0),
        Position::new(last, doc.main.paras[last].len()),
    )
}

/// A new document holding `text`, with the paper's styles and fonts, as
/// the app's paste maps them in before inserting.
fn target(paper: &Document, text: &str) -> Document {
    let mut doc = quill_core::text::from_plain_text(text);
    doc.styles = paper.styles.clone();
    doc.fonts = paper.fonts.clone();
    doc
}

/// A document with its own "knuth1984" (another work) and a citation of it,
/// with the paper pasted in twice; and the paper pasted into a header and
/// into a footnote, where citations become their text.
fn pasted(paper: &Document) -> Vec<(String, Document)> {
    let frag = whole(paper);
    let mut clash = target(paper, "Before the paste.\nAfter the paste.");
    let mut other =
        quill_core::sources::Source::new("knuth1984", quill_core::sources::SourceKind::Book);
    other.title = "A different book under the same tag".into();
    other.year = "1990".into();
    other.authors = vec![quill_core::sources::Name::person("Knuth", "Another")];
    clash.add_source(other).unwrap();
    cite(
        &mut clash,
        Position::new(0, 6),
        (&["knuth1984"], "", "", ""),
    );
    for _ in 0..2 {
        clash.begin("Paste", Selection::default());
        clash.insert_fragment(StoryId::Main, Position::new(1, 0), &frag);
        clash.commit(Selection::default());
    }

    let mut header = target(paper, "Body text.");
    page_fields(&mut header);
    header.begin("Paste", Selection::default());
    header.insert_fragment(StoryId::Header, Position::new(0, 0), &frag);
    header.commit(Selection::default());

    let mut note = target(paper, "Body with a note.");
    let chp = note.main.paras[0].chp_at(0);
    let id = note.insert_note(Position::new(0, 4), chp, None);
    note.reconcile_notes();
    let start = note.note_text_start(id).unwrap();
    note.begin("Paste", Selection::default());
    note.insert_fragment(StoryId::Notes, start, &frag);
    note.commit(Selection::default());
    vec![
        ("pasted-tag-clash".into(), clash),
        ("pasted-into-header".into(), header),
        ("pasted-into-footnote".into(), note),
    ]
}

/// `count` short lists, each restarted, at mixed levels and kinds; and the
/// same with most of them deleted again, so saving prunes the unused lists.
fn lists(count: usize) -> Vec<(String, Document)> {
    let lines: Vec<String> = (0..count * 3).map(|i| format!("Item {i}")).collect();
    let mut doc = quill_core::text::from_plain_text(&lines.join("\n"));
    let last = doc.main.paras.len() - 1;
    doc.toggle_list(StoryId::Main, 0, last, false);
    for list in 0..count {
        let first = list * 3;
        if list % 3 == 1 {
            doc.change_list_level(StoryId::Main, first + 1, first + 2, true);
        }
        if list % 5 == 4 {
            doc.toggle_list(StoryId::Main, first, first + 2, true);
        }
        if list > 0 {
            doc.restart_numbering(StoryId::Main, first, Some((list % 7) as i32));
        }
    }
    let mut pruned = doc.clone();
    let keep = 6.min(pruned.main.paras.len() - 1);
    let last = pruned.main.paras.len() - 1;
    let end = Position::new(last, pruned.main.paras[last].len());
    pruned.delete(StoryId::Main, Position::new(keep, 0), end);
    vec![
        (format!("lists-{count}"), doc),
        (format!("lists-{count}-mostly-deleted"), pruned),
    ]
}

/// Columns broken by hand on a two-column page, with page fields.
fn columns() -> Document {
    let text: Vec<String> = (0..12)
        .map(|i| {
            let end = if i % 3 == 2 {
                chars::COLUMN_BREAK.to_string()
            } else {
                String::new()
            };
            format!("Column paragraph {i} ends here.{end}")
        })
        .collect();
    let mut doc = quill_core::text::from_plain_text(&text.join("\n"));
    doc.section.columns = 2;
    page_fields(&mut doc);
    doc
}

fn save_all(out: &Path, stem: &str, doc: &mut Document) -> usize {
    doc.keep_in_bounds();
    doc.forget_history();
    let mut made = 0;
    for ext in ["qwp", "docx", "rtf", "odt", "htm", "md"] {
        let target = out.join(format!("{stem}.{ext}"));
        let format = Format::from_path(&target).expect("known extension");
        match quill_formats::save(doc, &target, format) {
            Ok(()) => made += 1,
            Err(error) => println!("{stem}.{ext}: {error}"),
        }
    }
    made
}

fn main() {
    let root = std::env::args().nth(1).expect("an output folder");
    let out = Path::new(&root).join("quill");
    let refs = Path::new(&root).join("refs");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::create_dir_all(&refs).unwrap();

    std::fs::write(refs.join("sources.bib"), BIB).unwrap();
    std::fs::write(refs.join("sources.ris"), RIS).unwrap();
    std::fs::write(
        refs.join("sources-written.bib"),
        quill_formats::bibtex::write(&sources()),
    )
    .unwrap();
    // Each @string doubles the one before: the import must stay bounded.
    let mut bomb = String::from("@string{a0 = \"xxxxxxxxxxxxxxxx\"}\n");
    for i in 1..40 {
        bomb += &format!("@string{{a{i} = a{p} # a{p}}}\n", p = i - 1);
    }
    bomb += "@misc{bomb, title = a39}\n";
    std::fs::write(refs.join("macro-doubling.bib"), bomb).unwrap();

    let mut docs: Vec<(String, Document)> = Vec::new();
    for style in BibStyle::ALL {
        docs.push((format!("citations-{style:?}").to_lowercase(), paper(style)));
    }
    let apa = docs[0].1.clone();
    docs.extend(pasted(&apa));
    docs.extend(lists(40));
    docs.extend(lists(400));
    docs.push(("columns-page-fields".into(), columns()));

    let mut made = 0;
    for (stem, mut doc) in docs {
        made += save_all(&out, &stem, &mut doc);
    }
    println!("{made} files in {}", out.display());
}
