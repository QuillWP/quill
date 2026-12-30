//! Where a link of a .docx goes that names a relationship, a place, or both, and
//! what a save keeps of the names that links and fields go by.

#[allow(dead_code)]
#[path = "support/letters.rs"]
mod letters;

use letters::{MAIN, edit, find, fixture, open, parts};
use quill_core::StoryId;
use quill_formats::docx::patch::patched;
use quill_formats::docx::source::DocxSource;
use quill_formats::{docx, native, zip};

const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const WORDS: [&str; 3] = ["Both", "Alone", "Local"];
const CHAPTER: &str = r#"<w:p><w:bookmarkStart w:id="4" w:name="Chapter"/><w:r><w:t>Chapter</w:t></w:r><w:bookmarkEnd w:id="4"/></w:p>"#;
const LAST: &str = "<w:p><w:r><w:t>Edit this.</w:t></w:r></w:p>";

/// `body` with the relationship "own" to `target`.
fn package(body: &str, target: &str) -> Vec<u8> {
    let bytes = fixture::package(body);
    let from = zip::Archive::open(&bytes).unwrap();
    let mut to = zip::Writer::new(0);
    for name in from.names() {
        let mut data = from.read(name).unwrap().unwrap();
        if name == "word/_rels/document.xml.rels" {
            let own = format!(
                r#"<Relationship Id="own" Type="{R}/hyperlink" Target="{target}" TargetMode="External"/></Relationships>"#
            );
            let xml = String::from_utf8(data).unwrap();
            data = xml.replace("</Relationships>", &own).into_bytes();
        }
        to.add(name, &data);
    }
    to.finish()
}

/// A link with a relationship and a place, one with each alone, the place, and a
/// paragraph to edit.
fn linked(target: &str) -> Vec<u8> {
    let link = |says: &str, word: &str| {
        format!("<w:p><w:hyperlink {says}><w:r><w:t>{word}</w:t></w:r></w:hyperlink></w:p>")
    };
    let own = format!(r#"xmlns:q="{R}" q:id="own""#);
    let links = [
        link(&format!(r#"{own} w:anchor="Chapter""#), WORDS[0]),
        link(&own, WORDS[1]),
        link(r#"w:anchor="Chapter""#, WORDS[2]),
    ];
    package(&(links.concat() + CHAPTER + LAST), target)
}

/// Where each of the words goes.
fn urls(doc: &quill_core::Document) -> [Option<String>; 3] {
    WORDS.map(|word| {
        let at = find(doc, StoryId::Main, word);
        let link = doc.main.paras[at.para].chp_of_char(at.offset).link;
        quill_core::link::get(link).map(|link| link.url.clone())
    })
}

/// An address with a place of its own goes there. Word writes one without, and the
/// place beside it, so that is then part of the address.
#[test]
fn a_place_in_the_address_comes_before_one_beside_it() {
    let manual = "https://example.invalid/manual";
    for (target, both) in [
        (format!("{manual}#original"), format!("{manual}#original")),
        (format!("{manual}#"), format!("{manual}#")),
        (manual.to_string(), format!("{manual}#Chapter")),
    ] {
        let bytes = linked(&target);
        let doc = docx::read(&bytes).unwrap();
        let want = [Some(both), Some(target.clone()), None];
        assert_eq!(urls(&doc), want);
        // An edit somewhere else leaves every link as it is written.
        let (source, mut doc) = open(bytes.clone());
        let at = find(&doc, StoryId::Main, "this.");
        edit(&mut doc, StoryId::Main, at, (0, "n"));
        let saved = patched(&source, &doc, 0).unwrap().into_owned();
        let (was, mut is) = (parts(&bytes), parts(&saved));
        let main = is.get_mut(MAIN).unwrap();
        *main = main.replacen("nthis", "this", 1);
        assert_eq!(is, was);
        assert_eq!(urls(&docx::read(&saved).unwrap()), want);
        // A recovery file and a file written anew go to the same places.
        let back = native::read(&native::write_owned(doc.clone(), 0)).unwrap();
        assert_eq!(urls(&back), want);
        assert_eq!(urls(&docx::read(&docx::write(&doc, 0)).unwrap()), want);
    }
}

/// A link whose relationship is not there does not go to the place instead, and
/// a place alone is no address.
#[test]
fn a_link_to_nothing_known_goes_nowhere() {
    let missing = r#"xmlns:q="http://schemas.openxmlformats.org/officeDocument/2006/relationships" q:id="gone" w:anchor="Chapter""#;
    for says in [missing, r#"w:anchor="Chapter""#, r#"w:anchor="Gone""#] {
        let link =
            format!("<w:p><w:hyperlink {says}><w:r><w:t>Both</w:t></w:r></w:hyperlink></w:p>");
        let bytes = package(&(link + CHAPTER + LAST), "https://example.invalid/");
        let doc = docx::read(&bytes).unwrap();
        let at = find(&doc, StoryId::Main, "Both");
        assert_eq!(doc.main.paras[at.para].chp_of_char(0).link, 0, "{says}");
        // A save that writes all of it anew would lose the link.
        assert!(!DocxSource::new(bytes).survives_rewrite());
    }
}

/// Names that fields and links go by, and two bookmarks of one name, of which the
/// first counts: an edit elsewhere leaves them all, and what the fields showed.
#[test]
fn names_that_fields_go_by_are_kept() {
    let run = |inside: &str| format!("<w:r>{inside}</w:r>");
    let mark = |kind: &str| run(&format!(r#"<w:fldChar w:fldCharType="{kind}"/>"#));
    let instr = |text: &str| {
        run(&format!(
            r#"<w:instrText xml:space="preserve">{text}</w:instrText>"#
        ))
    };
    let field = |said: &[&str], shown: &str| {
        let said: String = said.iter().map(|text| instr(text)).collect();
        let shown = run(&format!("<w:t>{shown}</w:t>"));
        let inside = [mark("begin"), said, mark("separate"), shown, mark("end")];
        format!("<w:p>{}</w:p>", inside.concat())
    };
    let twin = CHAPTER
        .replace(r#"w:id="4""#, r#"w:id="5""#)
        .replace(">Chapter<", ">Second<");
    let fields = [
        field(&[" REF Chapter \\h "], "Chapter"),
        field(&[" Chapter "], "Chapter"),
        field(&[" PAGE", "REF Cha", "pter \\h "], "1"),
        field(&[" NOTEREF Chapter \\h "], "1"),
        field(&[" = Chapter + 1 "], "2"),
    ];
    let link =
        r#"<w:p><w:hyperlink w:anchor="Chapter"><w:r><w:t>Local</w:t></w:r></w:hyperlink></w:p>"#;
    for twins in [false, true] {
        let twin = if twins { twin.as_str() } else { "" };
        let body = fields.concat() + link + CHAPTER + twin + LAST;
        let bytes = fixture::package(&body);
        let (source, mut doc) = open(bytes.clone());
        let at = find(&doc, StoryId::Main, "this.");
        edit(&mut doc, StoryId::Main, at, (0, "n"));
        let saved = patched(&source, &doc, 0).unwrap().into_owned();
        let (was, mut is) = (parts(&bytes), parts(&saved));
        let main = is.get_mut(MAIN).unwrap();
        *main = main.replacen("nthis", "this", 1);
        assert_eq!(is, was);
        // Nor would a file written anew keep them, so that is not done unasked.
        assert!(!source.survives_rewrite());
        // Of two with one name neither is followed.
        let mut again = docx::read(&bytes).unwrap();
        again.keep_in_bounds();
        let count = DocxSource::new(bytes).identify_with_bookmarks(&mut again);
        assert_eq!(count, usize::from(twin.is_empty()));
    }
}
