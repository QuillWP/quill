//! Another address for a link of the main text. A file names an address once
//! and any number of its links can use that, so it is left alone: the one link
//! that changed is pointed to a new relationship. This does so for one whole
//! `w:hyperlink` to a web page, when nothing else is different. The letters
//! say which it is, not its words or where it went.

use super::changes;
use super::elements::values;
use super::namespaces::is_relationships;
use super::package::{Package, Relationship, Target};
use super::parts::add_link;
use super::patch::{settled, spliced_in, written};
use super::restored::{are_the_very_same_beside, known};
use super::source::{DocxSource, ParagraphSpan, SourceMap};
use quick_xml::events::Event;
use quick_xml::name::QName;
use quick_xml::{NsReader, Reader};
use quill_core::link::{self, Link};
use quill_core::{Document, Paragraph};
use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

/// The package of `source` with one link of the main text going where it does
/// in `doc`. None if that is not all that changed, or it is not certain.
pub(super) fn relinked(source: &DocxSource, doc: &Document, secs: u64) -> Option<Vec<u8>> {
    let (was, is) = before_and_now(source, doc)?;
    with_address(source, (&was, &is), secs)
}

/// The document in `source` and `doc` as it would be in a file, both with their
/// letters known. None if there are tracked changes, or the notes, headers and
/// footers are not the very same.
pub(super) fn before_and_now(source: &DocxSource, doc: &Document) -> Option<(Document, Document)> {
    if doc.props.track_changes || changes::has_any(doc) {
        return None;
    }
    let was = known(source, &doc.fonts)?;
    let is = settled(doc, &was.styles.numbering, source.lists());
    are_the_very_same_beside(&was, &is).then_some((was, is))
}

/// The same as `relinked`, from what `before_and_now` gives.
pub(super) fn with_address(
    source: &DocxSource,
    (was, doc): (&Document, &Document),
    secs: u64,
) -> Option<Vec<u8>> {
    let map = source.map().ok()?;
    let changed = Changed::of(&was.main.paras, &doc.main.paras)?;
    let span = map.paragraphs().get(changed.para)?.as_ref().ok()?;
    let tag = wrapper(map, span, &changed.text)?;
    let (id, at) = relationship_id(map.xml(), &tag)?;
    let package = map.package();
    let there = package.relationship(&package.main().name, &id)?;
    if !is_to(there, &changed.was.url) {
        return None;
    }
    let mut parts = map.parts();
    let new = unused_id(package, map.xml())?;
    let links = parts.beside.get_mut(&package.links_of_main()?.name)?;
    *links = add_link(links, (&new, &there.kind), &changed.is.url)?;
    parts.main = spliced_in(map, vec![(at, new)])?;
    written((source, map), &parts, doc, secs)
}

/// Whether a save that made `new` of `old` did no more than `relinked` does: one
/// link names a relationship that is new, with nothing else added or changed.
pub(super) fn only_relinked(old: &SourceMap, new: &SourceMap) -> bool {
    is_relinked(old, new).is_some()
}

fn is_relinked(old: &SourceMap, new: &SourceMap) -> Option<()> {
    let (was, is) = (old.package(), new.package());
    let main = &is.main().name;
    let links = &is.links_of_main()?.name;
    let (old_links, new_links) = (old.beside().get(links)?, new.beside().get(links)?);
    if old_links == new_links {
        return None;
    }
    let mut both = old.xml().bytes().zip(new.xml().bytes());
    let at = both.position(|(a, b)| a != b)?;
    let (old_id, old_at) = relationship_id(old.xml(), &link_at(old, at)?)?;
    let (new_id, new_at) = relationship_id(new.xml(), &link_at(new, at)?)?;
    let has_same_around = old.xml()[..old_at.start] == new.xml()[..new_at.start]
        && old.xml()[old_at.end..] == new.xml()[new_at.end..];
    let there = is.relationship(main, &new_id)?;
    let Target::External(url) = &there.target else {
        return None;
    };
    let is_new = was.relationship(main, &new_id).is_none()
        && was.relationship(main, &old_id)?.kind == there.kind
        && add_link(old_links, (&new_id, &there.kind), url)? == *new_links;
    let has_same_beside = old.beside().len() == new.beside().len()
        && old
            .beside()
            .iter()
            .all(|(name, part)| name == links || new.beside().get(name) == Some(part));
    (has_same_around && is_new && has_same_beside).then_some(())
}

/// The start tag of a link that is around `at` in the main part.
fn link_at(map: &SourceMap, at: usize) -> Option<Range<usize>> {
    let paragraphs = map
        .paragraphs()
        .iter()
        .filter_map(|span| span.as_ref().ok());
    let mut tags = paragraphs
        .flat_map(|span| &span.pieces)
        .filter_map(|piece| piece.run.link.as_ref());
    tags.find(|tag| tag.contains(&at)).cloned()
}

/// The text that has another address now.
struct Changed {
    para: usize,
    text: Range<usize>,
    was: Arc<Link>,
    is: Arc<Link>,
}

impl Changed {
    /// None if there is more to it than that, or `new` has other letters.
    fn of(old: &[Paragraph], new: &[Paragraph]) -> Option<Changed> {
        let is_same_text = |(a, b): (&Paragraph, &Paragraph)| {
            a.identity.fits(a.text.len()) && a.identity.is_same(&b.identity) && a.text == b.text
        };
        if old.len() != new.len() || !old.iter().zip(new).all(is_same_text) {
            return None;
        }
        let mut differ = (0..old.len()).filter(|&i| old[i] != new[i]);
        let (Some(para), None) = (differ.next(), differ.next()) else {
            return None;
        };
        let (old, new) = (&old[para], &new[para]);
        let look = |p: &Paragraph, at: usize| p.chp_of_char(at).link;
        // A look can only change where a run of either begins.
        let starts = |p: &Paragraph| p.run_bounds().map(|(s, _, _)| s).collect::<Vec<_>>();
        let ends = |p: &Paragraph| p.run_bounds().map(|(_, e, _)| e).collect::<Vec<_>>();
        let mut starts = [starts(old), starts(new)].concat().into_iter();
        let start = starts
            .by_ref()
            .filter(|&at| look(old, at) != look(new, at))
            .min()?;
        let (was, is) = (look(old, start), look(new, start));
        let goes_on = |at: &usize| *at > start && (look(old, *at), look(new, *at)) != (was, is);
        let mut edges = [ends(old), ends(new)].concat();
        edges.retain(|at| *at == old.text.len() || goes_on(at));
        let end = edges.into_iter().min()?;
        let mut relinked = old.clone();
        relinked.format_range(start, end, &mut |look| look.link = is);
        let (was, is) = (link::get(was)?, link::get(is)?);
        // How it opens and its colors are not in the relationship.
        let goes_elsewhere = Link {
            url: is.url.clone(),
            ..(*was).clone()
        };
        let is_all = relinked == *new && goes_elsewhere == *is && is_web_address(&is.url);
        is_all.then_some(Changed {
            para,
            text: start..end,
            was,
            is,
        })
    }
}

/// Whether `url` is an address of a web page that every program takes as one:
/// Word does not open a file with an address that it cannot read.
fn is_web_address(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    let odd = |c: char| c.is_whitespace() || c.is_control() || r#""<>\^`{|}"#.contains(c);
    let mut escapes = url.split('%').skip(1);
    let is_hex = |rest: &str| {
        let digits = rest.as_bytes().get(..2);
        digits.is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit))
    };
    let is_web = |name| scheme.eq_ignore_ascii_case(name);
    (is_web("https") || is_web("http"))
        && rest.starts_with(char::is_alphanumeric)
        && has_good_port(rest)
        && !url.contains(odd)
        && url.matches('#').count() <= 1
        && escapes.all(is_hex)
}

/// Whether the port in `rest`, an address without its scheme, is one that there
/// can be, if it has any. A colon in the path or after it is no port.
fn has_good_port(rest: &str) -> bool {
    let site = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // A name to sign in with can have a colon too.
    let host = site.rsplit('@').next().unwrap_or_default();
    let is_port = |port: &str| {
        port.bytes().all(|digit| digit.is_ascii_digit()) && port.parse::<u16>().is_ok()
    };
    match host.split_once(':') {
        Some((name, port)) => !name.is_empty() && is_port(port),
        None => !host.is_empty(),
    }
}

/// Whether `there` is a link to the page at `url`.
fn is_to(there: &Relationship, url: &str) -> bool {
    let is_link = there.kind.rsplit('/').next() == Some("hyperlink");
    is_link && matches!(&there.target, Target::External(own) if own == url) && is_web_address(url)
}

/// The start tag of the link that `text` of the paragraph is all of, if there
/// are only words in it and nothing else is around it.
fn wrapper(map: &SourceMap, span: &ParagraphSpan, text: &Range<usize>) -> Option<Range<usize>> {
    let (mut at, mut tag, mut within) = (0, None, None);
    let mut found: Option<Range<usize>> = None;
    for piece in &span.pieces {
        let start = at;
        at += piece.decoded(map.xml())?.len();
        let own = piece.run.link.as_ref();
        let is_in = start < text.end && at > text.start;
        if tag.is_none() && is_in {
            tag = Some(own?);
        }
        if own.is_none() || own != tag {
            if is_in {
                return None;
            }
            continue;
        }
        let is_plain = piece.takes_text() && piece.run.around[..] == [tag?.clone()];
        // Nothing begins or ends between two pieces of it.
        if !is_plain || *within.get_or_insert(piece.within) != piece.within {
            return None;
        }
        found = Some(found.map_or(start, |found| found.start)..at);
    }
    (found.as_ref() == Some(text)).then(|| tag.cloned())?
}

/// What the start tag at `tag` in `xml` calls its relationship, and where.
/// None if it also names a place in what it goes to.
fn relationship_id(xml: &str, tag: &Range<usize>) -> Option<(String, Range<usize>)> {
    let mark = xml.len() - without_mark(xml).len();
    let mut reader = NsReader::from_str(xml.get(mark..)?);
    loop {
        let start = mark + usize::try_from(reader.buffer_position()).ok()?;
        let event = reader.read_event().ok()?;
        if start < tag.start && !matches!(event, Event::Eof) {
            continue;
        }
        if start != tag.start || !matches!(event, Event::Start(_)) {
            return None;
        }
        break;
    }
    let mut found = None;
    for (key, at) in values(xml.get(tag.clone())?) {
        let (space, name) = reader.resolver().resolve_attribute(QName(key));
        match name.as_ref() {
            "anchor" | "docLocation" => return None,
            "id" => {
                if !is_relationships(&space) || found.is_some() {
                    return None;
                }
                found = Some(tag.start + at.start..tag.start + at.end);
            }
            _ => {}
        }
    }
    let at = found?;
    let id = quick_xml::escape::unescape(xml.get(at.clone())?).ok()?;
    Some((id.into_owned(), at))
}

/// What a new id begins with. A number follows.
const NEW_ID: &str = "rIdLink";

/// An id that the main part `xml` has no relationship for, and does not name
/// either: that would then go somewhere.
fn unused_id(package: &Package, xml: &str) -> Option<String> {
    let main = &package.main().name;
    let named = numbers_named(xml)?;
    let free = (1..=u32::MAX).filter(|k| !named.contains(k));
    let mut ids = free.map(|k| format!("{NEW_ID}{k}"));
    ids.find(|id| package.relationship(main, id).is_none())
}

/// The number of each id like a new one that an attribute in `xml` has for its
/// value, whatever it is an attribute of: Quill does not know all that can name
/// a relationship. A file can spell a letter as its number, so this goes by
/// what the values are. None if one of them cannot be read.
fn numbers_named(xml: &str) -> Option<HashSet<u32>> {
    let mut reader = Reader::from_str(without_mark(xml));
    let mut named = HashSet::new();
    loop {
        let (Event::Start(tag) | Event::Empty(tag)) = (match reader.read_event().ok()? {
            Event::Eof => return Some(named),
            event => event,
        }) else {
            continue;
        };
        for attr in tag.attributes() {
            let value = attr.ok()?.value;
            let value = quick_xml::escape::unescape(&value).ok()?;
            let number = value.trim().strip_prefix(NEW_ID);
            named.extend(number.and_then(|number| number.parse::<u32>().ok()));
        }
    }
}

/// `xml` without the mark that some programs begin a part with.
fn without_mark(xml: &str) -> &str {
    xml.strip_prefix('\u{feff}').unwrap_or(xml)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How a link opens is not said by where it goes, so a change of both is
    /// not one of that alone.
    #[test]
    fn another_window_is_more_than_another_address() {
        let link = |url: &str, new_window| {
            let link = Link {
                new_window,
                ..Link::new(url)
            };
            link::intern(link)
        };
        let to = |link: u32| {
            let mut doc = quill_core::text::from_plain_text("a link");
            crate::docx::source::DocxSource::new(Vec::new()).identify(&mut doc);
            let mut para = doc.main.paras.remove(0);
            para.format_range(2, 6, &mut |look| look.link = link);
            para
        };
        let (old, new) = ("https://example.org/old", "https://example.org/new");
        let was = to(link(old, false));
        let becomes = |link: u32| {
            let mut is = was.clone();
            is.format_range(2, 6, &mut |look| look.link = link);
            Changed::of(std::slice::from_ref(&was), &[is]).map(|changed| changed.text)
        };
        assert_eq!(becomes(link(new, false)), Some(2..6));
        assert_eq!(becomes(link(new, true)), None);
        assert_eq!(becomes(link(old, true)), None);
    }

    /// Ids are found by what they are, in any attribute of any tag.
    #[test]
    fn ids_are_known_however_they_are_spelled() {
        let named =
            |xml: &str| numbers_named(xml).map(|named| named.into_iter().collect::<Vec<_>>());
        for (xml, number) in [
            (r#"<a b="rIdLink7"/>"#, 7),
            (r#"<a b="rIdLink&#55;"></a>"#, 7),
            ("<a><b:c d:e = '&#x72;Id&#76;ink1&#x32;'/></a>", 12),
            ("\u{feff}<a b='rIdLink3'/>", 3),
        ] {
            assert_eq!(named(xml), Some(vec![number]), "{xml}");
        }
        // Not an id, or not one in an attribute.
        for xml in [
            r#"<a b="rIdLink"/>"#,
            r#"<a b="xrIdLink1"/>"#,
            r#"<a b="&amp;#114;IdLink1"/>"#,
            r#"<a>"rIdLink1"<!-- b="rIdLink2" --></a>"#,
        ] {
            assert_eq!(named(xml), Some(vec![]), "{xml}");
        }
        // It could be any id.
        assert_eq!(named(r#"<a b="&id;"/>"#), None);
    }

    #[test]
    fn only_a_whole_web_address_will_do() {
        for url in [
            "https://example.org",
            "http://example.org",
            "HtTp://example.org:80",
            "https://example.org:8443/p:q?k=x:y#z:1",
            "https://example.org?k=x:y",
            "https://me:word@example.org:65535/",
            "HTTPS://example.org/a%20b?c=1&d='2'#e",
            "https://b\u{fc}cher.example/\u{e9}",
        ] {
            assert!(is_web_address(url), "{url}");
        }
        for url in [
            "",
            "example.org",
            "ftp://example.org",
            "http:example.org",
            "mailto:a@example.org",
            "file:///a",
            "https://",
            "https:///a",
            "https://a b",
            "https://a/\u{a0}",
            "https://a/\"",
            "https://a/%2",
            "https://a/%zz",
            "https://a/#b#c",
            "https://a\\b",
            "https://example.org:notaport/path",
            "https://example.org:65536/",
            "https://example.org:-1",
            "https://example.org:+80",
            "https://example.org:",
            "https://example.org:80:80",
            "https://me@:80/",
            "https://me:word@",
        ] {
            assert!(!is_web_address(url), "{url}");
        }
    }
}
