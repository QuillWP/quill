//! The fields of a form that Quill keeps as fields: all of the text in one can be
//! new, or none of it left, and the save changes only that text in the file.

#[path = "support/controls.rs"]
#[allow(dead_code)]
mod support;

use quill_core::control::Refusal;
use quill_core::{Document, Position, Selection, StoryId};
use quill_formats::docx::patch::patched;
use quill_formats::docx::source::DocxSource;
use quill_formats::{Opening, load_as};
use support::{MAIN, Parts, control, fixture, parts};

const PLAIN: &str = r#"<w:alias w:val="Name"/><w:tag w:val="n"/><w:id w:val="5"/><w:text/>"#;

fn t(text: &str) -> String {
    format!("<w:r><w:t>{text}</w:t></w:r>")
}

fn p(inside: &str) -> String {
    format!("<w:p>{inside}</w:p>")
}

/// A form with the field `props` that has `content`, between two words.
fn form(props: &str, content: &str) -> Vec<u8> {
    let inside = t("Before") + &control(props, content) + &t("After");
    fixture::package(&(p(&inside) + &p(&t("Ada"))))
}

fn open(bytes: &[u8]) -> (DocxSource, Document) {
    let folder = tempfile();
    let path = folder.join("form.docx");
    std::fs::write(&path, bytes).unwrap();
    let opening = Opening {
        reads_fields: true,
        ..Opening::default()
    };
    let (mut doc, report) = load_as(&path, opening).unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
    let source = std::sync::Arc::into_inner(report.docx.unwrap()).unwrap();
    source.identify(&mut doc);
    (source, doc)
}

fn tempfile() -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let folder = std::env::temp_dir().join(format!("quill-fields-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn refusal(doc: &mut Document) -> Option<Refusal> {
    doc.take_refusal().map(|(why, _)| why)
}

/// What each field has in it, in order.
fn values(doc: &Document) -> Vec<String> {
    let paras = doc.main.paras.iter();
    let all = paras.flat_map(|p| {
        p.controls
            .fields()
            .map(|f| p.text[f.start..f.end].to_string())
    });
    all.collect()
}

/// Selects field `n` and types `text` over it, as one step.
fn fill(doc: &mut Document, n: usize, text: &str) {
    let mut all = doc.main.paras.iter().enumerate();
    let found = all.find_map(|(i, p)| {
        p.controls
            .fields()
            .find(|f| f.id == doc.controls_in_text()[n])
            .map(|f| (i, f))
    });
    let (i, field) = found.unwrap();
    let (from, to) = (Position::new(i, field.start), Position::new(i, field.end));
    let look = if field.is_empty() {
        doc.control(field.id).unwrap().look.0
    } else {
        doc.main.paras[i].chp_of_char(field.start)
    };
    let mut at = Selection::caret(from);
    at.inside = Some(field.id);
    doc.begin("Typing", at);
    if from != to {
        doc.delete(StoryId::Main, from, to);
    }
    if !text.is_empty() {
        doc.insert_text(StoryId::Main, from, text, look);
    }
    doc.commit(at);
    assert_eq!(doc.take_refusal(), None);
}

fn with(bytes: &[u8], from: &str, to: &str) -> Parts {
    let mut all = parts(bytes);
    let main = all.get_mut(MAIN).unwrap();
    assert_eq!(main.matches(from).count(), 1, "{from}");
    *main = main.replace(from, to);
    all
}

fn save(source: &mut DocxSource, doc: &Document) -> Parts {
    let bytes = patched(source, doc, 0)
        .expect("not saved in place")
        .into_owned();
    *source = source.edited(bytes.clone(), doc);
    parts(&bytes)
}

#[test]
fn a_new_value_is_saved_in_its_field_and_goes_with_undo() {
    let file = form(PLAIN, &t("Ada"));
    let (mut source, mut doc) = open(&file);
    assert_eq!(values(&doc), ["Ada"]);
    fill(&mut doc, 0, "Grace");
    assert_eq!(doc.main.paras[0].text, "BeforeGraceAfter");
    let grace = with(
        &file,
        "<w:t>Ada</w:t></w:r></w:sdtContent>",
        "<w:t>Grace</w:t></w:r></w:sdtContent>",
    );
    assert_eq!(save(&mut source, &doc), grace);
    doc.undo().unwrap();
    assert_eq!(values(&doc), ["Ada"]);
    assert_eq!(save(&mut source, &doc), parts(&file));
    doc.redo().unwrap();
    assert_eq!(values(&doc), ["Grace"]);
    assert_eq!(save(&mut source, &doc), grace);
    // Open what was saved, and change it again.
    let (mut source, mut doc) = open(source.bytes());
    assert_eq!(values(&doc), ["Grace"]);
    fill(&mut doc, 0, "Ann");
    let ann = with(
        &file,
        "<w:t>Ada</w:t></w:r></w:sdtContent>",
        "<w:t>Ann</w:t></w:r></w:sdtContent>",
    );
    assert_eq!(save(&mut source, &doc), ann);
}

#[test]
fn every_kind_of_value_is_saved_in_place() {
    let cases = [
        ("Ada", "Ada"),
        ("Ada", "a"),
        ("Ada", "AdaAda"),
        ("aa", "aaa"),
        ("Zo\u{eb}", "\u{5b57}\u{1f642}"),
        ("e\u{301}", "\u{e9}"),
        ("R&amp;D", "<R> & \"D\""),
    ];
    for (old, new) in cases {
        let file = form(PLAIN, &t(old));
        let (mut source, mut doc) = open(&file);
        fill(&mut doc, 0, new);
        let escaped = new
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let all = save(&mut source, &doc);
        let (is, was) = (&all[MAIN], &parts(&file)[MAIN]);
        let is = is.replace("&quot;", "\"");
        let want = was.replacen(
            &format!("<w:t>{old}</w:t></w:r></w:sdtContent>"),
            &format!("<w:t>{escaped}</w:t></w:r></w:sdtContent>"),
            1,
        );
        assert_eq!(is, want, "{old} to {new}");
        assert_eq!(values(&open(source.bytes()).1), [new]);
    }
}

#[test]
fn a_field_can_be_emptied_and_filled_again() {
    for props in [
        PLAIN.to_string(),
        format!(r#"<w:lock w:val="sdtLocked"/>{PLAIN}"#),
    ] {
        let file = form(&props, &t("Ada"));
        let (mut source, mut doc) = open(&file);
        fill(&mut doc, 0, "");
        assert_eq!(
            (values(&doc), doc.main.paras[0].text.as_str()),
            (vec![String::new()], "BeforeAfter")
        );
        let saved = save(&mut source, &doc);
        assert_eq!(
            saved,
            with(
                &file,
                ">Ada</w:t></w:r></w:sdtContent>",
                "></w:t></w:r></w:sdtContent>"
            )
        );
        // It is there after the file is opened again, and takes text.
        let (mut source, mut again) = open(source.bytes());
        assert_eq!(values(&again), [""]);
        fill(&mut again, 0, "Grace");
        let saved = save(&mut source, &again);
        assert_eq!(
            saved,
            with(
                &file,
                ">Ada</w:t></w:r></w:sdtContent>",
                ">Grace</w:t></w:r></w:sdtContent>"
            )
        );
        // Text beside an empty one goes beside it.
        let (mut source, mut beside) = open(&{
            fill(&mut again, 0, "");
            patched(&source, &again, 0).unwrap().into_owned()
        });
        support::put(&mut beside, 0, (6, 6), "!");
        assert_eq!(values(&beside), [""]);
        save(&mut source, &beside);
        let back = open(source.bytes()).1;
        assert_eq!(
            (values(&back), back.main.paras[0].text.as_str()),
            (vec![String::new()], "Before!After")
        );
    }
}

#[test]
fn a_new_value_and_other_edits_are_saved_together() {
    let two = control(PLAIN, &t("Ada")) + &control(r#"<w:id w:val="6"/><w:text/>"#, &t("Ada"));
    let file = fixture::package(&(p(&(t("Before") + &two + &t("After"))) + &p(&t("Ada"))));
    let (mut source, mut doc) = open(&file);
    assert_eq!(values(&doc), ["Ada", "Ada"]);
    fill(&mut doc, 1, "Grace");
    let saved = save(&mut source, &doc);
    let second = r#"<w:id w:val="6"/><w:text/></w:sdtPr><w:sdtContent><w:r><w:t>"#;
    assert_eq!(
        saved,
        with(&file, &format!("{second}Ada"), &format!("{second}Grace"))
    );
    fill(&mut doc, 0, "");
    support::put(&mut doc, 0, (0, 0), "x");
    support::put(&mut doc, 1, (3, 3), " Lovelace");
    let saved = save(&mut source, &doc);
    let main = &saved[MAIN];
    assert!(
        main.contains(&control(PLAIN, "<w:r><w:t></w:t></w:r>")),
        "{main}"
    );
    assert!(
        main.contains(&control(r#"<w:id w:val="6"/><w:text/>"#, &t("Grace"))),
        "{main}"
    );
    let back = open(source.bytes()).1;
    assert_eq!(back.main.paras[0].text, "xBeforeGraceAfter");
    assert_eq!(back.main.paras[1].text, "Ada Lovelace");
    assert_eq!(values(&back), ["", "Grace"]);
    // All the way back, and it is the file as it was.
    while doc.undo().is_some() {}
    assert_eq!(save(&mut source, &doc), parts(&file));
}

#[test]
fn a_locked_value_stays_and_no_edit_goes_over_the_edge_of_a_field() {
    for lock in ["contentLocked", "sdtContentLocked", "of another kind"] {
        let file = form(&format!(r#"<w:lock w:val="{lock}"/>{PLAIN}"#), &t("Ada"));
        let (_, mut doc) = open(&file);
        let was = doc.main.clone();
        support::put(&mut doc, 0, (6, 9), "Grace");
        assert_eq!(
            (refusal(&mut doc), &doc.main),
            (Some(Refusal::Locked), &was),
            "{lock}"
        );
    }
    let (_, mut doc) = open(&form(PLAIN, &t("Ada")));
    let was = doc.main.clone();
    support::put(&mut doc, 0, (4, 8), "Grace");
    assert_eq!(
        (refusal(&mut doc), &doc.main),
        (Some(Refusal::Boundary), &was)
    );
}

/// These are text to Quill, as before, and the save says what it cannot do.
#[test]
fn other_controls_are_not_fields() {
    let ada = t("Ada");
    let looks = |look: &str| format!("<w:r><w:rPr>{look}</w:rPr><w:t>da</w:t></w:r>");
    let cases = [
        (r#"<w:dataBinding w:xpath="/a"/><w:text/>"#, ada.clone()),
        ("<w:showingPlcHdr/><w:text/>", ada.clone()),
        ("<w:temporary/><w:text/>", ada.clone()),
        (r#"<w:text w:multiLine="1"/>"#, ada.clone()),
        ("<w:text/><w:text/>", ada.clone()),
        ("<w:date/>", ada.clone()),
        ("<w:richText/>", ada.clone()),
        ("", ada.clone()),
        // Runs that do not look the same, or that hold more than text.
        ("<w:text/>", ada.clone() + &looks("<w:b/>")),
        ("<w:text/>", looks("<w:lang w:val=\"fr-FR\"/>") + &ada),
        ("<w:text/>", looks("<w:vanish/>") + &looks("<w:vanish/>")),
        (
            "<w:text/>",
            ada.clone() + "<w:r><w:t>A</w:t><w:t>B</w:t></w:r>",
        ),
        ("<w:text/>", ada.clone() + "<w:r></w:r>"),
        ("<w:text/>", ada.clone() + "<w:r><w:t>A</w:t><w:tab/></w:r>"),
        (
            "<w:text/>",
            ada.clone() + r#"<w:r w:x="1"><w:t>A</w:t></w:r>"#,
        ),
        ("<w:text/>", ada.clone() + "<w:r><w:t> A</w:t></w:r>"),
        ("<w:text/>", ada.clone() + "<w:r><w:t/></w:r>"),
        (
            "<w:text/>",
            ada.clone()
                + r#"<w:bookmarkStart w:id="1" w:name="a"/><w:bookmarkEnd w:id="1"/>"#
                + &ada,
        ),
        (
            "<w:text/>",
            ada.clone() + r#"<w:proofErr xmlns:w="urn:x" w:type="spellEnd"/>"# + &ada,
        ),
        ("<w:showingPlcHdr/><w:text/>", t(" ") + &t(" ")),
        ("<w:text/>", control("<w:text/>", &ada)),
        ("<w:text/>", "<w:r><w:t>A</w:t><w:tab/></w:r>".into()),
        (
            "<w:text/>",
            format!(r#"<w:ins w:id="1" w:author="A">{ada}</w:ins>"#),
        ),
    ];
    for (props, content) in cases {
        let (_, doc) = open(&form(props, &content));
        assert_eq!(values(&doc), [""; 0], "{props} {content}");
    }
    let block = control(PLAIN, &p(&ada));
    assert_eq!(values(&open(&fixture::package(&block)).1), [""; 0]);
    // Nor does Quill read any unless it is asked to.
    let mut plain = quill_formats::docx::read(&form(PLAIN, &ada)).unwrap();
    assert!(plain.controls_in_text().is_empty());
    support::put(&mut plain, 0, (6, 9), "Grace");
    assert_eq!(plain.main.paras[0].text, "BeforeGraceAfter");
}

/// One that is locked stands beside one that is not, and stays as it is.
#[test]
fn a_new_value_is_saved_beside_a_locked_one() {
    let locked = r#"<w:id w:val="6"/><w:lock w:val="contentLocked"/><w:text/>"#;
    let two = control(locked, &t("Ada")) + &control(PLAIN, &t("Ada"));
    let file = fixture::package(&p(&(t("Before") + &two)));
    let (mut source, mut doc) = open(&file);
    assert_eq!(values(&doc), ["Ada", "Ada"]);
    fill(&mut doc, 1, "Grace");
    let from =
        "<w:text/></w:sdtPr><w:sdtContent><w:r><w:t>Ada</w:t></w:r></w:sdtContent></w:sdt></w:p>";
    assert_eq!(
        save(&mut source, &doc),
        with(&file, from, &from.replace("Ada", "Grace"))
    );
}

#[test]
fn replay_seeds() {
    for seed in support::fields::SEEDS {
        support::fields::program(seed);
    }
}

/// Fixed programs through the harness that `fuzz/` runs, from `state` on.
fn replay(mut state: u32) {
    let mut all = support::fields::Did::default();
    for _ in 0..75 {
        let mut byte = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 11) as u8
        };
        let program: Vec<u8> = (0..34).map(|_| byte()).collect();
        println!("{program:?}");
        let did = support::fields::program(&program);
        all.filled += did.filled;
        all.emptied += did.emptied;
        all.beside += did.beside;
        all.refused += did.refused;
        all.saved += did.saved;
        all.reopened += did.reopened;
        all.blanks += did.blanks;
        all.split += did.split;
        all.divided += did.divided;
        all.converted += did.converted;
        all.recovered += did.recovered;
        all.unclear += did.unclear;
        all.cell_fills += did.cell_fills;
        all.cell_refusals += did.cell_refusals;
        all.cell_reopens += did.cell_reopens;
    }
    println!("{all:?}");
    let edits = [all.filled, all.emptied, all.beside, all.refused];
    let least = edits.into_iter().chain([all.saved, all.reopened]).min();
    assert!(
        least > Some(20)
            && all.blanks > 1
            && all.split > 20
            && all.divided > 10
            && all.converted > 20
            && all.recovered > 5
            && all.unclear > 5
            && all.cell_fills > 20
            && all.cell_refusals > 10
            && all.cell_reopens > 5,
        "{all:?}"
    );
}

#[test]
fn replay_fields() {
    replay(0x9e37_79b1);
}

#[test]
fn replay_more_fields() {
    replay(0x2545_f491);
}

#[test]
fn replay_still_more_fields() {
    replay(0x6c07_8965);
}

#[test]
fn replay_the_last_fields() {
    replay(0x1b87_3593);
}

/// Nobody who did not ask for fields gets one: a form is read as its text, and no
/// file that Quill writes of it has anything of them.
#[test]
fn a_form_is_text_unless_its_fields_are_asked_for() {
    let locks = ["", "<w:lock/>", r#"<w:lock w:val="sdtContentLocked"/>"#];
    for lock in locks {
        for value in [t("Ada"), String::new()] {
            let file = form(&format!(r#"<w:id w:val="5"/>{lock}<w:text/>"#), &value);
            let doc = quill_formats::docx::read(&file).unwrap();
            assert!(doc.main.paras.iter().all(|p| p.controls.is_empty()));
            let whole = parts(&quill_formats::docx::write(&doc, 0));
            assert!(!whole[MAIN].contains("w:sdt"));
            let text = quill_core::text::from_plain_text(&doc.main.paras[0].text);
            let fields = |doc: &Document| {
                let bytes = quill_formats::native::write(doc, 0);
                let back = quill_formats::native::read(&bytes).unwrap();
                back.controls_in_text().len()
            };
            assert_eq!((fields(&doc), fields(&text)), (0, 0));
        }
    }
}

/// The document in `path` with its fields.
fn load_fields(path: &std::path::Path) -> Document {
    let opening = Opening {
        reads_fields: true,
        ..Opening::default()
    };
    load_as(path, opening).unwrap().0
}

/// The other formats have the text of the fields and no more. A .qwp has the
/// fields, and so has a .docx that is written whole, for those who ask for them.
#[test]
fn a_whole_file_has_the_text_of_the_fields() {
    let (_, mut doc) = open(&form(PLAIN, &t("Ada")));
    fill(&mut doc, 0, "Grace");
    let folder = tempfile();
    for name in [
        "a.docx", "a.qwp", "a.rtf", "a.odt", "a.html", "a.md", "a.txt",
    ] {
        let path = folder.join(name);
        let format = quill_formats::Format::from_path(&path).unwrap();
        quill_formats::save_checked(&doc, &path, format).unwrap_or_else(|_| panic!("{name}"));
        let back = quill_formats::load(&path).unwrap();
        assert_eq!(back.main.paras[0].text, "BeforeGraceAfter", "{name}");
        let is_native = name == "a.qwp";
        assert_eq!(back.has_same_controls(&doc), is_native, "{name}");
        let back = load_fields(&path);
        assert_eq!(back.main.paras[0].text, "BeforeGraceAfter", "{name}");
        let is_kept = is_native || name == "a.docx";
        assert_eq!(back.has_same_controls(&doc), is_kept, "{name}");
        assert_eq!(back.controls_in_text().len(), usize::from(is_kept));
    }
    assert_eq!(values(&doc), ["Grace"]);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// The first paragraph of the file that is written whole for `doc`, without its
/// properties.
fn written(doc: &Document) -> String {
    let main = parts(&quill_formats::docx::write(doc, 0))
        .remove(MAIN)
        .unwrap();
    let start = main.find("<w:p>").unwrap();
    let end = start + main[start..].find("</w:p>").unwrap();
    let para = main[start + 5..end].to_string();
    match para.split_once("</w:pPr>") {
        Some((_, runs)) => runs.to_string(),
        None => para,
    }
}

/// Each field is one control with its own words in it, wherever it is.
#[test]
fn a_whole_file_has_each_field_as_one_control() {
    let props = |n: u32, more: &str| {
        format!(
            r#"<w:alias w:val="A &amp; &quot;{n}&quot;"/><w:tag w:val="t{n}"/><w:id w:val="{n}"/>{more}<w:text/>"#
        )
    };
    let spaced = |text: &str| format!(r#"<w:r><w:t xml:space="preserve">{text}</w:t></w:r>"#);
    let lock = r#"<w:lock w:val="sdtLocked"/>"#;
    let fields = [
        control(&props(1, lock), &spaced("aa")),
        control(&props(2, ""), ""),
        control(&props(3, ""), &spaced(" aa ")),
        control(
            &props(4, r#"<w:lock w:val="contentLocked"/>"#),
            &spaced("&lt;\u{1f642}&amp;"),
        ),
    ];
    let all = fields.concat();
    // Between other text, at both ends of the paragraph, and all there is of it.
    let around = [
        (spaced("aa"), spaced("aa")),
        (String::new(), spaced("aa")),
        (spaced("aa"), String::new()),
        (String::new(), String::new()),
    ];
    for (before, after) in around {
        let body = before + &all + &after;
        let (_, doc) = open(&fixture::package(&p(&body)));
        assert_eq!(values(&doc), ["aa", "", " aa ", "<\u{1f642}&"]);
        assert_eq!(written(&doc), body);
        let back = open(&quill_formats::docx::write(&doc, 0)).1;
        assert!(back.main == doc.main && back.has_same_controls(&doc));
    }
    // A number that is there twice is kept once, and nobody makes one up.
    let same = |props: &str| control(props, &spaced("aa"));
    let one = r#"<w:id w:val="7"/><w:text/>"#;
    let (_, doc) = open(&fixture::package(&p(&(same(one)
        + &same(one)
        + &same("<w:text/>")))));
    let want = same(one) + &same("<w:text/>") + &same("<w:text/>");
    assert_eq!(written(&doc), want);
    assert_eq!(
        values(&open(&quill_formats::docx::write(&doc, 0)).1),
        ["aa"; 3]
    );
}

/// What is around a field or in it ends where that does.
#[test]
fn a_whole_file_keeps_links_and_looks_apart_from_a_field() {
    use quill_core::link::{Link, intern};
    let link = intern(Link::new("https://quillwp.com/"));
    for (blank, _) in blanks("<w:rPr><w:b/></w:rPr>") {
        for field in [control(PLAIN, &t("Ada")), blank] {
            let (_, mut doc) = open(&fixture::package(&p(&(t("Before") + &field + &t("After")))));
            let len = doc.main.paras[0].len();
            let is_empty = values(&doc) == [""];
            for run in &mut doc.main.paras[0].runs {
                run.chp.link = link;
            }
            let xml = written(&doc);
            // Each field of a link that begins ends before the control does, or before it.
            let mut depth = 0;
            let mut at_edge = Vec::new();
            for tag in xml.split('<') {
                match tag {
                    t if t.contains(r#"fldCharType="begin""#) => depth += 1,
                    t if t.contains(r#"fldCharType="end""#) => depth -= 1,
                    t if t.starts_with("w:sdt>") || t.starts_with("/w:sdt>") => at_edge.push(depth),
                    _ => {}
                }
            }
            assert_eq!((depth, &at_edge[..]), (0, &[0, 0][..]), "{xml}");
            let back = quill_formats::docx::read(&quill_formats::docx::write(&doc, 0)).unwrap();
            assert_eq!(back.main.paras[0].len(), len);
            assert_eq!(back.main.paras[0].chp_at(8).link, link);
            if is_empty {
                // The field is still one, and looks as it did when it is filled.
                let (_, mut again) = open(&quill_formats::docx::write(&doc, 0));
                fill(&mut again, 0, "Eve");
                assert!(again.main.paras[0].chp_of_char(6).bold);
                let (_, again) = open(&quill_formats::docx::write(&again, 0));
                assert_eq!(values(&again), ["Eve"]);
                assert!(again.main.paras[0].chp_of_char(6).bold);
                assert!(!again.main.paras[0].chp_of_char(5).bold);
            }
        }
    }
}

/// Word puts the look of its end in every control that it saves.
#[test]
fn a_control_as_word_saves_it_is_a_field() {
    let look = "<w:rPr><w:b/></w:rPr>";
    for end in [
        "<w:sdtEndPr/>".to_string(),
        format!("<w:sdtEndPr>{look}</w:sdtEndPr>"),
    ] {
        let to = format!("</w:sdtPr>{end}<w:sdtContent>");
        let field = control(PLAIN, r#"<w:r w:rsidR="009A50DA"><w:t>Ann</w:t></w:r>"#)
            .replace("</w:sdtPr><w:sdtContent>", &to);
        let file = fixture::package(&p(&(t("Before") + &field + &t("After"))));
        let (mut source, mut doc) = open(&file);
        assert_eq!(values(&doc), ["Ann"]);
        fill(&mut doc, 0, "Grace");
        assert_eq!(save(&mut source, &doc), with(&file, ">Ann<", ">Grace<"));
        fill(&mut doc, 0, "");
        assert_eq!(save(&mut source, &doc), with(&file, ">Ann<", "><"));
    }
}

/// The two ways that Word writes a field with nothing in it.
fn blanks(look: &str) -> [(String, String); 2] {
    let sdt = |props: &str, content: &str| {
        let props = PLAIN.replace("<w:text/>", &format!("{look}{props}<w:text/>"));
        format!("<w:sdt><w:sdtPr>{props}</w:sdtPr><w:sdtEndPr/>{content}</w:sdt>")
    };
    let spaces = r#"<w:sdtContent><w:r w:rsidR="00B97A1C"><w:t xml:space="preserve">     </w:t></w:r></w:sdtContent>"#;
    [("", "<w:sdtContent/>"), ("<w:showingPlcHdr/>", spaces)].map(|(props, content)| {
        let value = format!("<w:sdtContent><w:r>{look}<w:t>Eve</w:t></w:r></w:sdtContent>");
        (sdt(props, content), sdt("", &value))
    })
}

/// Text goes in one that Word left empty, looking as the field says. One that
/// nobody fills stays as Word wrote it, whatever is typed beside it.
#[test]
fn a_field_that_word_left_empty_can_be_filled() {
    for look in ["", "<w:rPr><w:b/></w:rPr>"] {
        for (blank, filled) in blanks(look) {
            let file = fixture::package(&p(&(t("Before") + &blank + &t("After"))));
            let (mut source, mut doc) = open(&file);
            assert_eq!(values(&doc), [""], "{blank}");
            assert_eq!(doc.main.paras[0].text, "BeforeAfter");
            assert_eq!(save(&mut source, &doc), parts(&file));
            fill(&mut doc, 0, "Eve");
            assert_eq!(save(&mut source, &doc), with(&file, &blank, &filled));
            let again = open(source.bytes());
            assert_eq!(values(&again.1), ["Eve"]);
            let look = |doc: &Document| doc.main.paras[0].chp_at(6);
            assert_eq!(look(&again.1).bold, look(&doc).bold);
            fill(&mut doc, 0, "");
            assert_eq!(save(&mut source, &doc), parts(&file));
            let none = filled.replace(">Eve<", "><");
            let (mut later, mut same) = again;
            fill(&mut same, 0, "");
            assert_eq!(save(&mut later, &same), with(&file, &blank, &none));
            fill(&mut doc, 0, " A&B ");
            save(&mut source, &doc);
            assert_eq!(values(&open(source.bytes()).1), [" A&B "]);
        }
    }
}

#[test]
fn text_beside_a_field_that_word_left_empty_leaves_it_as_it_was() {
    for (blank, filled) in blanks("") {
        let two = t("Before") + &blank + &t("Mid") + &control(PLAIN, &t("Ada")) + &t("After");
        let file = fixture::package(&p(&two));
        for (at, from, to) in [
            (6, ">Mid<", ">XMid<"),
            (3, ">Before<", ">BefXore<"),
            (8, ">Mid<", ">MiXd<"),
        ] {
            let (mut source, mut doc) = open(&file);
            support::put(&mut doc, 0, (at, at), "X");
            assert_eq!(values(&doc), ["", "Ada"]);
            assert_eq!(save(&mut source, &doc), with(&file, from, to), "{at}");
            // The other field, with text beside this one.
            fill(&mut doc, 1, "Grace");
            let mut all = with(&file, from, to);
            let main = all.get_mut(MAIN).unwrap();
            *main = main.replace(">Ada<", ">Grace<");
            assert_eq!(save(&mut source, &doc), all, "{at}");
            fill(&mut doc, 0, "Eve");
            let main = all.get_mut(MAIN).unwrap();
            *main = main.replacen(&blank, &filled, 1);
            assert_eq!(save(&mut source, &doc), all, "{at}");
        }
    }
}

#[test]
fn a_blank_that_is_not_an_empty_field_is_text() {
    let spaces = r#"<w:r><w:t xml:space="preserve">     </w:t></w:r>"#;
    for (props, content, text) in [
        // Words in the place of a value are what the document shows.
        ("<w:showingPlcHdr/><w:text/>", t("Click here"), "Click here"),
        (
            r#"<w:showingPlcHdr w:val="0"/><w:text/>"#,
            spaces.into(),
            "     ",
        ),
        (
            "<w:rPr><w:vanish/></w:rPr><w:showingPlcHdr/><w:text/>",
            spaces.into(),
            "     ",
        ),
        ("<w:showingPlcHdr/><w:date/>", spaces.into(), "     "),
    ] {
        let (_, doc) = open(&form(props, &content));
        assert_eq!(values(&doc), [""; 0], "{props}");
        assert_eq!(doc.main.paras[0].text, format!("Before{text}After"));
    }
    // One without the word for it has the spaces in it.
    let (_, doc) = open(&form(PLAIN, spaces));
    assert_eq!(values(&doc), ["     "]);
    // A locked one takes none.
    let locked = PLAIN.replace("<w:text/>", r#"<w:lock w:val="contentLocked"/><w:text/>"#);
    let (_, mut doc) = open(&form(&locked, ""));
    let field = doc.main.paras[0].controls.fields().next().unwrap();
    let mut at = Selection::caret(Position::new(0, field.start));
    at.inside = Some(field.id);
    doc.begin("Typing", at);
    doc.insert_text(StoryId::Main, at.focus, "Eve", doc.main.paras[0].mark_chp);
    doc.commit(at);
    assert!(refusal(&mut doc).is_some());
    assert_eq!(values(&doc), [""]);
    // Nor does Quill read any unless it is asked to.
    let file = form("<w:showingPlcHdr/><w:text/>", spaces);
    let plain = quill_formats::docx::read(&file).unwrap();
    assert_eq!(plain.main.paras[0].text, "Before     After");
}

/// A lock is Word's only by its namespace, whatever the prefix. One that is not
/// clear keeps all, and the control is a field all the same.
#[test]
fn a_lock_that_is_not_clear_keeps_its_field() {
    let strict = "http://purl.oclc.org/ooxml/wordprocessingml/main";
    let word = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let cases = [
        ("".to_string(), (false, false)),
        (r#"<w:lock w:val="unlocked"/>"#.into(), (false, false)),
        (r#"<w:lock w:val="sdtLocked"/>"#.into(), (true, false)),
        (r#"<w:lock w:val="contentLocked"/>"#.into(), (false, true)),
        (r#"<w:lock w:val="sdtContentLocked"/>"#.into(), (true, true)),
        // Word's by another prefix, or by none, and in the other form.
        (
            format!(r#"<q:lock xmlns:q="{word}" q:val="sdtLocked"/>"#),
            (true, false),
        ),
        (
            format!(r#"<lock xmlns="{word}" w:val="unlocked"/>"#),
            (false, false),
        ),
        (
            format!(r#"<q:lock xmlns:q="{strict}" q:val="contentLocked"/>"#),
            (false, true),
        ),
        // That of another program does nothing, beside one of Word's or not.
        (
            r#"<x:lock xmlns:x="urn:x" x:val="sdtLocked"/>"#.into(),
            (false, false),
        ),
        (
            r#"<x:lock xmlns:x="urn:x" w:val="unlocked"/><w:lock w:val="contentLocked"/>"#.into(),
            (false, true),
        ),
        // Nobody can say what these mean.
        ("<w:lock/>".into(), (true, true)),
        (r#"<w:lock val="unlocked"/>"#.into(), (true, true)),
        (r#"<w:lock w:val=""/>"#.into(), (true, true)),
        (
            r#"<w:lock xmlns:x="urn:x" x:val="unlocked"/>"#.into(),
            (true, true),
        ),
        (
            r#"<w:lock w:val="unlocked"/><w:lock w:val="unlocked"/>"#.into(),
            (true, true),
        ),
        (
            r#"<w:lock w:val="unlocked"/><w:lock w:val="sdtLocked"/>"#.into(),
            (true, true),
        ),
    ];
    for (lock, want) in cases {
        let props = PLAIN.replace("<w:text/>", &format!("{lock}<w:text/>"));
        let file = form(&props, &t("Ada"));
        let (mut source, mut doc) = open(&file);
        assert_eq!(values(&doc), ["Ada"], "{lock}");
        let is = doc.control(doc.controls_in_text()[0]).unwrap().lock;
        assert_eq!((is.stays, is.is_fixed), want, "{lock}");
        // The text beside it can change whatever the lock is, and it is as it was.
        support::put(&mut doc, 0, (3, 3), "X");
        assert_eq!(
            save(&mut source, &doc),
            with(&file, ">Before<", ">BefXore<"),
            "{lock}"
        );
    }
    // A prefix that is Word's around the control and another's on the lock.
    let props = PLAIN.replace(
        "<w:text/>",
        r#"<w:lock w:val="contentLocked"/><w:lock xmlns:w="urn:x" w:val="unlocked"/><w:text/>"#,
    );
    let doc = open(&form(&props, &t("Ada"))).1;
    let is = doc.control(doc.controls_in_text()[0]).unwrap().lock;
    assert_eq!((is.stays, is.is_fixed), (false, true));
}

fn review_split_runs(lock: &str, mixed: bool) -> Vec<u8> {
    let second = if mixed { "<w:rPr><w:b/></w:rPr>" } else { "" };
    let runs = format!(
        r#"<w:r w:rsidR="00AA1122"><w:t>A</w:t></w:r><w:r w:rsidR="00BB3344">{second}<w:t>da</w:t></w:r>"#
    );
    let props = format!(r#"{PLAIN}<w:lock w:val="{lock}"/>"#);
    form(&props, &runs)
}

#[test]
fn review_split_read_and_replace() {
    for lock in ["unlocked", "sdtLocked"] {
        let file = review_split_runs(lock, false);
        let (mut source, mut d) = open(&file);
        assert_eq!(values(&d), ["Ada"]);
        let before = parts(&file);
        fill(&mut d, 0, "Zoë & Li");
        let edited = save(&mut source, &d);
        for (name, bytes) in &before {
            if name != MAIN {
                assert_eq!(&edited[name], bytes);
            }
        }
        let xml = &edited[MAIN];
        assert_eq!(xml.matches("<w:sdt>").count(), 1);
        assert!(xml.contains("00AA1122") && xml.contains("00BB3344"));
        let back = open(source.bytes()).1;
        assert_eq!(values(&back), ["Zoë & Li"]);
        assert!(back.has_same_controls(&d));
        d.mark_saved();
        d.undo().unwrap();
        assert_eq!(save(&mut source, &d), before);
    }
}

#[test]
fn review_split_locked_edit() {
    for lock in ["contentLocked", "sdtContentLocked"] {
        let (_, mut d) = open(&review_split_runs(lock, false));
        let before = d.main.clone();
        support::put(&mut d, 0, (6, 9), "Grace");
        assert_eq!(refusal(&mut d), Some(Refusal::Locked));
        assert_eq!(before, d.main);
    }
}

#[test]
fn review_split_whole_and_native() {
    let (_, d) = open(&review_split_runs("sdtLocked", false));
    let bytes = quill_formats::native::write(&d, 0);
    let restored = quill_formats::native::read(&bytes).unwrap();
    let xml = written(&restored);
    assert!(
        xml.contains("<w:sdt>") && xml.contains("sdtLocked"),
        "{xml}"
    );
    let back = open(&quill_formats::docx::write(&restored, 0)).1;
    assert_eq!(values(&back), ["Ada"]);
    assert!(back.has_same_controls(&d));
}

#[test]
fn review_split_mixed_look_stays_opaque() {
    let file = review_split_runs("unlocked", true);
    let (source, d) = open(&file);
    assert_eq!(d.main.paras[0].text, "BeforeAdaAfter");
    assert!(values(&d).is_empty());
    assert_eq!(parts(&patched(&source, &d, 0).unwrap()), parts(&file));
}

#[test]
fn review_split_default_stays_off() {
    let mut d = quill_formats::docx::read(&review_split_runs("unlocked", false)).unwrap();
    d.keep_in_bounds();
    assert_eq!(d.main.paras[0].text, "BeforeAdaAfter");
    assert!(values(&d).is_empty());
}

/// A run as Word divides a value: the same look, and another session.
fn part(n: usize, text: &str) -> String {
    format!(
        r#"<w:r w:rsidR="00AA000{n}"><w:rPr><w:i/></w:rPr><w:t xml:space="preserve">{text}</w:t></w:r>"#
    )
}

/// What a value in some runs is saved as: only the texts that change do, and each run
/// stays, also one that has nothing left.
#[test]
fn a_value_in_some_runs_is_one_field() {
    let proof = r#"<w:proofErr w:type="spellStart"/>"#;
    let runs = |texts: [&str; 4]| {
        let [a, b, c, d] = texts;
        part(1, a) + proof + &part(2, b) + &part(3, c) + proof + &part(4, d)
    };
    let was = ["A ", "z\u{e9} &amp;", "", " Li"];
    let changes = [
        // A letter in the middle, at the edge of two, and one less.
        ("A z\u{e9}x & Li", ["A ", "z\u{e9}x &amp;", "", " Li"]),
        ("A xz\u{e9} & Li", ["A x", "z\u{e9} &amp;", "", " Li"]),
        ("A z\u{e9}  Li", ["A ", "z\u{e9} ", "", " Li"]),
        // Over two edges, and all of it.
        ("Ax", ["Ax", "", "", ""]),
        ("i", ["", "", "", "i"]),
        ("<Eve> ", ["&lt;Eve&gt; ", "", "", ""]),
        ("", ["", "", "", ""]),
        ("A z\u{e9} & Li", was),
    ];
    for lock in ["", "<w:lock w:val=\"sdtLocked\"/>"] {
        let props = format!("{PLAIN}{lock}");
        let file = form(&props, &runs(was));
        for (value, want) in changes {
            let (mut source, mut doc) = open(&file);
            assert_eq!(values(&doc), ["A z\u{e9} & Li"]);
            fill(&mut doc, 0, value);
            let want = parts(&form(&props, &runs(want)));
            let is = save(&mut source, &doc);
            assert_eq!(is[MAIN], want[MAIN], "{value:?}");
            assert_eq!(is, want);
            // Again with nothing new, from the file, and with another value.
            assert_eq!(save(&mut source, &doc), want);
            let (mut back, mut again) = open(source.bytes());
            assert_eq!(values(&again), [value]);
            assert!(again.has_same_controls(&doc));
            fill(&mut again, 0, "Q");
            assert_eq!(save(&mut back, &again)[MAIN].matches("00AA").count(), 4);
            assert_eq!(values(&open(back.bytes()).1), ["Q"]);
            // Undo gives the file back with its runs, and Redo the other.
            doc.undo().unwrap();
            assert_eq!(save(&mut source, &doc), parts(&file));
            doc.redo().unwrap();
            assert_eq!(save(&mut source, &doc), want);
        }
    }
}

/// An empty value in some runs looks as they do when it is filled, and is one run
/// in a file that is written whole.
#[test]
fn a_value_in_some_runs_goes_on_in_a_whole_file() {
    let (_, mut doc) = open(&form(PLAIN, &(part(1, "A") + &part(2, "da"))));
    fill(&mut doc, 0, "");
    let bytes = quill_formats::native::write(&doc, 0);
    let mut back = quill_formats::native::read(&bytes).unwrap();
    assert!(back.has_same_controls(&doc) && values(&back) == [""]);
    fill(&mut back, 0, "Eve");
    assert!(back.main.paras[0].chp_of_char(6).italic);
    let whole = open(&quill_formats::docx::write(&back, 0)).1;
    assert_eq!(values(&whole), ["Eve"]);
    assert!(whole.main == back.main && whole.has_same_controls(&back));
}

fn tc(props: &str, inside: &str) -> String {
    format!(r#"<w:tc><w:tcPr><w:tcW w:w="2400" w:type="dxa"/>{props}</w:tcPr>{inside}</w:tc>"#)
}

fn tr(cells: &str) -> String {
    format!("<w:tr>{cells}</w:tr>")
}

fn table(rows: &str) -> String {
    let grid = r#"<w:tblGrid><w:gridCol w:w="2400"/><w:gridCol w:w="2400"/></w:tblGrid>"#;
    format!("<w:tbl><w:tblPr/>{grid}{rows}</w:tbl>")
}

/// A report with `rows` as its table.
fn report(rows: &str) -> Vec<u8> {
    fixture::package(&(p(&t("Report")) + &table(rows) + &p(&t("End"))))
}

/// A table with the field `props` in a cell, and the same word in the next.
fn cell_form(props: &str) -> Vec<u8> {
    report(&tr(
        &(tc("", &p(&control(props, &t("Ada")))) + &tc("", &p(&t("Ada"))))
    ))
}

#[test]
fn text_beside_a_table_with_a_field_leaves_that_as_it_was() {
    let bytes = cell_form(PLAIN);
    let (mut s, mut d) = open(&bytes);
    support::put(&mut d, 0, (2, 2), "!");
    assert_eq!(save(&mut s, &d), with(&bytes, ">Report<", ">Re!port<"));
}

#[test]
fn a_value_in_a_cell_is_saved_in_its_field() {
    let bytes = cell_form(PLAIN);
    let (mut s, mut d) = open(&bytes);
    assert_eq!(values(&d), ["Ada"]);
    fill(&mut d, 0, "L\u{e9}a");
    let new = control(PLAIN, &t("L\u{e9}a"));
    let old = control(PLAIN, &t("Ada"));
    assert_eq!(save(&mut s, &d), with(&bytes, &old, &new));
    assert_eq!(values(&open(s.bytes()).1), ["L\u{e9}a"]);
    d.mark_saved();
    d.undo().unwrap();
    assert_eq!(save(&mut s, &d), parts(&bytes));
}

/// Only a lock on the contents keeps a value in a cell, and all of them keep the
/// field.
#[test]
fn locks_hold_in_a_cell() {
    let locks = [
        ("unlocked", false),
        ("sdtLocked", false),
        ("contentLocked", true),
        ("sdtContentLocked", true),
        ("Unlocked", true),
    ];
    for (lock, is_fixed) in locks {
        let props = format!(r#"<w:lock w:val="{lock}"/>{PLAIN}"#);
        let bytes = cell_form(&props);
        let (mut s, mut d) = open(&bytes);
        let i = d.main.paras.iter().position(|p| p.text == "Ada").unwrap();
        let was = d.main.clone();
        support::put(&mut d, i, (0, 3), "Grace");
        if is_fixed {
            assert_eq!(refusal(&mut d), Some(Refusal::Locked), "{lock}");
            assert!(d.main == was);
            assert_eq!(save(&mut s, &d), parts(&bytes));
        } else {
            assert_eq!(refusal(&mut d), None, "{lock}");
            let [old, new] = ["Ada", "Grace"].map(|text| control(&props, &t(text)));
            assert_eq!(save(&mut s, &d), with(&bytes, &old, &new));
        }
    }
}

/// Equal values in cells next to each other, two fields in one, an empty one and
/// one in the last cell: each edit is in its own, and all else is as it was,
/// with what Quill does not know in another cell.
#[test]
fn each_field_of_a_table_is_saved_by_itself() {
    let field = |n: u32, text: &str| {
        let content = if text.is_empty() {
            String::new()
        } else {
            t(text)
        };
        control(
            &format!(r#"<w:id w:val="{n}"/><w:tag w:val="t{n}"/><w:text/>"#),
            &content,
        )
    };
    let strange = r#"<w:p><w:r><w:t>Odd</w:t></w:r><x:mark xmlns:x="urn:x" x:a="1"/></w:p>"#;
    let rows = [
        [
            p(&field(1, "Ada")),
            p(&(field(2, "Ada") + &t(",") + &field(3, "Ada"))),
        ],
        [strange.to_string() + &p(&t("Ada")), p(&field(4, ""))],
        [
            p(&t("First")) + &p(&(t("Ada") + &field(5, "Ada"))),
            p(&field(6, "Ada")),
        ],
    ];
    let rows: String = rows
        .iter()
        .map(|[a, b]| tr(&(tc("", a) + &tc("", b))))
        .collect();
    let bytes = report(&rows);
    let start = ["Ada", "Ada", "Ada", "", "Ada", "Ada"];
    for (n, was) in start.into_iter().enumerate() {
        for new in ["Grace", "e\u{301}\u{1f642} &", ""] {
            if was == new {
                continue;
            }
            let (mut s, mut d) = open(&bytes);
            assert_eq!(values(&d), start);
            fill(&mut d, n, new);
            let mut want = start;
            want[n] = new;
            assert_eq!(values(&d), want);
            let number = u32::try_from(n).unwrap() + 1;
            let main = &save(&mut s, &d)[MAIN];
            // Everything outside the one field is byte for byte what it was.
            let whole = &parts(&bytes)[MAIN];
            let own = field(number, was);
            let (before, after) = whole.split_once(&own).unwrap();
            assert!(main.starts_with(before) && main.ends_with(after), "{main}");
            let (_, back) = open(s.bytes());
            assert_eq!(values(&back), want);
            assert!(back.main == d.main && back.has_same_controls(&d));
            // Then a value again, an Undo of both with saves between, and Redo.
            fill(&mut d, n, "Bea");
            save(&mut s, &d);
            d.undo().unwrap();
            save(&mut s, &d);
            assert_eq!(values(&open(s.bytes()).1), want);
            d.undo().unwrap();
            if was.is_empty() {
                save(&mut s, &d);
                assert_eq!(values(&open(s.bytes()).1), start);
            } else {
                assert_eq!(save(&mut s, &d), parts(&bytes));
            }
            d.redo().unwrap();
            save(&mut s, &d);
            assert_eq!(values(&open(s.bytes()).1), want);
        }
    }
    // The same fields are there in a whole file, in .qwp and in one from that.
    let (_, d) = open(&bytes);
    let native = quill_formats::native::write_owned(d.snapshot_for_save(), 0);
    let recovered = quill_formats::native::read(&native).unwrap();
    assert!(recovered.main == d.main && recovered.has_same_controls(&d));
    for doc in [&d, &recovered] {
        let (_, back) = open(&quill_formats::docx::write(doc, 0));
        assert_eq!(values(&back), start);
        assert!(back.has_same_controls(&d));
        let places = |doc: &Document| -> Vec<_> {
            let paras = doc.main.paras.iter().enumerate();
            paras
                .flat_map(|(i, p)| p.controls.fields().map(move |f| (i, f.start, f.end)))
                .collect()
        };
        assert_eq!(places(&back), places(&d));
    }
}

/// No edit goes from one cell to the next over a field.
#[test]
fn an_edit_over_cells_leaves_their_fields() {
    let bytes = cell_form(PLAIN);
    let (_, mut d) = open(&bytes);
    let was = d.main.clone();
    for (from, to) in [((0, 3), (1, 1)), ((1, 2), (2, 1)), ((0, 0), (4, 0))] {
        let at = |(para, offset)| Position::new(para, offset);
        d.begin("Typing", Selection::caret(at(from)));
        d.delete(StoryId::Main, at(from), at(to));
        d.commit(Selection::caret(at(from)));
        assert!(refusal(&mut d).is_some(), "{from:?} {to:?}");
        assert!(d.main == was);
    }
}

/// A field is one only directly in a paragraph of an ordinary cell of a table in
/// the text. What is around a cell, a row or a table, a merged cell, and one with
/// a table in it or with tracked changes are as before.
#[test]
fn a_control_in_any_other_cell_is_not_a_field() {
    let ada = || p(&control(PLAIN, &t("Ada")));
    let own = || tc("", &ada());
    let other = || tc("", &p(&t("Bo")));
    let around = |inside: &str| control("<w:id w:val=\"9\"/>", inside);
    let ins = |inside: &str| format!(r#"<w:ins w:id="1" w:author="A">{inside}</w:ins>"#);
    let custom = |inside: &str| format!(r#"<w:customXml w:element="a">{inside}</w:customXml>"#);
    let row = |props: &str, cells: String| tr(&format!("<w:trPr>{props}</w:trPr>{cells}"));
    let inner = || table(&tr(&own()));
    let mut cases = vec![
        table(&tr(&(around(&own()) + &other()))),
        table(&tr(&(custom(&own()) + &other()))),
        table(&around(&tr(&(own() + &other())))),
        table(&ins(&tr(&(own() + &other())))),
        around(&table(&tr(&(own() + &other())))),
        custom(&table(&tr(&(own() + &other())))),
        table(&tr(&(tc("", &around(&ada())) + &other()))),
        table(&tr(&(tc("", &custom(&ada())) + &other()))),
        table(&tr(&(tc("", &(inner() + &p(""))) + &other()))),
        table(&tr(&(tc("", &(ada() + &inner() + &p(""))) + &other()))),
        table(&row(r#"<w:ins w:id="1" w:author="A"/>"#, own() + &other())),
        table(&row(r#"<w:del w:id="1" w:author="A"/>"#, own() + &other())),
    ];
    let merged = [
        r#"<w:gridSpan w:val="2"/>"#,
        r#"<w:gridSpan w:val="x"/>"#,
        r#"<w:vMerge w:val="restart"/>"#,
        "<w:vMerge/>",
        r#"<w:hMerge w:val="restart"/>"#,
        r#"<w:cellIns w:id="1" w:author="A"/>"#,
        r#"<w:cellDel w:id="1" w:author="A"/>"#,
        r#"<w:cellMerge w:id="1" w:author="A" w:vMerge="cont"/>"#,
    ];
    cases.extend(merged.map(|props| table(&tr(&(tc(props, &ada()) + &other())))));
    for body in cases {
        let (_, doc) = open(&fixture::package(&(body.clone() + &p(""))));
        assert_eq!(values(&doc), [""; 0], "{body}");
    }
    // One such cell is no reason for the others not to have theirs.
    let mixed = table(&(around(&tr(&(own() + &other()))) + &tr(&(around(&own()) + &own()))));
    let (_, doc) = open(&fixture::package(&(mixed + &p(""))));
    assert_eq!(values(&doc), ["Ada"]);
    // And none is one unless that is asked for.
    let doc = quill_formats::docx::read(&cell_form(PLAIN)).unwrap();
    assert!(doc.controls_in_text().is_empty());
}

/// A control that Quill keeps as it is: its text comes from another part.
const BOUND: &str = r#"<w:sdt><w:sdtPr><w:id w:val="40"/><w:dataBinding w:xpath="/a" w:storeItemID="{1}"/><w:text/></w:sdtPr><w:sdtContent><w:r><w:t>Bound</w:t></w:r></w:sdtContent></w:sdt>"#;

/// What people have in one file: fields of a form, one of them locked and one in a
/// table, a bookmark that is around some of the same letters, a paragraph with
/// both, a control that Quill leaves alone, and a part that it does not know.
fn mixed() -> Vec<u8> {
    let field =
        |n: u32, more: &str| control(&format!(r#"<w:id w:val="{n}"/>{more}<w:text/>"#), &t("Ada"));
    let held = |id: u32| {
        format!(
            r#"<w:bookmarkStart w:id="{id}" w:name="b{id}"/><w:r><w:t>AA</w:t></w:r><w:bookmarkEnd w:id="{id}"/><w:r><w:t>A.</w:t></w:r>"#
        )
    };
    let lock = r#"<w:lock w:val="contentLocked"/>"#;
    let body = [
        p(&(t("Name:") + &field(1, "") + &t(";") + &field(2, lock))),
        p(&t("Some prose.")),
        p(&held(8)),
        table(&tr(
            &(tc("", &p(&field(3, ""))) + &tc("", &p(&(t("Ada") + BOUND))))
        )),
        p(&(held(9) + &field(4, "") + BOUND)),
        p(&t("End")),
    ];
    let bytes = fixture::package(&body.concat());
    assert!(parts(&bytes).contains_key("customXml/item7.xml"));
    bytes
}

fn replace(doc: &mut Document, para: usize, (from, to): (usize, usize), text: &str) {
    support::put(doc, para, (from, to), text);
    assert_eq!(doc.take_refusal(), None);
}

/// An edit, and what it makes of the main part.
type Act = (fn(&mut Document), fn(&str) -> String);

/// The edits of `mixed`, each in a part of the text of its own.
const ACTS: [Act; 6] = [
    (
        |doc| fill(doc, 0, "Grace"),
        |xml| {
            let own = r#"<w:id w:val="1"/><w:text/></w:sdtPr><w:sdtContent><w:r><w:t>"#;
            xml.replacen(&format!("{own}Ada"), &format!("{own}Grace"), 1)
        },
    ),
    (
        |doc| replace(doc, 1, (4, 4), "!"),
        |xml| xml.replacen("Some prose", "Some! prose", 1),
    ),
    (
        |doc| replace(doc, 2, (1, 2), ""),
        |xml| xml.replacen("<w:t>AA</w:t>", "<w:t>A</w:t>", 1),
    ),
    (
        |doc| fill(doc, 2, "Lin"),
        |xml| {
            let own = r#"<w:id w:val="3"/><w:text/></w:sdtPr><w:sdtContent><w:r><w:t>"#;
            xml.replacen(&format!("{own}Ada"), &format!("{own}Lin"), 1)
        },
    ),
    (
        |doc| {
            let last = doc
                .main
                .paras
                .iter()
                .rposition(|p| p.text.starts_with("AAA."));
            replace(doc, last.unwrap(), (0, 1), "");
        },
        |xml| {
            let at = xml.rfind("<w:t>AA</w:t>").unwrap();
            [
                &xml[..at],
                "<w:t>A</w:t>",
                &xml[at + "<w:t>AA</w:t>".len()..],
            ]
            .concat()
        },
    ),
    (
        |doc| fill(doc, 3, "Bo"),
        |xml| {
            let own = r#"<w:id w:val="4"/><w:text/></w:sdtPr><w:sdtContent><w:r><w:t>"#;
            xml.replacen(&format!("{own}Ada"), &format!("{own}Bo"), 1)
        },
    ),
];

fn after(bytes: &[u8], acts: &[usize]) -> Parts {
    let mut all = parts(bytes);
    let main = all.get_mut(MAIN).unwrap();
    for &k in acts {
        let next = ACTS[k].1(main);
        assert_ne!(next, *main, "{k}");
        *main = next;
    }
    all
}

/// Any three edits, in any order, come to the same file saved once or one by one,
/// which is the file with those three changes and no other.
#[test]
fn edits_of_all_kinds_are_saved_in_any_order() {
    let bytes = mixed();
    let mut done = 0;
    for n in 0..ACTS.len().pow(3) {
        let acts = [n / 36, n / 6 % 6, n % 6];
        if acts[0] == acts[1] || acts[1] == acts[2] || acts[0] == acts[2] {
            continue;
        }
        let (mut source, mut doc) = open(&bytes);
        for (n, &k) in acts.iter().enumerate() {
            ACTS[k].0(&mut doc);
            let want = after(&bytes, &acts[..=n]);
            assert_eq!(save(&mut source, &doc), want, "{acts:?}");
        }
        // Opened again it takes another edit, and that alone is new.
        let (mut again, mut other) = open(source.bytes());
        assert!(other.main == doc.main && other.has_same_controls(&doc));
        let k = (0..ACTS.len())
            .find(|k| !acts.contains(k) && *k != 4)
            .unwrap();
        ACTS[k].0(&mut other);
        assert_eq!(save(&mut again, &other), after(source.bytes(), &[k]));
        done += 1;
    }
    assert_eq!(done, 6 * 5 * 4);
}

/// The same with one save at the end.
#[test]
fn one_save_has_all_that_was_done() {
    let bytes = mixed();
    for acts in [
        [0, 2, 3],
        [3, 2, 0],
        [5, 4, 1],
        [4, 5, 0],
        [1, 3, 5],
        [5, 3, 1],
    ] {
        let (mut source, mut doc) = open(&bytes);
        for k in acts {
            ACTS[k].0(&mut doc);
        }
        assert_eq!(save(&mut source, &doc), after(&bytes, &acts), "{acts:?}");
        // Undo of the last one after the save, and then one more edit.
        doc.undo().unwrap();
        let k = (0..ACTS.len())
            .find(|k| !acts.contains(k) && *k != 4)
            .unwrap();
        ACTS[k].0(&mut doc);
        let want = after(&bytes, &[acts[0], acts[1], k]);
        assert_eq!(save(&mut source, &doc), want, "{acts:?} {k}");
        doc.undo().unwrap();
        assert_eq!(save(&mut source, &doc), after(&bytes, &acts[..2]));
        doc.undo().unwrap();
        doc.undo().unwrap();
        assert_eq!(save(&mut source, &doc), parts(&bytes), "{acts:?}");
    }
}

/// A letter comes back in a bookmark, and then the field in the same paragraph has
/// another value, or the other way around.
#[test]
fn a_field_and_a_bookmark_of_one_paragraph_go_on_after_undo() {
    let bytes = mixed();
    let of = |doc: &Document| {
        let mut all = doc.main.paras.iter();
        all.rposition(|p| p.text.starts_with("AAA.")).unwrap()
    };
    for first in ["bookmark", "field"] {
        let (mut source, mut doc) = open(&bytes);
        let i = of(&doc);
        match first {
            "bookmark" => replace(&mut doc, i, (1, 2), ""),
            _ => fill(&mut doc, 3, "Bo"),
        }
        save(&mut source, &doc);
        doc.undo().unwrap();
        // Beside the bookmark, and the value.
        replace(&mut doc, i, (2, 3), "");
        fill(&mut doc, 3, "Lin");
        let want = {
            let mut all = after(&bytes, &[5]);
            let main = all.get_mut(MAIN).unwrap();
            *main = main.replace(">Bo<", ">Lin<");
            let at = main.rfind("<w:t>A.</w:t>").unwrap();
            main.replace_range(at..at + "<w:t>A.</w:t>".len(), "<w:t>.</w:t>");
            all
        };
        let saved = patched(&source, &doc, 0);
        assert_eq!(saved.map(|bytes| parts(&bytes)), Ok(want), "{first}");
    }
}

/// What Quill does not know stays when a field beside it is filled, and typing over it
/// is not saved as if it could be.
#[test]
fn a_control_that_is_not_known_stays_beside_a_field() {
    let bytes = mixed();
    let (source, mut doc) = open(&bytes);
    let i = doc
        .main
        .paras
        .iter()
        .rposition(|p| p.text.ends_with("Bound"))
        .unwrap();
    let len = doc.main.paras[i].text.len();
    replace(&mut doc, i, (len - 5, len), "Mine");
    assert!(patched(&source, &doc, 0).is_err());
}
