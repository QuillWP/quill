//! Citations in a save. A document numbers them in the order they came to it
//! and a file in the order it has them, so the numbers change when one goes
//! though the others stay. A save therefore numbers each by what it cites.
//! Which of two that cite the same is which, the letters say (see `align`).

use super::align;
use super::headers::{ENDNOTES, MAIN, NOTES};
use super::source::{DocxSource, Holds, SourceMap};
use super::sources::parse_citation;
use crate::xml::{self, Element};
use quill_core::control::Lock;
use quill_core::para::chars;
use quill_core::sources::Citation;
use quill_core::{Document, Paragraph};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;

/// Give citations that cite the same the same number, in this and every other
/// document. They stay as they are if two that differ would have one number:
/// then they are not those of any other document.
pub(super) fn number_by_content(doc: &mut Document) {
    if doc.citations.is_empty() {
        return;
    }
    let mut numbered: HashMap<u32, Citation> = HashMap::new();
    let mut numbers = HashMap::new();
    for (id, citation) in &doc.citations {
        let number = number(citation);
        let there = numbered.entry(number).or_insert_with(|| citation.clone());
        if there != citation {
            return;
        }
        numbers.insert(*id, number);
    }
    doc.each_paragraph_mut(&mut |para| {
        for (at, id) in marks(para) {
            // One that is nowhere cites nothing.
            let number = numbers.get(&id).copied().unwrap_or(0);
            let end = at + chars::CITATION.len_utf8();
            para.format_range(at, end, &mut |look| look.object = number);
        }
    });
    doc.citations = numbered;
}

fn number(citation: &Citation) -> u32 {
    let mut hasher = DefaultHasher::new();
    citation.hash(&mut hasher);
    // Zero is no citation.
    (hasher.finish() as u32).max(1)
}

/// Where each citation of `para` is, and its number.
fn marks(para: &Paragraph) -> Vec<(usize, u32)> {
    let all = para.text.match_indices(chars::CITATION);
    all.map(|(at, _)| (at, para.chp_of_char(at).object))
        .collect()
}

/// A citation of a file: its paragraph, and its place in that.
type Place = (usize, usize);

/// Which citations of `old` are not in `new`, both numbered by what they cite.
/// None if more than that is different, or if the letters do not say which
/// ones they are.
fn gone(old: &[Paragraph], new: &[Paragraph]) -> Option<Vec<Place>> {
    let all = |paras: &[Paragraph]| -> Vec<(Place, u32)> {
        let paras = paras.iter().enumerate();
        paras
            .flat_map(|(i, para)| marks(para).into_iter().map(move |(at, id)| ((i, at), id)))
            .collect()
    };
    let (was, is) = (all(old), all(new));
    if was.iter().map(|(_, id)| id).eq(is.iter().map(|(_, id)| id)) {
        return Some(Vec::new());
    }
    if !align::are_known(old) || !align::are_known(new) {
        return None;
    }
    let letter = |paras: &[Paragraph], (i, at): Place| paras[i].identity.numbers().nth(at);
    let mut stayed = is.iter().peekable();
    let mut gone = Vec::new();
    for (place, id) in was {
        let is_it =
            |(at, other): &&(Place, u32)| *other == id && letter(new, *at) == letter(old, place);
        if stayed.next_if(is_it).is_none() {
            gone.push(place);
        }
    }
    // One that is left is new, back, or in another place.
    stayed.next().is_none().then_some(gone)
}

/// Whether `doc` has the citations that `was`, which `source` has, does, but
/// for some that can go from the file as a whole, if any can. Both are numbered by what
/// they cite, and have the letters that are known.
pub(super) fn are_the_same_or_gone(
    source: &DocxSource,
    was: &Document,
    (main, notes): (&[Paragraph], &[Paragraph]),
    some_can_go: bool,
) -> bool {
    let texts = [
        (&was.main.paras, main, &[MAIN][..]),
        (&was.notes.paras, notes, &[NOTES, ENDNOTES][..]),
    ];
    texts.into_iter().all(|(old, new, parts)| {
        let Some(gone) = gone(old, new) else {
            return false;
        };
        if gone.is_empty() || !some_can_go {
            return gone.is_empty();
        }
        // Each is in one of the parts.
        let turned = parts
            .iter()
            .map(|part| source.turned_to(*part, source.bytes().to_vec()));
        let turned: Vec<DocxSource> = turned.collect();
        gone.into_iter().all(|(i, at)| {
            let citation = was.citation(old[i].chp_of_char(at).object);
            let mut maps = turned.iter().filter_map(|source| source.map().ok());
            citation.is_some_and(|citation| maps.any(|map| can_go(map, (i, at), citation)))
        })
    })
}

/// Whether the citation at a place in `map` is all of a piece of the file,
/// which holds nothing else and may be taken out.
fn can_go(map: &SourceMap, place: Place, citation: &Citation) -> bool {
    whole(map, place, citation).is_some()
}

/// The bytes of that piece. None if it cannot go.
fn whole(map: &SourceMap, (i, at): Place, citation: &Citation) -> Option<Range<usize>> {
    let Some(Ok(span)) = map.paragraphs().get(i) else {
        return None;
    };
    let mut end = 0;
    let piece = span.pieces.iter().find(|piece| {
        let start = end;
        end += piece.decoded(map.xml()).map_or(0, |text| text.len());
        start <= at && at < end
    });
    let is_alone = |shows: &str| shows.chars().eq([chars::CITATION]);
    let piece = piece.filter(|piece| piece.holds == Holds::Stretch && is_alone(&piece.shows))?;
    let instruction = instruction(map.xml().get(piece.text.clone())?)?;
    (parse_citation(&instruction)? == *citation).then(|| piece.text.clone())
}

/// Where the only citation of the notes of `was` that is not in `notes` stands
/// in `map`, the part of the file that it is in, if it can go from there. Both
/// are as `are_the_same_or_gone` has them.
pub(super) fn only_one_gone(
    map: &SourceMap,
    was: &Document,
    notes: &[Paragraph],
) -> Option<Range<usize>> {
    let old = &was.notes.paras;
    let gone = gone(old, notes)?;
    let [(i, at)] = gone[..] else {
        return None;
    };
    whole(map, (i, at), was.citation(old[i].chp_of_char(at).object)?)
}

/// The instruction of the only field in `xml`, some elements of a paragraph,
/// if they are just its runs or those in a control for a citation. None if
/// either is locked, or there is anything in them that Quill does not know.
fn instruction(xml: &str) -> Option<String> {
    let all = xml::parse(format!("<all>{xml}</all>").as_bytes()).ok()?;
    let mut elements = all.elements();
    match (elements.next(), elements.next()) {
        (Some(control), None) if control.name == "sdt" => {
            let props = control.child("sdtPr")?;
            let is_known = |e: &Element| match e.name.as_str() {
                "id" | "citation" | "alias" | "tag" | "rPr" => true,
                "lock" => Lock::of(e.attr("val")).is_open(),
                _ => false,
            };
            let is_whole = props.child("citation").is_some()
                && props.elements().all(is_known)
                && control.children_named("sdtContent").count() == 1
                && control
                    .elements()
                    .all(|e| matches!(&*e.name, "sdtPr" | "sdtEndPr" | "sdtContent"));
            is_whole.then(|| field_in(control.child("sdtContent")?))?
        }
        _ => field_in(&all),
    }
}

/// The same for what is in `runs`: one field from its beginning to its end.
fn field_in(runs: &Element) -> Option<String> {
    let mut instruction = String::new();
    // The kinds of mark there were.
    let mut marks: Vec<&str> = Vec::new();
    for run in runs.elements() {
        match run.name.as_str() {
            "r" => {}
            "proofErr" => continue,
            _ => return None,
        }
        for e in run.elements() {
            match (e.name.as_str(), &marks[..]) {
                ("rPr", _) => {
                    let is_change = |e: &Element| matches!(&*e.name, "ins" | "del" | "rPrChange");
                    if e.elements().any(is_change) {
                        return None;
                    }
                }
                ("fldChar", before) => {
                    let kind = e.attr("fldCharType")?;
                    let is_next = matches!(
                        (before, kind),
                        ([], "begin")
                            | (["begin"], "separate" | "end")
                            | (["begin", "separate"], "end")
                    );
                    let locked = e.attr("fldLock");
                    let is_locked = locked.is_some_and(|v| !matches!(v, "0" | "false" | "off"));
                    if !is_next || is_locked || e.elements().next().is_some() {
                        return None;
                    }
                    marks.push(kind);
                }
                ("instrText", ["begin"]) => instruction += &e.text(),
                ("t" | "lastRenderedPageBreak", ["begin", "separate"]) => {}
                ("noBreakHyphen" | "softHyphen" | "tab", ["begin", "separate"]) => {}
                _ => return None,
            }
        }
    }
    (marks.last() == Some(&"end")).then_some(instruction)
}

#[cfg(test)]
mod tests {
    use super::*;
    use quill_core::Position;
    use quill_core::StoryId;
    use quill_core::sources::CitationEntry;

    const FIELD: &str = r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> CITATION </w:instrText></w:r><w:r><w:instrText>A </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>(A)</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#;

    fn control(props: &str, content: &str) -> String {
        format!("<w:sdt><w:sdtPr>{props}</w:sdtPr><w:sdtContent>{content}</w:sdtContent></w:sdt>")
    }

    #[test]
    fn only_one_whole_field_that_is_not_locked_can_go() {
        let word = r#"<w:id w:val="1"/><w:citation/>"#;
        let is = |xml: &str| instruction(xml);
        assert_eq!(is(FIELD).as_deref(), Some(" CITATION A "));
        assert_eq!(is(&control(word, FIELD)).as_deref(), Some(" CITATION A "));
        let begin = r#"w:fldCharType="begin""#;
        let run = "<w:r><w:t>see </w:t></w:r>";
        let refused = [
            FIELD.replace(begin, r#"w:fldCharType="begin" w:fldLock="1""#),
            FIELD.replace(begin, r#"w:fldCharType="begin" w:fldLock="true""#),
            // More than the field, or less.
            format!("{run}{FIELD}"),
            format!("{FIELD}{run}"),
            format!("{FIELD}{FIELD}"),
            FIELD.replace(r#""end""#, r#""separate""#),
            FIELD.replace("<w:t>(A)</w:t>", FIELD),
            FIELD.replace("<w:t>", r#"<w:drawing/><w:t>"#),
            FIELD.replace("<w:r><w:t>", r#"<w:bookmarkStart w:id="1"/><w:r><w:t>"#),
            format!("<w:ins>{FIELD}</w:ins>"),
            // Controls that are more than Word's own.
            control(r#"<w:id w:val="1"/>"#, FIELD),
            control(&format!(r#"{word}<w:lock w:val="sdtLocked"/>"#), FIELD),
            control(&format!("{word}<w:dataBinding/>"), FIELD),
            control(word, &format!("{run}{FIELD}")),
            control(word, &control(word, FIELD)),
            format!("{0}{0}", control(word, FIELD)),
        ];
        for xml in refused {
            assert_eq!(is(&xml), None, "{xml}");
        }
    }

    /// A text with citations of `tags`, one after another, with letters that
    /// are known if `known`.
    fn citing(tags: &[&str], known: bool) -> Document {
        let mut doc = Document::new();
        for tag in tags {
            let at = Position::new(0, doc.main.paras[0].text.len());
            let look = doc.main.paras[0].chp_at(at.offset);
            let entries = vec![CitationEntry::new(tag)];
            doc.insert_citation(at, look, Citation { entries }).unwrap();
        }
        if known {
            doc.identify_text();
        }
        number_by_content(&mut doc);
        doc
    }

    fn without(doc: &Document, k: usize) -> Document {
        let mut doc = doc.clone();
        let len = chars::CITATION.len_utf8();
        let at = |k| Position::new(0, k * len);
        doc.delete(StoryId::Main, at(k), at(k + 1));
        doc
    }

    #[test]
    fn the_letters_say_which_of_two_the_same_went() {
        let doc = citing(&["A", "A", "B", "A"], true);
        assert_eq!(doc.citations.len(), 2);
        let len = chars::CITATION.len_utf8();
        for k in 0..4 {
            let found = gone(&doc.main.paras, &without(&doc, k).main.paras);
            assert_eq!(found, Some(vec![(0, k * len)]));
        }
        assert_eq!(gone(&doc.main.paras, &doc.main.paras), Some(vec![]));
        // Nobody can tell when the letters are not known.
        let doc = citing(&["A", "A"], false);
        assert_eq!(gone(&doc.main.paras, &without(&doc, 0).main.paras), None);
    }

    #[test]
    fn what_came_changed_or_moved_is_more_than_gone() {
        let doc = citing(&["A", "B"], true);
        let fewer = without(&doc, 0);
        // One that came back, and the same citations the other way around.
        assert_eq!(gone(&fewer.main.paras, &doc.main.paras), None);
        let other = citing(&["B", "A"], true);
        assert_eq!(gone(&doc.main.paras, &other.main.paras), None);
        // The mark is the same one, but it cites something else.
        let mut changed = doc.clone();
        let c = CitationEntry::new("C");
        changed.citations.insert(9, Citation { entries: vec![c] });
        let len = chars::CITATION.len_utf8();
        changed.main.paras[0].format_range(0, len, &mut |look| look.object = 9);
        number_by_content(&mut changed);
        assert_eq!(gone(&doc.main.paras, &changed.main.paras), None);
    }
}
