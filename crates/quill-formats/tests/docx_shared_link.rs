//! Another address for one of several links that share a relationship.

#[allow(dead_code)]
#[path = "support/shared_links.rs"]
mod links;
use links::fixture;
use quill_core::{Document, Position, Selection, StoryId, link};
use quill_formats::{
    docx::{self, patch::patched, source::DocxSource},
    zip,
};
use std::collections::BTreeMap;

const MAIN: &str = "word/document.xml";
const REL: &str = "word/_rels/document.xml.rels";
const OLD: &str = "https://example.org/old";
const NEW: &str = "https://example.org/new?a=1&b=2";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
fn parts(b: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let a = zip::Archive::open(b).unwrap();
    a.names()
        .map(|n| (n.into(), a.read(n).unwrap().unwrap()))
        .collect()
}
fn open() -> (DocxSource, Document) {
    let h = r#"<w:hyperlink r:id="shared"><w:r><w:t>Same</w:t></w:r></w:hyperlink>"#;
    let b = fixture::package(&format!(
        r#"<w:p xmlns:r="{R}">{h}<w:r><w:t>/</w:t></w:r>{h}</w:p>"#
    ));
    let mut z = zip::Writer::new(0);
    for (n, mut data) in parts(&b) {
        if n == REL {
            let row = format!(
                r#"<Relationship Id="shared" Type="{R}/hyperlink" Target="{OLD}" TargetMode="External"/>"#
            );
            data = String::from_utf8(data)
                .unwrap()
                .replace("</Relationships>", &format!("{row}</Relationships>"))
                .into_bytes();
        }
        z.add(&n, &data);
    }
    let bytes = z.finish();
    let mut d = docx::read(&bytes).unwrap();
    d.keep_in_bounds();
    let s = DocxSource::new(bytes);
    s.identify(&mut d);
    assert_eq!(urls(&d), [OLD, OLD]);
    (s, d)
}
fn urls(d: &Document) -> [String; 2] {
    let p = &d.main.paras[0];
    assert_eq!(p.text, "Same/Same");
    [0, 5].map(|at| link::get(p.chp_of_char(at).link).unwrap().url.clone())
}
fn change(d: &mut Document, at: usize, len: usize) {
    let a = Position::new(0, at);
    let b = Position::new(0, at + len);
    let id = link::intern(link::Link::new(NEW));
    d.begin("Retarget", Selection::new(a, b));
    d.format_chars(StoryId::Main, a, b, |look| look.link = id);
    d.commit(Selection::caret(b));
}
#[test]
fn partial_shared_link_is_refused() {
    let (s, mut d) = open();
    change(&mut d, 1, 2);
    assert!(patched(&s, &d, 0).is_err());
}
#[test]
fn shared_link_undo_before_save() {
    let (s, mut d) = open();
    change(&mut d, 0, 4);
    d.undo().unwrap();
    assert_eq!(patched(&s, &d, 0).unwrap(), s.bytes());
}
#[test]
fn shared_link_retargets_only_the_chosen_occurrence() {
    for n in 0..2 {
        let (s, mut d) = open();
        change(&mut d, n * 5, 4);
        let mut want = [OLD, OLD];
        want[n] = NEW;
        assert_eq!(urls(&d), want);
        let out = patched(&s, &d, 0).unwrap().into_owned();
        let after = docx::read(&out).unwrap();
        assert_eq!(urls(&after), want);
        assert_eq!(after.main, d.main);
        let mut old = parts(s.bytes());
        let mut new = parts(&out);
        for name in [MAIN, REL] {
            assert_ne!(old.remove(name), new.remove(name));
        }
        assert_eq!(old, new);
        let current = s.edited(out, &d);
        d.mark_saved();
        d.undo().unwrap();
        let undone = patched(&current, &d, 0).unwrap();
        assert_eq!(parts(&undone), parts(s.bytes()));
    }
}

/// `link` between two others that are just like it but for `props`, with
/// these relationships more, is given another address: whether that is saved.
fn try_link(link: &str, rows: &str, url: &str) -> Result<(Vec<u8>, Vec<u8>), String> {
    let plain = r#"<w:hyperlink r:id="shared"><w:r><w:t>Same</w:t></w:r></w:hyperlink>"#;
    let slash = "<w:r><w:t>/</w:t></w:r>";
    let rows = links::row("shared", OLD) + rows;
    let file = links::package(&format!("{plain}{slash}{link}{slash}{plain}"), &rows);
    let (source, mut doc) = links::open(file.clone());
    assert_eq!(doc.main.paras[0].text, "Same/Same/Same");
    links::relink(&mut doc, (5, 9), url);
    let saved = patched(&source, &doc, 0).map_err(|why| format!("{why:?}"))?;
    let saved = saved.into_owned();
    let back = links::open(saved.clone()).1;
    let is = links::urls(&back, &[0, 5, 10]);
    assert_eq!(is, [OLD, url, OLD]);
    // Undo past the save gives the very parts there were, and Redo the others.
    let edited = source.edited(saved.clone(), &doc);
    doc.undo().unwrap();
    let undone = patched(&edited, &doc, 0).unwrap().into_owned();
    assert_eq!(links::parts(&undone), links::parts(&file));
    let edited = edited.edited(undone, &doc);
    doc.redo().unwrap();
    let redone = patched(&edited, &doc, 0).unwrap();
    assert_eq!(links::parts(&redone), links::parts(&saved));
    Ok((file, saved))
}

const WORDS: &str = "<w:r><w:t>Same</w:t></w:r>";

/// Only the id of its relationship changes in the link, and that is one no
/// other thing has, also what the file only names.
#[test]
fn a_link_gets_a_relationship_of_its_own() {
    let taken = links::row("rIdLink1", NEW_ESCAPED) + &links::row("rIdLink2", OLD);
    let plain = format!(r#"<w:hyperlink r:id="shared">{WORDS}</w:hyperlink>"#);
    // From an address that is not secure, and to one.
    let insecure = links::row("plain", "http://example.org/old");
    let from = plain.replace("shared", "plain");
    assert!(try_link(&from, &insecure, NEW).is_ok());
    assert!(try_link(&from, &insecure, "http://example.org/new").is_ok());
    assert!(try_link(&plain, "", "http://example.org/new").is_ok());
    for (link, rows, id) in [
        (plain.clone(), "", "rIdLink1"),
        (plain.clone(), &*taken, "rIdLink3"),
        // The same address by another relationship, which stays.
        (
            format!(r#"<w:hyperlink r:id="rIdLink2">{WORDS}</w:hyperlink>"#),
            &*taken,
            "rIdLink3",
        ),
        // One that is named and not there.
        (
            format!(r#"{plain}<w:hyperlink w:anchor="x" r:id="rIdLink1"/>"#),
            "",
            "rIdLink2",
        ),
        // What else the link says stays, and how its words look.
        (
            concat!(
                r#"<w:hyperlink w:tooltip="a &gt; > 'shared'" xmlns:q="http://schemas.openxmlformats.org/officeDocument/2006/relationships" "#,
                r#"w:history="1" q:id = 'shared' w:tgtFrame="_blank"><w:r w:rsidR="00B2"><w:rPr><w:b/></w:rPr>"#,
                r#"<w:t>Sa</w:t></w:r><w:proofErr w:type="spellStart"/><w:r><w:t>me</w:t></w:r></w:hyperlink>"#
            )
            .replace("'shared'\"", "shared\"")
            .replace("q:id = 'shared'", r#"q:id = "shared""#),
            "",
            "rIdLink1",
        ),
    ] {
        let (file, saved) = try_link(&link, rows, NEW).unwrap();
        assert_eq!(links::assert_one_relinked(&file, &saved), id, "{link}");
        let row = &links::parts(&saved)[REL];
        assert!(row.contains(&links::row(id, NEW_ESCAPED)), "{row}");
    }
}

const NEW_ESCAPED: &str = "https://example.org/new?a=1&amp;b=2";

/// A link that is not surely one whole link to a web page is left alone.
#[test]
fn a_link_that_may_be_more_is_refused() {
    let link = |more: &str, inner: &str| {
        format!(r#"<w:hyperlink r:id="shared"{more}>{inner}</w:hyperlink>"#)
    };
    let mark = r#"<w:bookmarkStart w:id="1" w:name="b"/><w:bookmarkEnd w:id="1"/>"#;
    let field = r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> HYPERLINK "https://example.org/old" </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>Same</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#;
    let plain = link("", WORDS);
    let other = |row: &str| row.replace("shared", "other");
    let own = |id: &str| plain.replace("shared", id);
    let internal = links::row("other", OLD).replace(r#" TargetMode="External""#, "");
    for (name, xml, rows) in [
        (
            "a place in the page",
            link(r#" w:anchor="x""#, WORDS),
            String::new(),
        ),
        (
            "a place in the file",
            link(r#" w:docLocation="x""#, WORDS),
            String::new(),
        ),
        (
            "two links beside each other",
            link("", "<w:r><w:t>Sa</w:t></w:r>") + &link("", "<w:r><w:t>me</w:t></w:r>"),
            String::new(),
        ),
        (
            "a bookmark in it",
            link(
                "",
                &format!("<w:r><w:t>Sa</w:t></w:r>{mark}<w:r><w:t>me</w:t></w:r>"),
            ),
            String::new(),
        ),
        ("a field", field.to_string(), String::new()),
        (
            "a control in it",
            link(
                "",
                &format!("<w:sdt><w:sdtContent>{WORDS}</w:sdtContent></w:sdt>"),
            ),
            String::new(),
        ),
        (
            "a tracked insertion",
            format!(r#"<w:ins w:id="9" w:author="A">{plain}</w:ins>"#),
            String::new(),
        ),
        ("a page of the package", own("other"), internal),
        (
            "mail",
            own("other"),
            other(&links::row("shared", "mailto:a@example.org")),
        ),
    ] {
        assert!(try_link(&xml, &rows, NEW).is_err(), "{name}");
    }
    assert!(try_link(&own("gone"), "", NEW).is_err(), "no relationship");
    for url in [
        "",
        "example.org",
        "ftp://example.org",
        "https://a b",
        "file:///a",
    ] {
        assert!(try_link(&plain, "", url).is_err(), "{url}");
    }
    assert!(try_link(&plain, "", NEW).is_ok());
}

/// Nothing else may be different, also what does not show.
#[test]
fn a_link_with_another_edit_is_refused() {
    type Edit = fn(&mut Document);
    let edits: [(&str, Edit); 8] = [
        ("both links", |doc| change(doc, 5, 4)),
        ("a letter more", |doc| {
            let look = doc.main.paras[0].chp_at(4);
            doc.insert_text(StoryId::Main, Position::new(0, 4), "!", look);
        }),
        ("words typed again", |doc| {
            let look = doc.main.paras[0].chp_of_char(4);
            doc.delete(StoryId::Main, Position::new(0, 4), Position::new(0, 5));
            doc.insert_text(StoryId::Main, Position::new(0, 4), "/", look);
        }),
        ("bold", |doc| {
            let (a, b) = (Position::new(0, 0), Position::new(0, 4));
            doc.format_chars(StoryId::Main, a, b, |look| look.bold = true);
        }),
        ("a new window", |doc| {
            let (a, b) = (Position::new(0, 0), Position::new(0, 4));
            let mut link = link::Link::new(NEW);
            link.new_window = true;
            let id = link::intern(link);
            doc.format_chars(StoryId::Main, a, b, |look| look.link = id);
        }),
        ("tracked", |doc| doc.props.track_changes = true),
        ("letters not known", |doc| {
            doc.main.paras[0].identity = Default::default();
        }),
        ("the title", |doc| doc.summary.title = "New".into()),
    ];
    for (name, edit) in edits {
        let (source, mut doc) = open();
        change(&mut doc, 0, 4);
        assert!(patched(&source, &doc, 0).is_ok());
        edit(&mut doc);
        assert!(patched(&source, &doc, 0).is_err(), "{name}");
    }
    // A signed file.
    let (source, mut doc) = open();
    let mut signed = zip::Writer::new(0);
    for (name, data) in parts(source.bytes()) {
        signed.add(&name, &data);
    }
    signed.add("_xmlsignatures/sig1.xml", b"<a/>");
    let source = DocxSource::new(signed.finish());
    source.identify(&mut doc);
    change(&mut doc, 0, 4);
    assert!(patched(&source, &doc, 0).is_err());
}

/// Two links that share a relationship, and then a paragraph of its own.
fn open_with_a_paragraph() -> (DocxSource, Document) {
    let link = format!(r#"<w:hyperlink r:id="shared">{WORDS}</w:hyperlink>"#);
    let slash = "<w:r><w:t>/</w:t></w:r>";
    let next = "</w:p><w:p><w:r><w:t>Apart</w:t></w:r>";
    let inside = format!("{link}{slash}{link}{next}");
    links::open(links::package(&inside, &links::row("shared", OLD)))
}

fn type_at(doc: &mut Document, para: usize, at: usize) {
    let place = Position::new(para, at);
    let look = doc.main.paras[para].chp_of_char(at);
    doc.begin("Typing", Selection::caret(place));
    doc.insert_text(StoryId::Main, place, "!", look);
    doc.commit(Selection::caret(place));
}

/// Undo past the save that gave a link another address, and then typing, is
/// saved as that typing in the file there was before.
#[test]
fn typing_after_undo_past_a_saved_link_is_saved() {
    for n in 0..2 {
        // Apart from the links, beside one, and in one.
        for (para, at, was, is) in [
            (1, 5, "<w:t>Apart<", "<w:t>Apart!<"),
            (0, 4, "<w:t>/<", "<w:t>!/<"),
            (0, 2, "<w:t>Same<", "<w:t>Sa!me<"),
        ] {
            let (source, mut doc) = open_with_a_paragraph();
            let original = links::parts(source.bytes());
            change(&mut doc, n * 5, 4);
            let saved = patched(&source, &doc, 0).unwrap().into_owned();
            let edited = source.edited(saved, &doc);
            doc.undo().unwrap();

            // The control: the file there was is made again, and then typed in.
            let undone = patched(&edited, &doc, 0).unwrap().into_owned();
            assert_eq!(links::parts(&undone), original);
            let again = edited.edited(undone, &doc);
            type_at(&mut doc, para, at);
            let control = patched(&again, &doc, 0).unwrap().into_owned();
            let mut expected = original.clone();
            let main = original[MAIN].replacen(was, is, 1);
            expected.insert(MAIN.into(), main);
            assert_eq!(links::parts(&control), expected);

            // The same without that file in between.
            let direct = patched(&edited, &doc, 0).unwrap().into_owned();
            assert_eq!(links::parts(&direct), expected);
            let back = links::open(direct.clone()).1;
            assert_eq!(back.main, doc.main);
            assert_eq!(links::urls(&back, &[0, 6]), [OLD, OLD]);

            // And Undo of the typing past that save.
            let typed = edited.edited(direct, &doc);
            doc.undo().unwrap();
            let undone = patched(&typed, &doc, 0).unwrap();
            assert_eq!(links::parts(&undone), original);
        }
    }
}

/// More than typing after such an Undo is not the file there was with typing.
/// It is refused, or the text is right and only the relationship is left.
#[test]
fn more_than_typing_after_undo_past_a_saved_link_is_not_taken_for_it() {
    let bold = |doc: &mut Document, para: usize| {
        let (a, b) = (Position::new(para, 0), Position::new(para, 4));
        doc.format_chars(StoryId::Main, a, b, |look| look.bold = true);
    };
    let edited = |more: bool| {
        let (source, mut doc) = open_with_a_paragraph();
        change(&mut doc, 0, 4);
        let saved = patched(&source, &doc, 0).unwrap().into_owned();
        let mut edited = source.edited(saved, &doc);
        if more {
            // Another save after that one: only the last can be gone back past.
            type_at(&mut doc, 1, 0);
            let saved = patched(&edited, &doc, 0).unwrap().into_owned();
            edited = edited.edited(saved, &doc);
            doc.undo().unwrap();
        }
        doc.undo().unwrap();
        (edited, doc)
    };
    let (source, mut doc) = edited(false);
    bold(&mut doc, 0);
    assert!(patched(&source, &doc, 0).is_err(), "bold");
    let (source, mut doc) = edited(false);
    type_at(&mut doc, 0, 4);
    doc.props.track_changes = true;
    assert!(patched(&source, &doc, 0).is_err(), "tracked");
    let (source, mut doc) = edited(true);
    type_at(&mut doc, 0, 4);
    assert!(patched(&source, &doc, 0).is_err(), "two saves");

    let (source, mut doc) = edited(false);
    type_at(&mut doc, 1, 5);
    bold(&mut doc, 1);
    assert!(patched(&source, &doc, 0).is_err(), "bold apart");

    // The relationship from two saves ago stays, and nothing goes there.
    let (source, mut doc) = edited(true);
    type_at(&mut doc, 1, 5);
    let saved = patched(&source, &doc, 0).unwrap().into_owned();
    let back = links::open(saved.clone()).1;
    assert_eq!(back.main, doc.main);
    assert_eq!(links::urls(&back, &[0, 5]), [OLD, OLD]);
    let saved = links::parts(&saved);
    assert_eq!(saved[MAIN].matches(r#"r:id="shared""#).count(), 2);
    assert_eq!(saved[REL], links::parts(source.bytes())[REL]);
}

/// What the fuzz target for links runs, from numbers that are the same each
/// time.
#[test]
fn replay_shared_links() {
    let (mut state, mut saved, mut together) = (0x3c6e_f372_u32, 0, 0);
    for _ in 0..60 {
        let mut byte = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 11) as u8
        };
        let program: Vec<u8> = (0..20).map(|_| byte()).collect();
        println!("{program:?}");
        let saves = links::program(&program);
        saved += saves.all;
        together += saves.together;
    }
    // The first new id, or the one after those taken, is named and spelled
    // in some way.
    for (taken, named) in [(0, 1), (0, 2), (1, 2), (2, 3), (3, 1), (3, 4)] {
        for quote in 0..2 {
            for how in [0x15, 0x95, 0xff] {
                let first = 1 + 6 * taken + 24 * (named - 1) + 120 * quote;
                // Both links in turn, with Undo past the first save, and
                // then past the second with typing.
                let steps = [1, 3, 5, 3, 6, 3, 12, 3, 5, 8, 3, 7];
                let program = [&[first, how, 0][..], &steps].concat();
                println!("{program:?}");
                assert!(links::program(&program).all >= 5);
            }
        }
    }
    // Undo past several saves, the last of a link alone and one before it of
    // typing, is still each file as it was.
    links::program(&[
        150, 5, 1, 3, 5, 8, 3, 112, 134, 32, 120, 130, 145, 68, 120, 190, 232,
    ]);
    links::program(&[
        199, 0, 20, 1, 3, 5, 8, 3, 159, 196, 243, 204, 230, 31, 75, 213, 185, 10,
    ]);
    links::program(&[
        36, 48, 1, 3, 5, 8, 1, 3, 5, 8, 3, 140, 3, 8, 59, 245, 181, 100,
    ]);
    links::program(&[
        193, 48, 20, 1, 3, 5, 8, 3, 245, 202, 248, 76, 207, 244, 31, 203, 22, 103,
    ]);
    // Either link and typing in one save, in either order, over and over, with
    // Undo of one or both between.
    for steps in [
        [1, 8, 3, 28, 12, 3, 5, 3, 8, 21, 3, 5, 5, 3],
        [8, 11, 7, 8, 1, 3, 5, 5, 3, 8, 12, 3, 8, 3],
    ] {
        let saves = links::program(&[&[1, 0, 1][..], &steps].concat());
        assert!(saves.together >= 3, "{saves:?}");
    }
    // Undo of the link alone after such a save, and then with more typing.
    for n in [0, 10] {
        for steps in [
            vec![8, 1 + n, 3, 5, 3, 7, 8, 21 + n, 3, 5, 3],
            vec![8, 1 + n, 3, 5, 8, 3, 7, 8, 21 + n, 3, 5, 8, 8, 3],
        ] {
            let saves = links::program(&[vec![1, 0, 1], steps].concat());
            assert_eq!(saves.back, 2, "{saves:?}");
        }
    }
    assert!(saved > 30 && together > 5, "{saved} {together}");
}

/// An id that something names and no relationship has is not taken, however it
/// is spelled: that would then go to the new address.
#[test]
fn review_encoded_relationship_reference_stays_unbound() {
    let empty = |id: &str| format!(r#"<w:hyperlink w:anchor="x" r:id="{id}"/>"#);
    for named in [
        empty("rIdLink&#49;"),
        empty("rIdLink&#x31;"),
        empty("&#114;IdLink1"),
        empty("r&#73;dL&#x69;nk&#0049;"),
        format!(r#"<w:hyperlink xmlns:q="{R}" w:anchor="x" q:id = 'rIdLin&#x6B;1'/>"#),
        // Not a link, and nothing that Quill shows.
        format!(r#"<w:bookmarkEnd w:id="7" xmlns:q="{R}" q:embed='rIdLink&#49;'/>"#),
    ] {
        let start = r#"<w:bookmarkStart w:id="7" w:name="b"/>"#;
        let link = format!(r#"{start}<w:hyperlink r:id="shared">{WORDS}</w:hyperlink>{named}"#);
        let (file, saved) = try_link(&link, "", NEW).unwrap();
        let id = links::assert_one_relinked(&file, &saved);
        assert_eq!(id, "rIdLink2", "{named}");
        let saved = links::parts(&saved);
        assert!(saved[MAIN].contains(&named));
        assert!(!saved[REL].contains(r#""rIdLink1""#), "{named}");
    }
}

/// Many ids that are taken, in one way or the other, are passed over.
#[test]
fn a_new_id_comes_after_many_that_are_taken() {
    let mut link = format!(r#"<w:hyperlink r:id="shared">{WORDS}</w:hyperlink>"#);
    let mut rows = String::new();
    for k in 1..=2_000 {
        if k % 2 == 0 {
            rows += &links::row(&format!("rIdLink{k}"), OLD);
        } else {
            link += &format!(r#"<w:hyperlink w:anchor="x" r:id="rIdLin&#107;{k}"/>"#);
        }
    }
    let (file, saved) = try_link(&link, &rows, NEW).unwrap();
    assert_eq!(links::assert_one_relinked(&file, &saved), "rIdLink2001");
}

/// A port that there cannot be is refused in the new address, and the old one
/// is not taken for a web page with it.
#[test]
fn review_invalid_port_is_refused() {
    let plain = format!(r#"<w:hyperlink r:id="shared">{WORDS}</w:hyperlink>"#);
    let from = plain.replace("shared", "port");
    for (url, is_good) in [
        ("https://example.org:8443/p:q?k=x:y", true),
        ("HtTp://example.org:80/", true),
        ("https://example.org:notaport/path", false),
        ("http://example.org:65536/", false),
    ] {
        assert_eq!(try_link(&plain, "", url).is_ok(), is_good, "to {url}");
        let old = links::row("port", url);
        assert_eq!(try_link(&from, &old, NEW).is_ok(), is_good, "from {url}");
    }
}

/// The same link is given one address after another, with a save of each.
#[test]
fn review_shared_link_survives_repeated_retargeting() {
    let (s, mut d) = open();
    change(&mut d, 0, 4);
    let saved = patched(&s, &d, 0).unwrap().into_owned();
    let s = s.edited(saved.clone(), &d);
    d.mark_saved();
    let url = "https://example.org/third";
    links::relink(&mut d, (0, 4), url);
    let next = patched(&s, &d, 0).unwrap().into_owned();
    assert_eq!(
        links::urls(&links::open(next.clone()).1, &[0, 5]),
        [url, OLD]
    );
    let s = s.edited(next, &d);
    d.undo().unwrap();
    assert_eq!(
        links::parts(&patched(&s, &d, 0).unwrap()),
        links::parts(&saved)
    );
}

fn review_combined(n: usize, typing_first: bool, split: bool) -> Vec<u8> {
    let (mut s, mut d) = open_with_a_paragraph();
    for typing in [typing_first, !typing_first] {
        if typing {
            type_at(&mut d, 1, 5)
        } else {
            change(&mut d, n * 5, 4)
        }
        if split && typing == typing_first {
            let b = patched(&s, &d, 0).unwrap().into_owned();
            s = s.edited(b, &d);
            d.mark_saved();
        }
    }
    let b = patched(&s, &d, 0).unwrap().into_owned();
    let back = links::open(b.clone()).1;
    let mut expected = [OLD, OLD];
    expected[n] = NEW;
    assert_eq!(urls(&back), expected);
    assert_eq!(back.main.paras[1].text, "Apart!");
    assert_eq!(back.main, d.main);
    b
}

#[test]
fn review_separate_saves_commute() {
    for n in 0..2 {
        let a = review_combined(n, false, true);
        let b = review_combined(n, true, true);
        assert_eq!(parts(&a), parts(&b));
    }
}

#[test]
fn review_retarget_and_type_in_one_save() {
    for n in 0..2 {
        let expected = review_combined(n, false, true);
        for typing_first in [false, true] {
            let actual = review_combined(n, typing_first, false);
            assert_eq!(parts(&actual), parts(&expected));
        }
    }
}

/// Links as in `open_with_a_paragraph`, and then `after`, which is paragraphs.
fn open_before(after: &str) -> (DocxSource, Document) {
    let link = format!(r#"<w:hyperlink r:id="shared">{WORDS}</w:hyperlink>"#);
    let slash = "<w:r><w:t>/</w:t></w:r>";
    let last = "<w:p><w:r><w:t>Last</w:t></w:r>";
    let inside = format!("{link}{slash}{link}</w:p>{after}{last}");
    links::open(links::package(&inside, &links::row("shared", OLD)))
}

/// Whatever is in the paragraph with the typing, one save gives what two do.
#[test]
fn a_link_and_typing_in_one_save_are_as_in_two() {
    let delete = |doc: &mut Document| {
        doc.delete(StoryId::Main, Position::new(1, 1), Position::new(1, 3));
    };
    let bold = |doc: &mut Document| {
        let mut look = doc.main.paras[1].chp_at(1);
        look.bold = true;
        doc.insert_text(StoryId::Main, Position::new(1, 1), "new", look);
    };
    let edits: [fn(&mut Document); 4] = [
        |doc| type_at(doc, 1, 0),
        |doc| type_at(doc, 1, 2),
        delete,
        bold,
    ];
    let r = format!(r#"xmlns:r="{R}""#);
    for after in [
        "<w:p><w:r><w:t>Apart</w:t></w:r></w:p>".to_string(),
        // Formatted, and with what Quill does not show.
        r#"<w:p w:rsidR="00A1"><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:i/></w:rPr><w:t>Ap</w:t></w:r><w:bookmarkStart w:id="1" w:name="b"/><w:r><w:t>art &amp; more</w:t></w:r><w:bookmarkEnd w:id="1"/></w:p>"#.into(),
        // A link that is just like the others, and one that names an id.
        format!(r#"<w:p {r}><w:hyperlink r:id="shared">{WORDS}</w:hyperlink><w:r><w:t>more</w:t></w:r><w:hyperlink w:anchor="x" r:id="rIdLink&#49;"/></w:p>"#),
        "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"5000\"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w=\"5000\" w:type=\"dxa\"/></w:tcPr><w:p><w:r><w:t>In a cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl>".into(),
    ] {
        for edit in edits {
            for n in 0..2 {
                let (source, mut doc) = open_before(&after);
                change(&mut doc, n * 5, 4);
                let first = patched(&source, &doc, 0).unwrap().into_owned();
                let first = source.edited(first, &doc);
                edit(&mut doc);
                let two = patched(&first, &doc, 0).unwrap().into_owned();
                let one = patched(&source, &doc, 0).unwrap().into_owned();
                assert_eq!(links::parts(&one), links::parts(&two), "{after}");
                assert_eq!(links::open(one).1.main, doc.main);
            }
        }
    }
}

/// More than one link and typing in one other paragraph is refused.
#[test]
fn a_link_and_more_than_typing_apart_is_refused() {
    type Edit = fn(&mut Document);
    let after = "<w:p><w:r><w:t>Apart</w:t></w:r></w:p><w:p><w:r><w:t>More</w:t></w:r></w:p>";
    let edits: [(&str, Edit); 14] = [
        ("both links", |doc| change(doc, 5, 4)),
        ("beside the link", |doc| type_at(doc, 0, 4)),
        ("in two paragraphs", |doc| type_at(doc, 2, 1)),
        ("a paragraph split", |doc| {
            doc.split_paragraph(StoryId::Main, Position::new(2, 2));
        }),
        ("paragraphs joined", |doc| {
            doc.delete(StoryId::Main, Position::new(1, 6), Position::new(2, 0));
        }),
        ("words that are a link", |doc| {
            let look = doc.main.paras[0].chp_of_char(6);
            doc.insert_text(StoryId::Main, Position::new(1, 1), "Same", look);
        }),
        ("another look", |doc| {
            let (a, b) = (Position::new(1, 0), Position::new(1, 3));
            doc.format_chars(StoryId::Main, a, b, |look| look.bold = true);
        }),
        ("another look apart", |doc| {
            let (a, b) = (Position::new(2, 0), Position::new(2, 3));
            doc.format_chars(StoryId::Main, a, b, |look| look.bold = true);
        }),
        ("centered", |doc| {
            doc.main.paras[1].pap.align = quill_core::props::Align::Center;
        }),
        ("letters not known", |doc| {
            doc.main.paras[1].identity = Default::default();
        }),
        ("the words of the link typed again", |doc| {
            let look = doc.main.paras[0].chp_of_char(0);
            doc.delete(StoryId::Main, Position::new(0, 1), Position::new(0, 2));
            doc.insert_text(StoryId::Main, Position::new(0, 1), "a", look);
        }),
        ("a new window", |doc| {
            let (a, b) = (Position::new(0, 0), Position::new(0, 4));
            let mut link = link::Link::new(NEW);
            link.new_window = true;
            let id = link::intern(link);
            doc.format_chars(StoryId::Main, a, b, |look| look.link = id);
        }),
        ("tracked", |doc| doc.props.track_changes = true),
        ("a bad address", |doc| {
            links::relink(doc, (0, 4), "https://example.org:x/");
        }),
    ];
    for (name, edit) in edits {
        let (source, mut doc) = open_before(after);
        change(&mut doc, 0, 4);
        type_at(&mut doc, 1, 2);
        assert!(patched(&source, &doc, 0).is_ok());
        edit(&mut doc);
        assert!(patched(&source, &doc, 0).is_err(), "{name}");
    }
    let (source, mut doc) = open_before(after);
    let mut signed = zip::Writer::new(0);
    for (name, data) in parts(source.bytes()) {
        signed.add(&name, &data);
    }
    signed.add("_xmlsignatures/sig1.xml", b"<a/>");
    let source = DocxSource::new(signed.finish());
    source.identify(&mut doc);
    change(&mut doc, 0, 4);
    type_at(&mut doc, 1, 2);
    assert!(patched(&source, &doc, 0).is_err(), "signed");
}

/// Undo of one of the two, past the save with both, keeps the other. Undo of both
/// gives the parts there were.
#[test]
fn a_link_and_typing_saved_together_are_undone_apart() {
    for typing_first in [false, true] {
        let (source, mut doc) = open_with_a_paragraph();
        let original = links::parts(source.bytes());
        for typing in [typing_first, !typing_first] {
            match typing {
                true => type_at(&mut doc, 1, 5),
                false => change(&mut doc, 0, 4),
            }
        }
        let both = patched(&source, &doc, 0).unwrap().into_owned();
        let saved = source.edited(both.clone(), &doc);
        doc.undo().unwrap();
        let one = patched(&saved, &doc, 0).unwrap().into_owned();
        let back = links::open(one.clone()).1;
        assert_eq!(back.main, doc.main);
        let (one, both) = (links::parts(&one), links::parts(&both));
        // The relationship of the link goes if that was undone, and only then.
        assert_eq!(one[REL], [&both, &original][usize::from(typing_first)][REL]);
        let (main, urls) = match typing_first {
            true => (original[MAIN].replace("Apart<", "Apart!<"), [OLD, OLD]),
            false => (both[MAIN].replace("Apart!<", "Apart<"), [NEW, OLD]),
        };
        assert_eq!(one[MAIN], main);
        assert_eq!(links::urls(&back, &[0, 5]), urls);

        doc.undo().unwrap();
        let none = patched(&saved, &doc, 0).unwrap().into_owned();
        assert_eq!(links::parts(&none), original);
        let saved = saved.edited(none, &doc);
        doc.redo().unwrap();
        doc.redo().unwrap();
        let again = patched(&saved, &doc, 0).unwrap();
        assert_eq!(links::parts(&again), both);
    }
}

fn review_save_step(s: &DocxSource, d: &mut Document) -> DocxSource {
    let bytes = patched(s, d, 0).unwrap().into_owned();
    let reopened = links::open(bytes.clone()).1;
    assert_eq!(reopened.main, d.main);
    assert_eq!(urls(&reopened), urls(d));
    let next = s.edited(bytes, d);
    d.mark_saved();
    next
}

fn review_partial(n: usize, typing_first: bool) -> (DocxSource, Document, Vec<u8>) {
    let (s, mut d) = open_with_a_paragraph();
    for typing in [typing_first, !typing_first] {
        if typing {
            type_at(&mut d, 1, 5)
        } else {
            change(&mut d, n * 5, 4)
        }
    }
    let both = review_save_step(&s, &mut d);
    d.undo().unwrap();
    let one = review_save_step(&both, &mut d);
    (one, d, both.bytes().to_vec())
}

#[test]
fn review_saved_undo_typing_keeps_link_only() {
    for n in 0..2 {
        let (one, _, _) = review_partial(n, false);
        let (s, mut d) = open_with_a_paragraph();
        change(&mut d, n * 5, 4);
        assert_eq!(
            parts(one.bytes()),
            parts(review_save_step(&s, &mut d).bytes())
        );
    }
}

#[test]
fn review_saved_undo_link_keeps_typing_only() {
    for n in 0..2 {
        let (one, _, _) = review_partial(n, true);
        let (s, mut d) = open_with_a_paragraph();
        type_at(&mut d, 1, 5);
        let control = review_save_step(&s, &mut d);
        assert_eq!(
            links::parts(one.bytes())[REL],
            links::parts(control.bytes())[REL]
        );
        assert_eq!(parts(one.bytes()), parts(control.bytes()));
    }
}

#[test]
fn review_saved_partial_then_redo() {
    for n in 0..2 {
        for first in [false, true] {
            let (one, mut d, both) = review_partial(n, first);
            d.redo().unwrap();
            let again = review_save_step(&one, &mut d);
            assert_eq!(links::parts(again.bytes())[REL], links::parts(&both)[REL]);
            assert_eq!(parts(again.bytes()), parts(&both));
        }
    }
}

#[test]
fn review_saved_partial_then_undo() {
    for n in 0..2 {
        for first in [false, true] {
            let (one, mut d, _) = review_partial(n, first);
            d.undo().unwrap();
            let original = review_save_step(&one, &mut d);
            assert_eq!(
                parts(original.bytes()),
                parts(open_with_a_paragraph().0.bytes())
            );
        }
    }
}

#[test]
fn review_saved_undo_link_then_more_typing() {
    for n in 0..2 {
        let (s, mut d) = open_with_a_paragraph();
        type_at(&mut d, 1, 5);
        change(&mut d, n * 5, 4);
        let both = review_save_step(&s, &mut d);
        d.undo().unwrap();
        type_at(&mut d, 1, 6);
        let actual = review_save_step(&both, &mut d);
        let (s, mut d) = open_with_a_paragraph();
        type_at(&mut d, 1, 5);
        type_at(&mut d, 1, 6);
        let control = review_save_step(&s, &mut d);
        assert_eq!(
            links::parts(actual.bytes())[REL],
            links::parts(control.bytes())[REL]
        );
        assert_eq!(parts(actual.bytes()), parts(control.bytes()));
    }
}

/// Undo of the link alone, past a save with typing, leaves what the file had: a
/// relationship that nothing used stays, though it goes where the link went. With
/// nothing to go by the text is right and the new relationship stays.
#[test]
fn undo_of_a_link_saved_with_typing_takes_only_its_own_relationship() {
    for n in 0..2 {
        let new = NEW.replace('&', "&amp;");
        let unused = links::row("rIdLink1", &new) + &links::row("other", &new);
        let rows = links::row("shared", OLD) + &unused;
        let link = format!(r#"<w:hyperlink r:id="shared">{WORDS}</w:hyperlink>"#);
        let slash = "<w:r><w:t>/</w:t></w:r>";
        let inside = format!("{link}{slash}{link}</w:p><w:p><w:r><w:t>Apart</w:t></w:r>");
        let (source, mut doc) = links::open(links::package(&inside, &rows));
        let before = links::parts(source.bytes());
        type_at(&mut doc, 1, 5);
        let control = patched(&source, &doc, 0).unwrap().into_owned();
        change(&mut doc, n * 5, 4);
        let saved = patched(&source, &doc, 0).unwrap().into_owned();
        assert!(links::parts(&saved)[REL].len() > before[REL].len());
        let edited = source.edited(saved.clone(), &doc);

        // The words of the link typed again are other words.
        let mut again = doc.clone();
        again.undo().unwrap();
        let look = again.main.paras[0].chp_of_char(n * 5 + 1);
        let (a, b) = (Position::new(0, n * 5 + 1), Position::new(0, n * 5 + 2));
        again.delete(StoryId::Main, a, b);
        again.insert_text(StoryId::Main, a, "a", look);
        if let Ok(bytes) = patched(&edited, &again, 0) {
            assert_eq!(links::open(bytes.to_vec()).1.main, again.main);
        }

        doc.undo().unwrap();
        let one = patched(&edited, &doc, 0).unwrap().into_owned();
        assert_eq!(links::parts(&one), links::parts(&control));
        assert_eq!(links::parts(&one)[REL], before[REL]);

        // Opened again there is nothing that says what the save did.
        let (source, mut back) = links::open(saved);
        links::relink(&mut back, (n * 5, n * 5 + 4), OLD);
        let one = patched(&source, &back, 0).unwrap().into_owned();
        assert!(links::parts(&one)[REL].len() > before[REL].len());
        assert_eq!(links::urls(&links::open(one).1, &[0, 5]), [OLD, OLD]);
    }
}
