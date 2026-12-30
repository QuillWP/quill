//! Writing .docx (Office Open XML WordprocessingML).
//!
//! Styles are written as differences from the style they are based on,
//! and direct formatting as differences from the paragraph's style, the
//! way Word itself writes files. Element order follows the schema, which
//! Word checks.

use super::kept;
use super::names;
use super::sources as docsrc;
use super::word_settings::{self, Place};
use super::zotero;
use super::{write_bookmarks, write_fields};
use crate::zip;
use quill_core::character_styles::CharacterFormat;
use quill_core::control::{Control, ControlId, Field};
use quill_core::document::{
    FootnotePosition, PageBorderDisplay, PageBorders, SavedView, blank_header,
};
use quill_core::numbering::{ListDefinition, ListInstance, ListKind};
use quill_core::para::Mark;
use quill_core::para::{Paragraph, chars};
use quill_core::props::{
    Align, BorderLine, BorderStyle, Borders, CharProps, HIGHLIGHTS, LineSpacing, ParaProps, Rgb,
    StyleId, TabAlign, TabLeader, TabStop, Underline,
};
use quill_core::{Document, PageNumberFormat, SectionProps, SectionStart, StoryId};
use std::fmt::Write as _;

pub use crate::export::escape as esc;
use crate::export::escape_attr;

const W_NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" mc:Ignorable="w14""#;

/// The id of the picture at each place the document shows one, in order of
/// id, those standing for a kept object included.
fn picture_uses(doc: &Document) -> Vec<u32> {
    let own: Vec<&quill_core::Story> = (1..doc.sections().len())
        .filter(|&k| doc.has_own_headers(k))
        .flat_map(|k| doc.headers_of(k).iter())
        .collect();
    // Every story that is written: the notes and comments hold pictures
    // too, and a picture missing from here is lost on saving.
    let mut ids: Vec<u32> = std::iter::once(&doc.main)
        .chain([&doc.notes, &doc.annotations])
        .chain(doc.headers.iter())
        .chain(own)
        .flat_map(|s| s.paras.iter())
        .flat_map(|p| {
            p.text
                .char_indices()
                .filter(|&(_, c)| c == quill_core::para::chars::OBJECT)
                .map(|(at, _)| p.chp_of_char(at).object)
        })
        .filter(|&id| doc.picture(id).is_some())
        .collect();
    ids.sort();
    ids
}

/// The pictures among `ids` that are files of their own: object id and file
/// name in word/media.
fn pictures(doc: &Document, ids: &[u32]) -> Vec<(u32, String)> {
    let mut files: Vec<(u32, String)> = Vec::new();
    ids.iter()
        .filter_map(|&id| {
            let pic = doc.picture(id).filter(|p| p.kept.is_none())?;
            let name = files
                .iter()
                .find_map(|(other, name)| {
                    (doc.picture(*other).is_some_and(|p| p.data == pic.data)).then(|| name.clone())
                })
                .unwrap_or_else(|| format!("media/image{id}.{}", pic.format.extension()));
            files.push((id, name.clone()));
            Some((id, name))
        })
        .collect()
}

/// Relationships for the pictures, for each part that may show them.
fn picture_rels(doc: &Document, pics: &[(u32, String)]) -> String {
    pics.iter()
        .map(|(id, name)| {
            let mut rel = format!(
                r#"<Relationship Id="rIdPic{id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="{name}"/>"#
            );
            // A picture's own link is a relationship the picture points at.
            if let Some(pic) = doc.picture(*id)
                && !pic.link.is_empty()
            {
                let _ = write!(
                    rel,
                    r#"<Relationship Id="rIdPicLink{id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="{}" TargetMode="External"/>"#,
                    esc(&pic.link)
                );
            }
            rel
        })
        .collect()
}

/// A picture as an inline drawing.
fn drawing(id: u32, pic: &quill_core::Picture, out: &mut String) {
    let (cx, cy) = (pic.size.0 as i64 * 635, pic.size.1 as i64 * 635);
    let c = &pic.crop;
    let crop = if *c == quill_core::Crop::default() {
        String::new()
    } else {
        format!(
            r#"<a:srcRect l="{}" t="{}" r="{}" b="{}"/>"#,
            c.left, c.top, c.right, c.bottom
        )
    };
    // The description is the picture's alt text; the caption goes in the
    // title, the one other text a drawing can carry. Word writes the alt
    // text on both the drawing and the picture inside it.
    let mut text = String::new();
    if !pic.description.is_empty() {
        let _ = write!(text, r#" descr="{}""#, escape_attr(&pic.description));
    }
    if !pic.caption.is_empty() {
        let _ = write!(text, r#" title="{}""#, escape_attr(&pic.caption));
    }
    let mut inside = String::new();
    if !pic.link.is_empty() {
        let _ = write!(inside, r#"<a:hlinkClick r:id="rIdPicLink{id}"/>"#);
    }
    if pic.decorative {
        inside.push_str(
            r#"<a:extLst><a:ext uri="{C183D7F6-B498-43B3-948B-1728B52AA6E4}"><adec:decorative xmlns:adec="http://schemas.microsoft.com/office/drawing/2017/decorative" val="1"/></a:ext></a:extLst>"#,
        );
    }
    let doc_pr = if inside.is_empty() {
        format!(r#"<wp:docPr id="{id}" name="Picture {id}"{text}/>"#)
    } else {
        format!(r#"<wp:docPr id="{id}" name="Picture {id}"{text}>{inside}</wp:docPr>"#)
    };
    let _ = write!(
        out,
        r#"<w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{cx}" cy="{cy}"/>{doc_pr}<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="{id}" name="Picture {id}"{text}/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rIdPic{id}"/>{crop}<a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing>"#
    );
}

/// What the paragraphs being written need to know about citations and fields: what
/// each shows, and where the bibliography is. Worked out once per `write`.
#[derive(Default)]
struct Citing {
    labels: std::collections::HashMap<u32, String>,
    /// The bibliography's paragraphs, and the first of its entries (after
    /// its heading).
    bibliography: Option<(std::ops::Range<usize>, usize)>,
    /// The paragraphs that start inside a Zotero field begun before them.
    zotero_joins: std::collections::HashSet<usize>,
    /// The empty paragraphs that end a Zotero bibliography, with its code.
    zotero_tails: std::collections::HashMap<usize, u32>,
    /// The numbers of the content controls that are fields of a form.
    control_numbers: std::collections::HashMap<ControlId, i32>,
    /// The bookmarks that the file has.
    bookmarks: std::rc::Rc<write_bookmarks::Written>,
}

thread_local! {
    static CITING: std::cell::RefCell<Citing> = std::cell::RefCell::new(Citing::default());
}

/// Clears `CITING` when `write` is done with it.
struct CitingGuard;

impl Drop for CitingGuard {
    fn drop(&mut self) {
        CITING.with(|c| *c.borrow_mut() = Citing::default());
    }
}

fn set_citing(doc: &Document) -> CitingGuard {
    let mut c = Citing::default();
    if !doc.citations.is_empty() {
        c.labels = doc.citation_labels();
    }
    if doc.props.bibliography.is_some()
        && let Some(range) = doc.existing_bibliography()
    {
        let first = range.start;
        c.bibliography = Some((range, first));
    }
    if doc.has_zotero_fields() {
        c.zotero_joins = doc.zotero_joins();
        c.zotero_tails = doc.zotero_tails();
    }
    c.control_numbers = write_fields::numbers(doc);
    c.bookmarks = write_bookmarks::written(doc).into();
    CHANGE_ID.set(write_bookmarks::first_change(&c.bookmarks));
    CITING.with(|slot| *slot.borrow_mut() = c);
    CitingGuard
}

/// Which optional parts the document needs.
struct Extras {
    lists: bool,
    notes: bool,
    end_notes: bool,
    comments: bool,
    sources: bool,
    /// Custom properties, which hold Zotero's settings.
    custom: bool,
}

impl Extras {
    fn of(doc: &Document) -> Extras {
        Extras {
            lists: !doc.styles.numbering.definitions.is_empty(),
            notes: !quill_core::notes::note_ids(&doc.main.paras).is_empty(),
            end_notes: ends_notes(doc),
            comments: !quill_core::notes::annotation_ids(&doc.main.paras).is_empty(),
            sources: !doc.sources.is_empty(),
            custom: !doc.props.zotero_data.is_empty(),
        }
    }

    /// The notes part's name: "footnotes" or "endnotes".
    fn notes_kind(&self) -> &'static str {
        if self.end_notes {
            "endnotes"
        } else {
            "footnotes"
        }
    }
}

/// The .rels part for a story part that holds pictures.
pub(super) fn story_rels(pic_rels: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{pic_rels}</Relationships>"#
    )
}

/// Write `doc` as a .docx file's bytes. `now` is Unix time for the zip
/// entry dates and the document's modified date.
pub fn write(doc: &Document, now: u64) -> Vec<u8> {
    if !doc.has_bookmarks() {
        return write_settled(doc, now);
    }
    let mut doc = doc.snapshot_for_save();
    doc.settle_bookmarks();
    write_settled(&doc, now)
}

/// The same for a document whose bookmarks a file can have.
fn write_settled(doc: &Document, now: u64) -> Vec<u8> {
    let ids = names::style_ids(doc);
    let _citing = set_citing(doc);
    let mut z = zip::Writer::new(now);
    let parts = header_parts(doc);
    let mut ids_used = picture_uses(doc);
    let kept = kept::Packed::of(doc, &ids_used);
    ids_used.dedup();
    let pics = pictures(doc, &ids_used);
    let pic_rels = picture_rels(doc, &pics) + &kept.rels();
    let ex = Extras::of(doc);
    let mut types = content_types(&parts, &pics, &ex);
    let at = types.rfind("</Types>").unwrap_or(types.len());
    types.insert_str(at, &kept.content_types());
    let rels = document_rels(&parts, &pic_rels, &ex);
    z.add("[Content_Types].xml", types.as_bytes());
    z.add("_rels/.rels", root_rels(&ex).as_bytes());
    z.add("word/_rels/document.xml.rels", rels.as_bytes());
    write_document(&mut z, doc, &ids, ex.end_notes);
    write_optional_parts(&mut z, doc, &ids, &pic_rels, &ex);
    write_header_parts(&mut z, doc, &ids, &parts, &pic_rels);
    write_pictures(&mut z, doc, &pics);
    kept.write(&mut z);
    write_sources(&mut z, doc, ex.sources);
    z.add("word/styles.xml", styles_xml(doc, &ids).as_bytes());
    z.add("word/settings.xml", settings_xml(doc).as_bytes());
    z.add("word/fontTable.xml", font_table_xml(doc).as_bytes());
    z.add("docProps/core.xml", core_xml(doc, now).as_bytes());
    z.add(
        "docProps/app.xml",
        super::application::properties().as_bytes(),
    );
    if ex.custom {
        let custom = zotero::custom_xml(&doc.props.zotero_data);
        z.add(zotero::CUSTOM_PART, custom.as_bytes());
    }
    z.finish()
}

/// `[Content_Types].xml`: image defaults for the picture types used, and
/// an override for every optional part.
fn content_types(
    parts: &[(usize, StoryId, String, String)],
    pics: &[(u32, String)],
    ex: &Extras,
) -> String {
    let mut types = CONTENT_TYPES.to_string();
    for ext in ["png", "jpeg"] {
        if pics.iter().any(|(_, n)| n.ends_with(ext)) {
            let at = types.rfind("</Types>").unwrap_or(types.len());
            types.insert_str(
                at,
                &format!(r#"<Default Extension="{ext}" ContentType="image/{ext}"/>"#),
            );
        }
    }
    for (_, id, name, _) in parts {
        let kind = if id.is_footer() { "footer" } else { "header" };
        let at = types.rfind("</Types>").unwrap_or(types.len());
        types.insert_str(
            at,
            &format!(
                r#"<Override PartName="/word/{name}" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml"/>"#
            ),
        );
    }
    if ex.lists {
        let at = types.rfind("</Types>").unwrap_or(types.len());
        types.insert_str(
            at,
            r#"<Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/>"#,
        );
    }
    if ex.notes {
        let kind = ex.notes_kind();
        let at = types.rfind("</Types>").unwrap_or(types.len());
        types.insert_str(
            at,
            &format!(
                r#"<Override PartName="/word/{kind}.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml"/>"#
            ),
        );
    }
    if ex.comments {
        let at = types.rfind("</Types>").unwrap_or(types.len());
        types.insert_str(
            at,
            r#"<Override PartName="/word/comments.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml"/><Override PartName="/word/commentsExtended.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.commentsExtended+xml"/>"#,
        );
    }
    if ex.sources {
        let at = types.rfind("</Types>").unwrap_or(types.len());
        types.insert_str(
            at,
            r#"<Override PartName="/customXml/itemProps1.xml" ContentType="application/vnd.openxmlformats-officedocument.customXmlProperties+xml"/>"#,
        );
    }
    if ex.custom {
        let at = types.rfind("</Types>").unwrap_or(types.len());
        types.insert_str(at, zotero::CUSTOM_TYPE);
    }
    types
}

/// `_rels/.rels`: the relationships to the parts outside `word/`.
fn root_rels(ex: &Extras) -> String {
    let mut rels = ROOT_RELS.to_string();
    if ex.custom {
        let at = rels.rfind("</Relationships>").unwrap_or(rels.len());
        rels.insert_str(at, zotero::CUSTOM_REL);
    }
    rels
}

/// `word/_rels/document.xml.rels`: the relationships to pictures, header
/// and footer parts and the optional parts.
fn document_rels(
    parts: &[(usize, StoryId, String, String)],
    pic_rels: &str,
    ex: &Extras,
) -> String {
    let mut rels = DOC_RELS.to_string();
    let at = rels.rfind("</Relationships>").unwrap_or(rels.len());
    rels.insert_str(at, pic_rels);
    for (_, id, name, rid) in parts {
        let kind = if id.is_footer() { "footer" } else { "header" };
        let at = rels.rfind("</Relationships>").unwrap_or(rels.len());
        rels.insert_str(
            at,
            &format!(
                r#"<Relationship Id="{rid}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}" Target="{name}"/>"#
            ),
        );
    }
    if ex.lists {
        let at = rels.rfind("</Relationships>").unwrap_or(rels.len());
        rels.insert_str(
            at,
            r#"<Relationship Id="rIdNumbering" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering" Target="numbering.xml"/>"#,
        );
    }
    if ex.notes {
        let kind = ex.notes_kind();
        let at = rels.rfind("</Relationships>").unwrap_or(rels.len());
        rels.insert_str(
            at,
            &format!(
                r#"<Relationship Id="rIdNotes" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}" Target="{kind}.xml"/>"#
            ),
        );
    }
    if ex.comments {
        let at = rels.rfind("</Relationships>").unwrap_or(rels.len());
        rels.insert_str(
            at,
            r#"<Relationship Id="rIdComments" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="comments.xml"/><Relationship Id="rIdCommentsEx" Type="http://schemas.microsoft.com/office/2011/relationships/commentsExtended" Target="commentsExtended.xml"/>"#,
        );
    }
    if ex.sources {
        let at = rels.rfind("</Relationships>").unwrap_or(rels.len());
        rels.insert_str(
            at,
            r#"<Relationship Id="rIdSources" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/customXml" Target="../customXml/item1.xml"/>"#,
        );
    }
    rels
}

/// `word/document.xml`, with footnote references renamed when notes are
/// endnotes.
fn write_document(z: &mut zip::Writer, doc: &Document, ids: &[String], end: bool) {
    let mut body = document_xml(doc, ids);
    if end {
        body = body.replace("<w:footnoteReference ", "<w:endnoteReference ");
    }
    z.add("word/document.xml", body.as_bytes());
}

/// The numbering, comments and notes parts, and their picture
/// relationship parts.
fn write_optional_parts(
    z: &mut zip::Writer,
    doc: &Document,
    ids: &[String],
    pic_rels: &str,
    ex: &Extras,
) {
    if ex.lists {
        z.add("word/numbering.xml", numbering_xml(doc, ids).as_bytes());
    }
    if ex.comments {
        z.add("word/comments.xml", comments_xml(doc, ids).as_bytes());
        z.add(
            "word/commentsExtended.xml",
            comments_extended_xml(doc).as_bytes(),
        );
        if !pic_rels.is_empty() {
            z.add(
                "word/_rels/comments.xml.rels",
                story_rels(pic_rels).as_bytes(),
            );
        }
    }
    if ex.notes {
        let kind = ex.notes_kind();
        z.add(
            &format!("word/{kind}.xml"),
            notes_xml(doc, ids, ex.end_notes).as_bytes(),
        );
        if !pic_rels.is_empty() {
            z.add(
                &format!("word/_rels/{kind}.xml.rels"),
                story_rels(pic_rels).as_bytes(),
            );
        }
    }
}

/// A header or footer part for every section that has one, and its
/// picture relationship part.
fn write_header_parts(
    z: &mut zip::Writer,
    doc: &Document,
    ids: &[String],
    parts: &[(usize, StoryId, String, String)],
    pic_rels: &str,
) {
    for (k, id, name, _) in parts {
        z.add(
            &format!("word/{name}"),
            header_xml(doc, ids, *k, *id).as_bytes(),
        );
        if !pic_rels.is_empty() {
            z.add(
                &format!("word/_rels/{name}.rels"),
                story_rels(pic_rels).as_bytes(),
            );
        }
    }
}

/// Each picture's bytes once, even when several parts show the picture.
fn write_pictures(z: &mut zip::Writer, doc: &Document, pics: &[(u32, String)]) {
    let mut written = Vec::new();
    for (id, name) in pics {
        if written.contains(name) {
            continue;
        }
        if let Some(p) = doc.picture(*id) {
            z.add(&format!("word/{name}"), &p.data);
            written.push(name.clone());
        }
    }
}

/// The sources part, as Word keeps them in a custom XML part.
fn write_sources(z: &mut zip::Writer, doc: &Document, sources: bool) {
    if !sources {
        return;
    }
    z.add(
        "customXml/item1.xml",
        docsrc::sources_xml(&doc.sources, doc.props.citation_style).as_bytes(),
    );
    z.add(
        "customXml/itemProps1.xml",
        docsrc::item_props_xml().as_bytes(),
    );
    z.add(
        "customXml/_rels/item1.xml.rels",
        docsrc::ITEM_RELS.as_bytes(),
    );
}

const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/word/settings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"/><Override PartName="/word/fontTable.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.fontTable+xml"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/><Override PartName="/docProps/app.xml" ContentType="application/vnd.openxmlformats-officedocument.extended-properties+xml"/></Types>"#;

const ROOT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties" Target="docProps/app.xml"/></Relationships>"#;

const DOC_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings" Target="settings.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/fontTable" Target="fontTable.xml"/></Relationships>"#;

pub(super) const APP_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"><Application>Quill</Application></Properties>"#;

pub(super) fn on_off(out: &mut String, tag: &str, value: bool, base: bool) {
    if value != base {
        if value {
            let _ = write!(out, "<w:{tag}/>");
        } else {
            let _ = write!(out, r#"<w:{tag} w:val="0"/>"#);
        }
    }
}

/// Fonts that draw symbols in place of letters.
const SYMBOL_FONTS: [&str; 6] = [
    "Symbol",
    "Wingdings",
    "Wingdings 2",
    "Wingdings 3",
    "Webdings",
    "Zapf Dingbats",
];

/// Character properties that differ from `base`, as the inside of rPr.
pub(super) fn rpr(doc: &Document, c: &CharProps, base: &CharProps) -> String {
    rpr_for(doc, c, base, Highlighter::Word)
}

/// How a highlight is written.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Highlighter {
    /// As Word's highlighter, for a color it has.
    Word,
    /// As shading always. Word has no highlighter in a style, and one there
    /// would cover shading on the text.
    Shading,
}

fn rpr_for(doc: &Document, c: &CharProps, base: &CharProps, highlighter: Highlighter) -> String {
    let Some(style) = doc.styles.character(c.character_style) else {
        return rpr_values(doc, c, base, 0, highlighter);
    };
    let effective = style.format.resolved(*base);
    // Paragraph IDs contain only letters and digits, so this prefix cannot collide.
    let mut out = format!(
        r#"<w:rStyle w:val="Quill_Character_{}"/>"#,
        c.character_style
    );
    out.push_str(&rpr_values(
        doc,
        c,
        &effective,
        c.direct_format,
        highlighter,
    ));
    out
}

fn rpr_values(
    doc: &Document,
    c: &CharProps,
    base: &CharProps,
    force: u16,
    highlighter: Highlighter,
) -> String {
    let force = force | word_settings::forced_in_run(c, base);
    let highlighter = if word_settings::is_shaded(c) {
        Highlighter::Shading
    } else {
        highlighter
    };
    let mut o = String::new();
    if (c.font != base.font || force & CharacterFormat::FONT != 0)
        && !doc.font_name(c.font).is_empty()
    {
        // XML cannot carry control characters, so a name made of nothing
        // else would be written empty, and an empty name reads back as no
        // font: the text would take its style's font, Symbol perhaps.
        // Name the Normal style's font instead, unless that is a symbol
        // font too, which would turn the letters into symbols.
        let mut f = esc(doc.font_name(c.font));
        if f.is_empty() {
            f = esc(doc.font_name(doc.styles.get(0).chp.font));
            if f.is_empty() || SYMBOL_FONTS.iter().any(|s| f.eq_ignore_ascii_case(s)) {
                f = "Times New Roman".to_string();
            }
        }
        let _ = write!(o, r#"<w:rFonts w:ascii="{f}" w:hAnsi="{f}" w:cs="{f}"/>"#);
    }
    // Bold and italic are written for every script, as the size is.
    for (tags, on, under, bit) in [
        (["b", "bCs"], c.bold, base.bold, CharacterFormat::BOLD),
        (["i", "iCs"], c.italic, base.italic, CharacterFormat::ITALIC),
    ] {
        let under = if force & bit != 0 { !on } else { under };
        for tag in tags {
            on_off(&mut o, tag, on, under);
        }
    }
    on_off(
        &mut o,
        "caps",
        c.all_caps,
        if force & CharacterFormat::ALL_CAPS != 0 {
            !c.all_caps
        } else {
            base.all_caps
        },
    );
    on_off(
        &mut o,
        "smallCaps",
        c.small_caps,
        if force & CharacterFormat::SMALL_CAPS != 0 {
            !c.small_caps
        } else {
            base.small_caps
        },
    );
    on_off(
        &mut o,
        "strike",
        c.strike,
        if force & CharacterFormat::STRIKE != 0 {
            !c.strike
        } else {
            base.strike
        },
    );
    on_off(
        &mut o,
        "vanish",
        c.hidden,
        if force & CharacterFormat::HIDDEN != 0 {
            !c.hidden
        } else {
            base.hidden
        },
    );
    if c.color != base.color || force & CharacterFormat::COLOR != 0 {
        let _ = write!(o, r#"<w:color w:val="{:06X}"/>"#, c.color.0);
    }
    if c.spacing != base.spacing || force & CharacterFormat::SPACING != 0 {
        let _ = write!(o, r#"<w:spacing w:val="{}"/>"#, c.spacing);
    }
    if c.position != base.position || force & CharacterFormat::POSITION != 0 {
        // .docx measures the baseline shift in half-points.
        let _ = write!(
            o,
            r#"<w:position w:val="{}"/>"#,
            crate::half_points(c.position)
        );
    }
    if c.size != base.size || force & CharacterFormat::SIZE != 0 {
        let _ = write!(o, r#"<w:sz w:val="{0}"/><w:szCs w:val="{0}"/>"#, c.size);
    }
    let (marker, shading) =
        if c.highlight != base.highlight || force & CharacterFormat::HIGHLIGHT != 0 {
            highlight_words(c.highlight, highlighter)
        } else {
            Default::default()
        };
    o.push_str(&marker);
    if c.underline != base.underline || force & CharacterFormat::UNDERLINE != 0 {
        let u = underline_name(c.underline);
        let _ = write!(o, r#"<w:u w:val="{u}"/>"#);
    }
    o.push_str(&shading);
    if c.script != base.script || force & CharacterFormat::SCRIPT != 0 {
        let v = script_name(c.script);
        let _ = write!(o, r#"<w:vertAlign w:val="{v}"/>"#);
    }
    word_settings::run(doc, o, c, base)
}

/// The value of a w:vertAlign for `script`.
pub(super) fn script_name(script: quill_core::Script) -> &'static str {
    match script {
        quill_core::Script::None => "baseline",
        quill_core::Script::Super => "superscript",
        quill_core::Script::Sub => "subscript",
    }
}

/// The value of a w:u for `line`.
pub(super) fn underline_name(line: Underline) -> &'static str {
    match line {
        Underline::None => "none",
        Underline::Single => "single",
        Underline::Word => "words",
        Underline::Double => "double",
        Underline::Dotted => "dotted",
    }
}

fn border(out: &mut String, tag: &str, b: &BorderLine, shadow: bool) {
    let val = match b.style {
        // Said outright, so the side doesn't come from the style.
        BorderStyle::None => {
            let _ = write!(out, r#"<w:{tag} w:val="nil"/>"#);
            return;
        }
        // "single" at its usual width; at any other, only the name says so.
        BorderStyle::Thick if b.eighths() != b.style.default_width() => "thick",
        _ => b.style.docx_name(),
    };
    let sz = b.eighths();
    let shadow = if shadow { r#" w:shadow="1""# } else { "" };
    let color = if b.color == Rgb::BLACK {
        "auto".to_string()
    } else {
        format!("{:06X}", b.color.0 & 0xFF_FFFF)
    };
    let _ = write!(
        out,
        r#"<w:{tag} w:val="{val}" w:sz="{sz}" w:space="{}" w:color="{color}"{shadow}/>"#,
        b.space / 20
    );
}

/// Every side of the borders, so none is taken from the style.
fn borders(out: &mut String, b: &Borders) {
    out.push_str("<w:pBdr>");
    border(out, "top", &b.top, false);
    border(out, "left", &b.left, false);
    border(out, "bottom", &b.bottom, b.shadow);
    border(out, "right", &b.right, b.shadow);
    border(out, "between", &b.between, false);
    out.push_str("</w:pBdr>");
}

/// The w:highlight and the w:shd for text highlighted in `color`, or for no
/// highlight, which takes both off. Word's highlighter has only the colors in
/// `HIGHLIGHTS`; shading has every color.
pub(super) fn highlight_words(color: Option<Rgb>, highlighter: Highlighter) -> (String, String) {
    let name = match color {
        None => Some("none"),
        Some(c) => HIGHLIGHTS.iter().find(|h| h.2 == c).map(|h| h.0),
    };
    let name = name.filter(|_| highlighter == Highlighter::Word);
    let marker = name.map(|n| format!(r#"<w:highlight w:val="{n}"/>"#));
    let shading = if color.is_none() || name.is_none() {
        let fill = fill_attr(color);
        format!(r#"<w:shd w:val="clear" w:color="auto" w:fill="{fill}"/>"#)
    } else {
        String::new()
    };
    (marker.unwrap_or_default(), shading)
}

/// A shading's fill attribute: the background color, or auto.
fn fill_attr(color: Option<quill_core::props::Rgb>) -> String {
    color.map_or_else(|| "auto".into(), |c| format!("{:06X}", c.0))
}

/// Paragraph properties that differ from `base`, as the inside of pPr
/// (without pStyle and rPr, which callers add).
/// What a position is measured from, as `framePr` and `tblpPr` name it.
fn anchor(r: quill_core::FrameRel) -> &'static str {
    match r {
        quill_core::FrameRel::Column => "text",
        quill_core::FrameRel::Margin => "margin",
        quill_core::FrameRel::Page => "page",
    }
}

/// The name of a position across that is not a distance.
fn x_align(h: quill_core::FrameH) -> &'static str {
    use quill_core::FrameH;
    match h {
        FrameH::Center => "center",
        FrameH::Right => "right",
        FrameH::Inside => "inside",
        FrameH::Outside => "outside",
        _ => "left",
    }
}

/// The name of a position down that is not a distance.
fn y_align(v: quill_core::FrameV) -> &'static str {
    use quill_core::FrameV;
    match v {
        FrameV::Center => "center",
        FrameV::Bottom => "bottom",
        FrameV::InLine => "inline",
        _ => "top",
    }
}

/// A floating table's place as `w:tblpPr`.
fn float_pr(o: &mut String, f: &quill_core::props::TableFloat) {
    use quill_core::{FrameH, FrameV};
    let from = f.from_text;
    let _ = write!(
        o,
        r#"<w:tblpPr w:leftFromText="{}" w:rightFromText="{}" w:topFromText="{}" w:bottomFromText="{}" w:horzAnchor="{}" w:vertAnchor="{}""#,
        from.left,
        from.right,
        from.top,
        from.bottom,
        anchor(f.h_rel),
        anchor(f.v_rel)
    );
    let _ = match f.h {
        FrameH::At(t) => write!(o, r#" w:tblpX="{t}""#),
        h => write!(o, r#" w:tblpXSpec="{}""#, x_align(h)),
    };
    let _ = match f.v {
        FrameV::At(t) => write!(o, r#" w:tblpY="{t}""#),
        v => write!(o, r#" w:tblpYSpec="{}""#, y_align(v)),
    };
    o.push_str("/>");
}

/// A frame as `w:framePr`.
fn frame_pr(o: &mut String, f: &quill_core::Frame) {
    use quill_core::{FrameH, FrameV};
    o.push_str("<w:framePr");
    if f.drop_lines > 0 {
        let kind = if f.in_margin { "margin" } else { "drop" };
        let _ = write!(o, r#" w:dropCap="{kind}" w:lines="{}""#, f.drop_lines);
    }
    if let Some(w) = f.width {
        let _ = write!(o, r#" w:w="{w}""#);
    }
    let wrap = if f.overlay { "none" } else { "around" };
    let _ = write!(
        o,
        r#" w:hSpace="{0}" w:vSpace="{0}" w:wrap="{wrap}""#,
        f.from_text
    );
    let v_anchor = if f.v == FrameV::InLine {
        "text"
    } else {
        anchor(f.v_rel)
    };
    let _ = write!(
        o,
        r#" w:hAnchor="{}" w:vAnchor="{v_anchor}""#,
        anchor(f.h_rel)
    );
    let _ = match f.h {
        FrameH::At(t) => write!(o, r#" w:x="{t}""#),
        h => write!(o, r#" w:xAlign="{}""#, x_align(h)),
    };
    let _ = match f.v {
        FrameV::At(t) => write!(o, r#" w:y="{t}""#),
        FrameV::InLine => Ok(()),
        v => write!(o, r#" w:yAlign="{}""#, y_align(v)),
    };
    o.push_str("/>");
}

/// The `w:tabs` element: tabs in `base` but not `tabs` are cleared and
/// tabs in `tabs` but not `base` are written.
fn tabs_xml(o: &mut String, tabs: &[TabStop], base: &[TabStop]) {
    o.push_str("<w:tabs>");
    for t in base {
        if !tabs.contains(t) {
            let _ = write!(o, r#"<w:tab w:val="clear" w:pos="{}"/>"#, t.pos);
        }
    }
    for t in tabs {
        if base.contains(t) {
            continue;
        }
        let val = match t.align {
            TabAlign::Left => "left",
            TabAlign::Center => "center",
            TabAlign::Right => "right",
            TabAlign::Decimal => "decimal",
            TabAlign::Bar => "bar",
        };
        let leader = match t.leader {
            TabLeader::None => "",
            // Word has no leader of another character: dots are
            // nearest.
            TabLeader::Dots | TabLeader::Char(_) => r#" w:leader="dot""#,
            TabLeader::Dashes => r#" w:leader="hyphen""#,
            TabLeader::Underline => r#" w:leader="underscore""#,
        };
        let _ = write!(o, r#"<w:tab w:val="{val}"{leader} w:pos="{}"/>"#, t.pos);
    }
    o.push_str("</w:tabs>");
}

/// The values of `w:line` and `w:lineRule` for `line`.
pub(super) fn line_words(line: LineSpacing) -> (i32, &'static str) {
    match line {
        LineSpacing::Auto => (240, "auto"),
        LineSpacing::AtLeast(t) => (t, "atLeast"),
        LineSpacing::Exactly(t) => (t, "exact"),
        LineSpacing::Multiple(m) => (m as i32, "auto"),
    }
}

pub(super) fn ppr(p: &ParaProps, base: &ParaProps, heading: bool) -> String {
    let (align, shading) = word_settings::forced_in_paragraph(p, base);
    let mut o = String::new();
    on_off(&mut o, "keepNext", p.keep_with_next, base.keep_with_next);
    on_off(&mut o, "keepLines", p.keep_together, base.keep_together);
    on_off(&mut o, "widowControl", p.widow_control, base.widow_control);
    on_off(
        &mut o,
        "pageBreakBefore",
        p.page_break_before,
        base.page_break_before,
    );
    if let Some(f) = &p.frame
        && p.frame != base.frame
    {
        frame_pr(&mut o, f);
    }
    // The list (w:numPr, 17.3.1.19); numId 0 takes the paragraph out of
    // its style's list.
    if p.list != base.list {
        match p.list {
            Some(r) => {
                let _ = write!(
                    o,
                    r#"<w:numPr><w:ilvl w:val="{}"/><w:numId w:val="{}"/></w:numPr>"#,
                    r.level, r.list
                );
            }
            None => o.push_str(r#"<w:numPr><w:numId w:val="0"/></w:numPr>"#),
        }
    }
    on_off(
        &mut o,
        "suppressLineNumbers",
        p.suppress_line_numbers,
        base.suppress_line_numbers,
    );
    if p.borders != base.borders {
        borders(&mut o, &p.borders);
    }
    if p.shading_color != base.shading_color || shading {
        let _ = write!(
            o,
            r#"<w:shd w:val="clear" w:color="auto" w:fill="{}"/>"#,
            fill_attr(p.shading_color)
        );
    }
    if p.tabs != base.tabs {
        tabs_xml(&mut o, &p.tabs, &base.tabs);
    }
    let autos = (p.auto_before(), p.auto_after());
    let base_autos = (base.auto_before(), base.auto_after());
    if p.before != base.before
        || p.after != base.after
        || p.line != base.line
        || autos != base_autos
    {
        let (line, rule) = line_words(p.line);
        // Automatic spacing is written on, or off where the style has it
        // and the paragraph no longer does, since Word would otherwise
        // take it from the style and ignore the value.
        let auto = |name: &str, on: bool, base_on: bool| match (on, base_on) {
            (true, _) => format!(r#" w:{name}="1""#),
            (false, true) => format!(r#" w:{name}="0""#),
            (false, false) => String::new(),
        };
        let _ = write!(
            o,
            r#"<w:spacing w:before="{}"{} w:after="{}"{} w:line="{line}" w:lineRule="{rule}"/>"#,
            p.before,
            auto("beforeAutospacing", autos.0, base_autos.0),
            p.after,
            auto("afterAutospacing", autos.1, base_autos.1),
        );
    }
    if p.left != base.left || p.right != base.right || p.first != base.first {
        let first = if p.first < 0 {
            format!(r#"w:hanging="{}""#, -p.first)
        } else {
            format!(r#"w:firstLine="{}""#, p.first)
        };
        let _ = write!(
            o,
            r#"<w:ind w:left="{}" w:right="{}" {first}/>"#,
            p.left, p.right
        );
    }
    on_off(
        &mut o,
        "contextualSpacing",
        p.contextual_spacing,
        base.contextual_spacing,
    );
    if p.align != base.align || align {
        let jc = match p.align {
            Align::Left => "left",
            Align::Center => "center",
            Align::Right => "right",
            Align::Justify => "both",
        };
        let _ = write!(o, r#"<w:jc w:val="{jc}"/>"#);
    }
    word_settings::paragraph(o, p, base, heading)
}

thread_local! {
    /// The next tracked change's `w:id`, which must differ within a file.
    /// Each file numbers its changes from 1, or after its bookmarks, so saving the same document
    /// twice writes the same ids.
    static CHANGE_ID: std::cell::Cell<u32> = const { std::cell::Cell::new(1) };
}

/// A tracked change's `w:id`, `w:author` and `w:date` attributes.
fn change_attrs(by: &quill_core::revision::Stamp) -> String {
    let id = CHANGE_ID.replace(CHANGE_ID.get().wrapping_add(1));
    let mut s = format!(r#" w:id="{id}" w:author="{}""#, esc(&by.author));
    if !by.date.is_empty() {
        let _ = write!(s, r#" w:date="{}""#, esc(&by.date));
    }
    s
}

/// What goes round a run with tracked change `rev`: its opening w:ins
/// and w:del, their closing tags, and whether its text is deleted (and
/// so written as w:delText).
fn change_wrap(rev: u32) -> (String, String, bool) {
    let Some(r) = quill_core::revision::get(rev) else {
        return (String::new(), String::new(), false);
    };
    let (mut open, mut close) = (String::new(), String::new());
    if let Some(by) = &r.inserted {
        let _ = write!(open, "<w:ins{}>", change_attrs(by));
        close.insert_str(0, "</w:ins>");
    }
    if let Some(by) = &r.deleted {
        let _ = write!(open, "<w:del{}>", change_attrs(by));
        close.insert_str(0, "</w:del>");
    }
    (open, close, r.deleted.is_some())
}

/// A run's or mark's rPr with its tracked format change, which the
/// schema puts last.
fn rpr_tracked(doc: &Document, c: &CharProps, base: &CharProps) -> String {
    let mut o = rpr(doc, c, base);
    if let Some(r) = quill_core::revision::get(c.rev)
        && let Some((by, old)) = &r.formatted
    {
        let _ = write!(
            o,
            "<w:rPrChange{}><w:rPr>{}</w:rPr></w:rPrChange>",
            change_attrs(by),
            rpr(doc, old, base)
        );
    }
    o
}

fn paragraph(
    doc: &Document,
    ids: &[String],
    p: &Paragraph,
    mut marks: Vec<quill_core::contents::EntrySpan>,
    out: &mut String,
) {
    let style = doc.styles.get(p.pap.style);
    let main = main_index(doc, p);
    // The bibliography is a content control holding its heading and a
    // second one with the BIBLIOGRAPHY field around its entries, as Word's
    // own is.
    let bibliography = CITING.with(|c| c.borrow().bibliography.clone());
    if let (Some((range, first)), Some(at)) = (&bibliography, main) {
        if at == range.start {
            let _ = write!(
                out,
                r#"<w:sdt><w:sdtPr><w:id w:val="{}"/><w:docPartObj><w:docPartGallery w:val="Bibliographies"/><w:docPartUnique/></w:docPartObj></w:sdtPr><w:sdtContent>"#,
                docsrc::BIBLIOGRAPHY_PART_ID
            );
        }
        if at == *first {
            let _ = write!(
                out,
                r#"<w:sdt><w:sdtPr><w:id w:val="{}"/><w:bibliography/></w:sdtPr><w:sdtContent>"#,
                docsrc::BIBLIOGRAPHY_ID
            );
        }
    }
    paragraph_properties(doc, ids, p, out);
    if let (Some((_, first)), Some(at)) = (&bibliography, main)
        && at == *first
    {
        out.push_str(
            r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> BIBLIOGRAPHY </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>"#,
        );
    }
    // A live table of contents is a TOC field, so Word can update it too.
    // Only a paragraph of the main text can start or end one, and finding
    // them reads the whole document, so it is done once per save.
    let (toc_range, index) = if main.is_some() {
        content_ranges(doc)
    } else {
        (None, None)
    };
    let toc = doc.props.live_toc.zip(toc_range);
    // The index Quill made is an INDEX field and its entries are XE fields,
    // so Word can update it.
    let mut entries = quill_core::contents::marked_entry_spans(p);
    entries.retain(|entry| {
        !marks
            .iter()
            .any(|m| entry.start >= m.start && entry.start < m.end)
    });
    marks.extend(entries);
    if let (Some(range), Some(at)) = (&index, main)
        && range.start == at
    {
        out.push_str(
            r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> INDEX </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>"#,
        );
    }
    if let (Some((o, range)), Some(at)) = (&toc, main)
        && range.start == at
    {
        let _ = write!(
            out,
            r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> {} </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>"#,
            toc_instruction(o)
        );
    }
    RunWriter {
        doc,
        p,
        base: &style.chp,
        main,
        whole: whole_marks(p, &marks),
        marks,
    }
    .runs(out);
    if toc.is_some_and(|(_, range)| main == Some(range.end - 1)) {
        out.push_str(r#"<w:r><w:fldChar w:fldCharType="end"/></w:r>"#);
    }
    if index.as_ref().is_some_and(|r| main == Some(r.end - 1)) {
        out.push_str(r#"<w:r><w:fldChar w:fldCharType="end"/></w:r>"#);
    }
    let last_entry = bibliography
        .as_ref()
        .is_some_and(|(range, _)| main == Some(range.end - 1));
    if last_entry {
        out.push_str(r#"<w:r><w:fldChar w:fldCharType="end"/></w:r>"#);
    }
    out.push_str("</w:p>");
    if last_entry {
        out.push_str("</w:sdtContent></w:sdt></w:sdtContent></w:sdt>");
    }
}

/// The start of a paragraph: `<w:p>` and its properties, with the paragraph
/// mark's own tracked change and look, and the settings of the section a
/// section break ends.
fn paragraph_properties(doc: &Document, ids: &[String], p: &Paragraph, out: &mut String) {
    let style = doc.styles.get(p.pap.style);
    out.push_str("<w:p><w:pPr>");
    if p.pap.style != 0 {
        let _ = write!(
            out,
            r#"<w:pStyle w:val="{}"/>"#,
            esc(&ids[p.pap.style as usize])
        );
    }
    let mut base = style.pap.clone();
    base.in_table = p.pap.in_table;
    // A list paragraph takes its level's indents unless it has its own.
    // When the numbering comes from a style that names indents of its own,
    // those win over the level's.
    let from_style = p.pap.list == base.list && names_indents(doc, p.pap.style);
    if let Some(level) = p
        .pap
        .list
        .filter(|_| !from_style)
        .and_then(|r| {
            Some(
                doc.styles
                    .numbering
                    .levels(r.list)?
                    .get(r.level as usize)?
                    .clone(),
            )
        })
        .filter(|l| l.left != 0 || l.hanging != 0)
    {
        base.left = level.left;
        base.first = -level.hanging;
    }
    out.push_str(&ppr(&p.pap, &base, false));
    // A tracked change to the mark itself comes first.
    let mut mark = String::new();
    if let Some(r) = quill_core::revision::get(p.mark_chp.rev) {
        if let Some(by) = &r.inserted {
            let _ = write!(mark, "<w:ins{}/>", change_attrs(by));
        }
        if let Some(by) = &r.deleted {
            let _ = write!(mark, "<w:del{}/>", change_attrs(by));
        }
    }
    mark.push_str(&rpr_tracked(doc, &p.mark_chp, &style.chp));
    if !mark.is_empty() {
        let _ = write!(out, "<w:rPr>{mark}</w:rPr>");
    }
    // A section break: the settings of the section it ends.
    if p.mark == Mark::SectionBreak {
        // Which section it ends: breaks before it in the main text.
        let k = doc
            .main
            .paras
            .iter()
            .take_while(|q| !std::ptr::eq(*q, p))
            .filter(|q| q.mark == Mark::SectionBreak)
            .count();
        section_props(doc, k, p.section.as_deref().unwrap_or(&doc.section), out);
    }
    out.push_str("</w:pPr>");
}

/// Whether style `id`, or a style it is based on, is written with indents.
fn names_indents(doc: &Document, id: StyleId) -> bool {
    let indents = |p: &ParaProps| (p.left, p.right, p.first);
    let mut id = Some(id);
    // A style sheet's based-on chains end; the count only guards the loop.
    for _ in 0..doc.styles.styles.len() {
        let Some(style) = id.map(|id| doc.styles.get(id)) else {
            return false;
        };
        let base = style.based_on.map(|b| &doc.styles.get(b).pap);
        if indents(&style.pap) != base.map_or((0, 0, 0), indents) {
            return true;
        }
        id = style.based_on;
    }
    false
}

/// Where the `marks` in `p` start that a field can stand for: their marker
/// and closing ';' hidden, all of it inserted or deleted together, and
/// nothing in it that an instruction cannot hold. Text that shows between
/// the marker and the ';' stays in the text beside the field.
fn whole_marks(
    p: &Paragraph,
    marks: &[quill_core::contents::EntrySpan],
) -> std::collections::HashSet<usize> {
    marks
        .iter()
        .filter(|m| whole_mark(p, m))
        .map(|m| m.start)
        .collect()
}

pub(crate) fn whole_mark(p: &Paragraph, m: &quill_core::contents::EntrySpan) -> bool {
    let text = &p.text[m.start..m.end];
    let (first, last) = (p.chp_of_char(m.start), p.chp_of_char(m.end - 1));
    // The marks round a kept field are always Quill's own.
    first.field_marker
        || (text.ends_with(';')
            && !text.contains(char::is_control)
            && (first.hidden && last.hidden && first.rev == last.rev))
}

/// Writes a paragraph's runs. `base` is the paragraph style's character
/// look, `main` the paragraph's index in the main text, and `marks` its
/// index and table of contents entries.
struct RunWriter<'a> {
    doc: &'a Document,
    p: &'a Paragraph,
    base: &'a CharProps,
    main: Option<usize>,
    marks: Vec<quill_core::contents::EntrySpan>,
    /// Where the marks start that a field can stand for (`whole_marks`).
    whole: std::collections::HashSet<usize>,
}

/// A run being written: its properties, the text not yet put out, and the
/// element names its tracked state calls for (`t` or `delText`, `instrText`
/// or `delInstrText`).
struct RunText {
    props: String,
    t: &'static str,
    instr_text: &'static str,
    text: String,
}

impl RunText {
    /// Puts out the text so far as a `w:t` element.
    fn flush(&mut self, out: &mut String) {
        if !self.text.is_empty() {
            let t = self.t;
            let _ = write!(
                out,
                r#"<w:{t} xml:space="preserve">{}</w:{t}>"#,
                esc(&self.text)
            );
            self.text.clear();
        }
    }

    /// Starts a run with this run's properties.
    fn open(&self, out: &mut String) {
        out.push_str("<w:r>");
        if !self.props.is_empty() {
            let _ = write!(out, "<w:rPr>{}</w:rPr>", self.props);
        }
    }

    /// The properties as an `rPr` element to repeat in runs written by hand.
    fn rpr(&self) -> String {
        if self.props.is_empty() {
            String::new()
        } else {
            format!("<w:rPr>{}</w:rPr>", self.props)
        }
    }
}

impl RunWriter<'_> {
    fn runs(&self, out: &mut String) {
        // Hyperlinks become HYPERLINK fields around their runs: these work the
        // same in every part, with no relationships to keep.
        let mut link = 0;
        // Zotero's citations and bibliographies are fields too, outside any
        // link. A bibliography's field runs on over its paragraphs, and into
        // an empty one after them, where Zotero's Word plugin ends it.
        let joined = |i: Option<usize>| {
            i.is_some_and(|i| CITING.with(|c| c.borrow().zotero_joins.contains(&i)))
        };
        let tail = |i: Option<usize>| {
            i.and_then(|i| CITING.with(|c| c.borrow().zotero_tails.get(&i).copied()))
        };
        let live = |c: &CharProps| {
            if quill_core::revision::is_deleted(c.rev) {
                0
            } else {
                c.zotero
            }
        };
        let mut cited = match self.p.runs.first() {
            Some(first) if joined(self.main) => live(&first.chp),
            Some(_) => 0,
            None => tail(self.main).unwrap_or(0),
        };
        let next = self.main.map(|i| i + 1);
        let runs_on = joined(next) || tail(next).is_some();
        let mut change = (String::new(), String::new());
        // Only the main text has fields of a form.
        let fields = if self.main.is_some() {
            write_fields::kept(self.p)
        } else {
            Vec::new()
        };
        let bookmarks = CITING.with(|c| c.borrow().bookmarks.clone());
        let edges = write_bookmarks::edges(self.p, &bookmarks);
        let cuts = write_bookmarks::cuts(&fields, &edges);
        let mut edges = edges.iter().peekable();
        let mut coming = fields.iter().peekable();
        let mut inside = None;
        let bounds = self.p.run_bounds().enumerate();
        let bounds = bounds.flat_map(|(i, (s, e, chp))| {
            let parts = write_fields::cut(&cuts, (s, e)).into_iter();
            parts.map(move |(s, e)| (i, s, e, chp))
        });
        for (i, s, e, chp) in bounds {
            // A bookmark is beside a field that begins or ends where it does.
            if edges.peek().is_some_and(|edge| edge.at <= s) {
                let is_cited = live(chp) == cited;
                if !is_cited || chp.link != link || coming.peek().is_some_and(|f| f.start == s) {
                    end_link(link, out);
                    link = 0;
                }
                if !is_cited {
                    zotero::end_field(cited, &change, out);
                    cited = 0;
                }
                while let Some(edge) = edges.next_if(|edge| edge.at <= s) {
                    write_bookmarks::mark(edge, &bookmarks, out);
                }
            }
            // A field with nothing in it stands beside a link, a citation or the
            // words of a comment, not in it.
            while let Some(field) = coming.next_if(|f| f.is_empty() && f.start == s) {
                end_link(link, out);
                link = 0;
                if live(chp) != cited {
                    zotero::end_field(cited, &change, out);
                    cited = 0;
                }
                self.begin_field(*field, out);
                write_fields::end(out);
            }
            comment_marks(out, self.main.map(|i| (i, s)), true);
            if live(chp) != cited {
                end_link(link, out);
                link = 0;
                zotero::end_field(cited, &change, out);
                change = self.field_change(i, live, runs_on);
                cited = zotero::start_field(live(chp), &change, out);
            }
            if let Some(field) = coming.next_if(|f| f.start == s) {
                end_link(link, out);
                link = 0;
                self.begin_field(*field, out);
                inside = Some(field);
            }
            if chp.link != link {
                end_link(link, out);
                link = start_link(chp.link, out);
            }
            let (open, close, deleted) = change_wrap(chp.rev);
            if chp.object != 0 && self.p.text[s..e].contains(chars::OBJECT) {
                self.pictures(chp, (s, e), (&open, &close), out);
            } else {
                out.push_str(&open);
                self.text_run(chp, (s, e), deleted, out);
                out.push_str(&close);
            }
            if inside.take_if(|field| field.end == e).is_some() {
                end_link(link, out);
                link = 0;
                write_fields::end(out);
            }
            comment_marks(out, self.main.map(|i| (i, e)), false);
        }
        end_link(link, out);
        if !runs_on {
            zotero::end_field(cited, &change, out);
        }
        edges.for_each(|edge| write_bookmarks::mark(edge, &bookmarks, out));
        for field in coming {
            self.begin_field(*field, out);
            write_fields::end(out);
        }
    }

    /// The control of `field`, up to its text.
    fn begin_field(&self, field: Field, out: &mut String) {
        let Some(control) = self.doc.control(field.id) else {
            // It is as one that nobody can tell anything of.
            return write_fields::begin(&Control::default(), None, "", out);
        };
        let number = CITING.with(|c| c.borrow().control_numbers.get(&field.id).copied());
        let look = rpr(self.doc, &control.look.0, self.base);
        write_fields::begin(control, number, &look, out);
    }

    /// The tracked insertion to put around the marks of the Zotero field
    /// starting at run `first`, so that rejecting it in Word takes the field
    /// away with its text. Empty unless the whole field was inserted: marks
    /// that could be rejected one without the other would break the file.
    fn field_change(
        &self,
        first: usize,
        live: impl Fn(&CharProps) -> u32,
        runs_on: bool,
    ) -> (String, String) {
        let runs = &self.p.runs[first..];
        let id = live(&runs[0].chp);
        let len = runs.iter().take_while(|r| live(&r.chp) == id).count();
        let inserted = |c: &CharProps| quill_core::revision::get(c.rev)?.inserted.clone();
        match inserted(&runs[0].chp) {
            Some(by)
                if !(runs_on && len == runs.len())
                    && runs[..len].iter().all(|r| inserted(&r.chp).is_some()) =>
            {
                (format!("<w:ins{}>", change_attrs(&by)), "</w:ins>".into())
            }
            _ => Default::default(),
        }
    }

    /// The pictures of a run, one for each object character.
    fn pictures(
        &self,
        chp: &CharProps,
        (s, e): (usize, usize),
        (open, close): (&str, &str),
        out: &mut String,
    ) {
        if let Some(pic) = self.doc.picture(chp.object) {
            let props = rpr_tracked(self.doc, chp, self.base);
            for _ in self.p.text[s..e].chars() {
                out.push_str(open);
                out.push_str("<w:r>");
                if !props.is_empty() {
                    let _ = write!(out, "<w:rPr>{props}</w:rPr>");
                }
                match &pic.kept {
                    Some(object) => kept::object_xml(chp.object, object, out),
                    None => drawing(chp.object, pic, out),
                }
                out.push_str("</w:r>");
                out.push_str(close);
            }
        }
    }

    /// The text `s..e` of a paragraph in one look, as a run, or runs where
    /// a field or an index entry interrupts it.
    fn text_run(&self, chp: &CharProps, (s, e): (usize, usize), deleted: bool, out: &mut String) {
        let (t, instr_text) = if deleted {
            ("delText", "delInstrText")
        } else {
            ("t", "instrText")
        };
        let mut run = RunText {
            props: rpr_tracked(self.doc, chp, self.base),
            t,
            instr_text,
            text: String::new(),
        };
        run.open(out);
        for (offset, c) in self.p.text[s..e].char_indices() {
            let offset = s + offset;
            if let Some(mark) = self
                .marks
                .iter()
                .find(|m| offset >= m.start && offset < m.end.max(m.start + 1))
            {
                if mark.kind == LOOSE_MARK {
                    continue;
                }
                // The marker, entry text and ';' of an index entry are one
                // XE field. Visible text between them stays in the text.
                // Leave an incomplete marker in the text. Adding a
                // second copy as a field would duplicate it on import.
                let closed = self.whole.contains(&mark.start);
                if closed && offset + c.len_utf8() >= mark.end {
                    run.flush(out);
                    out.push_str("</w:r>");
                    self.entry(mark, chp, out);
                    run.open(out);
                }
                if chp.hidden && closed {
                    continue;
                }
            }
            if c == chars::CITATION {
                self.citation(&mut run, chp, out);
            } else if !date_or_page_field(&mut run, c, out) {
                self.character(&mut run, chp, c, out);
            }
        }
        run.flush(out);
        out.push_str("</w:r>");
    }

    /// The XE or TC field for `mark`, its runs in the entry's look so that
    /// it reads back as it was, but not hidden.
    fn entry(&self, mark: &quill_core::contents::EntrySpan, chp: &CharProps, out: &mut String) {
        let shown = CharProps {
            hidden: false,
            ..*chp
        };
        let props = rpr_tracked(self.doc, &shown, self.base);
        if mark.kind == 'f' || mark.kind == 'e' {
            out.push_str(&kept_field_mark(mark, &props));
            return;
        }
        if let Some(xe) = entry_field(mark.kind, &mark.flags, &mark.text, &props) {
            out.push_str(&xe);
        }
    }

    /// A citation: the CITATION field in its content control, with the
    /// text it shows as the stored result. One whose source is gone has no
    /// field to keep, only its text.
    fn citation(&self, run: &mut RunText, chp: &CharProps, out: &mut String) {
        run.flush(out);
        out.push_str("</w:r>");
        let r = run.rpr();
        let (t, instr_text) = (run.t, run.instr_text);
        let shown = CITING
            .with(|ci| ci.borrow().labels.get(&chp.object).cloned())
            .unwrap_or_else(|| "(?)".to_string());
        let live = self.doc.citation(chp.object).filter(|c| {
            c.entries
                .first()
                .is_some_and(|e| self.doc.source(&e.tag).is_some())
        });
        match live {
            Some(c) => {
                let _ = write!(
                    out,
                    r#"<w:sdt><w:sdtPr><w:id w:val="{}"/><w:citation/></w:sdtPr><w:sdtEndPr/><w:sdtContent><w:r>{r}<w:fldChar w:fldCharType="begin"/></w:r><w:r>{r}<w:{instr_text} xml:space="preserve">{}</w:{instr_text}></w:r><w:r>{r}<w:fldChar w:fldCharType="separate"/></w:r><w:r>{r}<w:{t} xml:space="preserve">{}</w:{t}></w:r><w:r>{r}<w:fldChar w:fldCharType="end"/></w:r></w:sdtContent></w:sdt>"#,
                    docsrc::citation_control_id(chp.object),
                    esc(&docsrc::citation_instruction(c)),
                    esc(&shown)
                );
            }
            None => {
                let _ = write!(
                    out,
                    r#"<w:r>{r}<w:{t} xml:space="preserve">{}</w:{t}></w:r>"#,
                    esc(&shown)
                );
            }
        }
        let _ = write!(out, "<w:r>{r}");
    }

    /// One character of a run: a tab or break, a note or annotation mark,
    /// or text to add to the run.
    fn character(&self, run: &mut RunText, chp: &CharProps, c: char, out: &mut String) {
        let special = match c {
            chars::TAB => "<w:tab/>",
            chars::LINE_BREAK => "<w:br/>",
            chars::PAGE_BREAK => r#"<w:br w:type="page"/>"#,
            chars::COLUMN_BREAK => r#"<w:br w:type="column"/>"#,
            chars::OPTIONAL_HYPHEN => "<w:softHyphen/>",
            chars::NONBREAKING_HYPHEN => "<w:noBreakHyphen/>",
            chars::OBJECT => "",
            chars::FOOTNOTE => {
                // A footnote reference; in the note itself this
                // becomes its own mark (see `notes_xml`).
                run.flush(out);
                match self.doc.note_marks.get(&chp.object) {
                    Some(m) => {
                        let t = run.t;
                        let _ = write!(
                            out,
                            r#"<w:footnoteReference w:customMarkFollows="1" w:id="{}"/><w:{t} xml:space="preserve">{}</w:{t}>"#,
                            chp.object,
                            esc(m)
                        );
                    }
                    None => {
                        let _ = write!(out, r#"<w:footnoteReference w:id="{}"/>"#, chp.object);
                    }
                }
                return;
            }
            chars::ANNOTATION => {
                // An annotation mark; in the annotation itself this
                // becomes its own mark (see `comments_xml`).
                run.flush(out);
                let _ = write!(out, r#"<w:commentReference w:id="{}"/>"#, chp.object);
                return;
            }
            _ => {
                run.text.push(c);
                return;
            }
        };
        run.flush(out);
        out.push_str(special);
    }
}

/// Ends a hyperlink field, if `link` is one.
fn end_link(link: u32, out: &mut String) {
    if link != 0 {
        out.push_str(r#"<w:r><w:fldChar w:fldCharType="end"/></w:r>"#);
    }
}

/// Starts the HYPERLINK field for `link`. Returns the link, or 0 when it
/// is gone and the text stays plain.
fn start_link(link: u32, out: &mut String) -> u32 {
    let Some(l) = quill_core::link::get(link) else {
        return 0;
    };
    let target = if l.new_window { r#" \t "_blank""# } else { "" };
    let _ = write!(
        out,
        r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> HYPERLINK "{}"{} </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>"#,
        esc(&field_quote(&l.url)),
        esc(target)
    );
    link
}

/// The instruction of the field that `c` stands for, and what the file has as
/// its result until Word works it out.
pub(super) fn field_of(c: char) -> Option<(&'static str, &'static str)> {
    match c {
        chars::FIELD_PAGE => Some((" PAGE ", "1")),
        chars::FIELD_PAGES => Some((" NUMPAGES ", "1")),
        chars::FIELD_DATE => Some((r#" DATE \@ "M/d/yy" "#, "")),
        chars::FIELD_TIME => Some((r#" TIME \@ "h:mm AM/PM" "#, "")),
        _ => None,
    }
}

/// A page number, date or time character: written as Word's own field
/// runs. Closes the run so far and starts it again after the field. False
/// when `c` is not one.
fn date_or_page_field(run: &mut RunText, c: char, out: &mut String) -> bool {
    let Some((instr, shown)) = field_of(c) else {
        return false;
    };
    run.flush(out);
    out.push_str("</w:r>");
    let r = run.rpr();
    let (t, instr_text) = (run.t, run.instr_text);
    let _ = write!(
        out,
        r#"<w:r>{r}<w:fldChar w:fldCharType="begin"/></w:r><w:r>{r}<w:{instr_text} xml:space="preserve">{}</w:{instr_text}></w:r><w:r>{r}<w:fldChar w:fldCharType="separate"/></w:r><w:r>{r}<w:{t}>{}</w:{t}></w:r><w:r>{r}<w:fldChar w:fldCharType="end"/></w:r><w:r>{r}"#,
        esc(instr),
        shown
    );
    true
}

/// The hidden entry Quill keeps for an XE (index) or TC (table of contents)
/// field instruction, such as `.ib.Cats:Siamese;` or `.c2.Methods;`, or None
/// if `instr` is neither with text. Page ranges (\r) and cross references
/// (\t) are not kept: the entry still lists the page it is on. A TC entry
/// for a table other than the default one (\f with something but C) is
/// not Quill's to list.
pub(crate) fn marked_entry(instr: &str) -> Option<String> {
    let mut chars = instr.trim_start().chars().peekable();
    let mut words: Vec<(String, bool)> = Vec::new();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
        } else if c == '"' {
            chars.next();
            let mut w = String::new();
            while let Some(c) = chars.next() {
                match c {
                    '"' => break,
                    '\\' => match chars.next() {
                        Some(n) => w.push(n),
                        None => break,
                    },
                    c => w.push(c),
                }
            }
            words.push((w, true));
        } else {
            let mut w = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() {
                    break;
                }
                w.push(c);
                chars.next();
            }
            words.push((w, false));
        }
    }
    let kind = words.first()?.0.to_ascii_uppercase();
    let text = words.get(1)?.0.clone();
    let switches: Vec<&(String, bool)> = words.iter().skip(2).collect();
    let arg = |name: &str| {
        let k = switches
            .iter()
            .position(|(w, quoted)| !quoted && w.eq_ignore_ascii_case(name))?;
        switches.get(k + 1).map(|(w, _)| w.as_str())
    };
    let has = |name: &str| {
        switches
            .iter()
            .any(|(w, quoted)| !quoted && w.eq_ignore_ascii_case(name))
    };
    let text = text.replace([';', '\n', '\r'], ",");
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    match kind.as_str() {
        "XE" => {
            let mut flags = String::new();
            if has("\\b") {
                flags.push('b');
            }
            if has("\\i") {
                flags.push('i');
            }
            Some(format!(".i{flags}.{text};"))
        }
        "TC" => {
            if arg("\\f").is_some_and(|f| !f.eq_ignore_ascii_case("c")) {
                return None;
            }
            let level = arg("\\l").and_then(|l| l.parse::<u8>().ok()).unwrap_or(1);
            let level = level.clamp(1, 9);
            Some(if level == 1 {
                format!(".c.{text};")
            } else {
                format!(".c{level}.{text};")
            })
        }
        _ => None,
    }
}

/// An index or table of contents entry as Word's XE or TC field, in hidden
/// text as Word makes it. Bold and italic page numbers are the \b and \i
/// switches. A page range is kept as its first entry, since the range's end
/// has no field. `props` says how the field's runs are written.
fn entry_field(kind: char, flags: &str, text: &str, props: &str) -> Option<String> {
    if flags.contains(')') || text.is_empty() {
        return None;
    }
    let mut instr = if kind == 'c' {
        let level = flags.parse::<u8>().unwrap_or(1).clamp(1, 9);
        format!(r#" TC "{}" \f C \l {level}"#, field_quote(text))
    } else {
        let mut instr = format!(r#" XE "{}""#, field_quote(text));
        if flags.contains('b') {
            instr.push_str(r" \b");
        }
        if flags.contains('i') {
            instr.push_str(r" \i");
        }
        instr
    };
    instr.push(' ');
    // Not hidden-text formatting: Word shows an XE or TC field's code only
    // with the formatting marks on, and an index or contents update skips
    // an entry whose runs are formatted as hidden text.
    let r = if props.is_empty() {
        "<w:r>".to_string()
    } else {
        format!("<w:r><w:rPr>{props}</w:rPr>")
    };
    Some(format!(
        r#"{r}<w:fldChar w:fldCharType="begin"/></w:r>{r}<w:instrText xml:space="preserve">{}</w:instrText></w:r>{r}<w:fldChar w:fldCharType="end"/></w:r>"#,
        esc(&instr)
    ))
}

/// The start (begin, instruction, separate) or the end of a field made in
/// another program that Quill kept as text between two marks, such as a
/// table of contents Word can update. A tab in the instruction is a tab
/// element, as Word writes it.
fn kept_field_mark(mark: &quill_core::contents::EntrySpan, props: &str) -> String {
    let r = if props.is_empty() {
        "<w:r>".to_string()
    } else {
        format!("<w:r><w:rPr>{props}</w:rPr>")
    };
    if mark.kind == 'e' {
        return format!(r#"{r}<w:fldChar w:fldCharType="end"/></w:r>"#);
    }
    let lock = if mark.flags == "locked" {
        r#" w:fldLock="1""#
    } else {
        ""
    };
    let padded = format!(" {} ", mark.text);
    let code: Vec<String> = padded
        .split('\t')
        .map(|part| {
            format!(
                r#"<w:instrText xml:space="preserve">{}</w:instrText>"#,
                esc(part)
            )
        })
        .collect();
    format!(
        r#"{r}<w:fldChar w:fldCharType="begin"{lock}/></w:r>{r}{code}</w:r>{r}<w:fldChar w:fldCharType="separate"/></w:r>"#,
        code = code.join("<w:tab/>")
    )
}

/// The TOC field instruction for a table of contents made with `o`:
/// headings of the levels it lists, or TC entries; \n leaves out the
/// page numbers.
pub(crate) fn toc_instruction(o: &quill_core::contents::TocOptions) -> String {
    let mut s = String::from("TOC");
    if o.outline || !o.entries {
        s.push_str(&format!(r#" \o "{}-{}""#, o.from, o.to));
    }
    if o.entries {
        s.push_str(r#" \f"#);
    }
    if !o.page_numbers {
        s.push_str(r#" \n"#);
    }
    s
}

/// The settings a TOC field instruction asks for, if it is one Quill can
/// keep up to date: headings by level (\o) or TC entries (\f).
pub(crate) fn toc_options(instr: &str) -> Option<quill_core::contents::TocOptions> {
    let mut words = instr.split_whitespace();
    if !words.next()?.eq_ignore_ascii_case("TOC") {
        return None;
    }
    let mut o = quill_core::contents::TocOptions {
        outline: false,
        entries: false,
        ..Default::default()
    };
    while let Some(word) = words.next() {
        match word.to_ascii_lowercase().as_str() {
            "\\o" => {
                let (from, to) = words.next()?.trim_matches('"').split_once('-')?;
                o.from = from.parse().ok()?;
                o.to = to.parse().ok()?;
                if !(1..=9).contains(&o.from) || !(o.from..=9).contains(&o.to) {
                    return None;
                }
                o.outline = true;
            }
            "\\f" => o.entries = true,
            "\\n" => o.page_numbers = false,
            // Quill has no equivalent for any other switch or argument.
            _ => return None,
        }
    }
    (o.outline || o.entries).then_some(o)
}

/// A field argument's text, with the backslashes and quotes Word's field
/// syntax would otherwise read as its own.
pub(crate) fn field_quote(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn page_borders(out: &mut String, borders: &PageBorders) {
    let display = match borders.display {
        PageBorderDisplay::All => "allPages",
        PageBorderDisplay::First => "firstPage",
        PageBorderDisplay::ExceptFirst => "notFirstPage",
    };
    let offset = if borders.from_page_edge {
        "page"
    } else {
        "text"
    };
    let order = if borders.behind_text { "back" } else { "front" };
    let _ = write!(
        out,
        r#"<w:pgBorders w:display="{display}" w:offsetFrom="{offset}" w:zOrder="{order}">"#
    );
    for (name, side) in ["top", "left", "bottom", "right"]
        .into_iter()
        .zip(&borders.sides)
    {
        if let Some(side) = side {
            let shadow = if side.shadow { r#" w:shadow="1""# } else { "" };
            let color = side
                .color
                .map_or_else(|| "auto".to_owned(), |c| format!("{:06X}", c.0 & 0xFF_FFFF));
            let _ = write!(
                out,
                r#"<w:{name} w:val="{}" w:sz="{}" w:space="{}" w:color="{color}"{shadow}/>"#,
                escape_attr(&side.style),
                side.size,
                side.space,
            );
        }
    }
    out.push_str("</w:pgBorders>");
}

fn section_props(doc: &Document, section: usize, sec: &SectionProps, out: &mut String) {
    let p = &doc.props;
    let margins = sec.effective_margins(p);
    let (top, bottom) = (margins.top, margins.bottom);
    let kind = match sec.start {
        SectionStart::NoBreak => "continuous",
        SectionStart::NewColumn => "nextColumn",
        SectionStart::NewPage => "nextPage",
        SectionStart::EvenPage => "evenPage",
        SectionStart::OddPage => "oddPage",
    };
    out.push_str("<w:sectPr>");
    let inside = out.len();
    for (_, id, _, rid) in header_parts(doc).into_iter().filter(|p| p.0 == section) {
        let tag = if id.is_footer() { "footer" } else { "header" };
        let kind = match id {
            StoryId::FirstHeader | StoryId::FirstFooter => "first",
            StoryId::EvenHeader | StoryId::EvenFooter => "even",
            _ => "default",
        };
        let _ = write!(out, r#"<w:{tag}Reference w:type="{kind}" r:id="{rid}"/>"#);
    }
    let _ = write!(
        out,
        r#"<w:type w:val="{kind}"/><w:pgSz w:w="{}" w:h="{}"{}/><w:pgMar w:top="{top}" w:right="{}" w:bottom="{bottom}" w:left="{}" w:header="{}" w:footer="{}" w:gutter="{}"/>"#,
        p.page_width,
        p.page_height,
        // Word takes the orientation from this, not from the sizes.
        if p.page_width > p.page_height {
            r#" w:orient="landscape""#
        } else {
            ""
        },
        margins.right,
        margins.left,
        sec.header_from_top,
        sec.footer_from_bottom,
        margins.gutter
    );
    if let Some(borders) = &sec.page_borders {
        page_borders(out, borders);
    }
    let fmt = match sec.page_number_format {
        PageNumberFormat::Arabic => "decimal",
        PageNumberFormat::UpperRoman => "upperRoman",
        PageNumberFormat::LowerRoman => "lowerRoman",
        PageNumberFormat::UpperLetter => "upperLetter",
        PageNumberFormat::LowerLetter => "lowerLetter",
    };
    let start = if sec.restart_page_numbers {
        format!(r#" w:start="{}""#, sec.page_number_start)
    } else {
        String::new()
    };
    if sec.line_numbers != quill_core::LineNumbering::Off {
        let restart = match sec.line_numbers {
            quill_core::LineNumbering::ByPage => "newPage",
            quill_core::LineNumbering::BySection => "newSection",
            _ => "continuous",
        };
        let distance = sec
            .line_from_text
            .map_or(String::new(), |t| format!(r#" w:distance="{t}""#));
        let _ = write!(
            out,
            r#"<w:lnNumType w:countBy="{}"{distance} w:restart="{restart}"/>"#,
            sec.line_count_by.max(1)
        );
    }
    let _ = write!(out, r#"<w:pgNumType w:fmt="{fmt}"{start}/>"#);
    let _ = write!(
        out,
        r#"<w:cols w:num="{}" w:space="{}"/>"#,
        sec.columns.max(1),
        sec.column_spacing
    );
    if sec.different_first_page {
        out.push_str("<w:titlePg/>");
    }
    // Footnote placement and numbering are section properties in OOXML.
    // Quill exposes them document-wide, so repeat the same values in every
    // section. Word preserves them here; putting them in settings.xml makes
    // Word replace them with only its separator-note references.
    let note_position = match p.footnote_position {
        FootnotePosition::BottomOfPage => "pageBottom",
        FootnotePosition::BeneathText => "beneathText",
        FootnotePosition::EndOfSection => "sectEnd",
        FootnotePosition::EndOfDocument => "docEnd",
    };
    let restart = if p.footnote_restart_each_page {
        r#"<w:numRestart w:val="eachPage"/>"#
    } else {
        ""
    };
    let _ = write!(
        out,
        r#"<w:footnotePr><w:pos w:val="{note_position}"/><w:numStart w:val="{}"/>{restart}</w:footnotePr>"#,
        p.footnote_start.max(1)
    );
    if ends_notes(doc) {
        // Word numbers endnotes i, ii, iii unless told otherwise.
        let _ = write!(
            out,
            r#"<w:endnotePr><w:numFmt w:val="decimal"/><w:numStart w:val="{}"/></w:endnotePr>"#,
            p.footnote_start.max(1)
        );
    }
    let own = out.split_off(inside);
    out.push_str(&word_settings::section(own, sec));
    out.push_str("</w:sectPr>");
}

/// Cells and rows are written as `w:tbl`. Cell widths come later with
/// table layout; for now columns share the text width equally.
/// The parts holding headers and footers that have text: the story, the
/// part's file name and its relationship id.
pub(super) fn header_parts(doc: &Document) -> Vec<(usize, StoryId, String, String)> {
    let mut out = Vec::new();
    let sections = doc.sections().len();
    for k in 0..sections {
        if !doc.has_own_headers(k) {
            continue;
        }
        for id in StoryId::HEADERS {
            // The first section leaves out empty ones that are as Quill
            // reads a missing one. A later section with its own writes
            // them all: one it leaves out would show the section before's
            // in Word.
            let story = doc.header_story(k, id);
            let empty = *story == blank_header(&doc.styles, id)
                && story.paras.iter().all(|p| p.bookmarks.is_empty());
            if k == 0 && empty {
                continue;
            }
            let n = out.len() + 1;
            let kind = if id.is_footer() { "footer" } else { "header" };
            out.push((k, id, format!("{kind}{n}.xml"), format!("rIdH{n}")));
        }
    }
    out
}

/// Whether the notes are written as endnotes.
fn ends_notes(doc: &Document) -> bool {
    matches!(
        doc.props.footnote_position,
        FootnotePosition::EndOfSection | FootnotePosition::EndOfDocument
    )
}

/// comments.xml: each annotation with who wrote it and when, its own
/// mark written as `annotationRef`.
/// The lists as Word's numbering part (ECMA-376 Part 1, 17.9): each list
/// definition as a w:abstractNum numbered by its place, and each list as
/// a w:num numbered from one, in the order the schema gives their parts.
fn numbering_xml(doc: &Document, ids: &[String]) -> String {
    let numbering = &doc.styles.numbering;
    let mut out =
        format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:numbering {W_NS}>"#);
    for (i, d) in numbering.definitions.iter().enumerate() {
        list_definition_xml(doc, ids, (&i.to_string(), d), &mut out);
    }
    for (i, l) in numbering.lists.iter().enumerate() {
        let names = (&*(i + 1).to_string(), &*l.definition.to_string());
        list_xml(doc, ids, (names, l), &mut out);
    }
    out.push_str("</w:numbering>");
    out
}

/// A numbering part with no lists in it.
pub(super) fn no_lists() -> String {
    numbering_xml(&Document::default(), &[])
}

/// A list definition (w:abstractNum) that the file calls `i`.
pub(super) fn list_definition_xml(
    doc: &Document,
    ids: &[String],
    (i, d): (&str, &ListDefinition),
    out: &mut String,
) {
    let _ = write!(out, r#"<w:abstractNum w:abstractNumId="{i}">"#);
    if d.nsid != 0 {
        let _ = write!(out, r#"<w:nsid w:val="{:08X}"/>"#, d.nsid);
    }
    let kind = match d.kind {
        ListKind::SingleLevel => "singleLevel",
        ListKind::HybridMultilevel => "hybridMultilevel",
        ListKind::Multilevel => "multilevel",
    };
    let _ = write!(out, r#"<w:multiLevelType w:val="{kind}"/>"#);
    if d.template != 0 {
        let _ = write!(out, r#"<w:tmpl w:val="{:08X}"/>"#, d.template);
    }
    if !d.name.is_empty() {
        let _ = write!(out, r#"<w:name w:val="{}"/>"#, esc(&d.name));
    }
    if let Some(s) = &d.style_link {
        let _ = write!(out, r#"<w:styleLink w:val="{}"/>"#, esc(s));
    }
    if let Some(s) = &d.num_style_link {
        let _ = write!(out, r#"<w:numStyleLink w:val="{}"/>"#, esc(s));
    }
    for (k, l) in d.levels.iter().enumerate() {
        list_level_xml(doc, ids, out, k, l);
    }
    out.push_str("</w:abstractNum>");
}

/// A list (w:num) that the file calls `id`, on the definition it calls `on`.
pub(super) fn list_xml(
    doc: &Document,
    ids: &[String],
    ((id, on), l): ((&str, &str), &ListInstance),
    out: &mut String,
) {
    let _ = write!(
        out,
        r#"<w:num w:numId="{id}"><w:abstractNumId w:val="{on}"/>"#
    );
    for o in &l.overrides {
        let _ = write!(out, r#"<w:lvlOverride w:ilvl="{}">"#, o.level);
        if let Some(start) = o.start {
            let _ = write!(out, r#"<w:startOverride w:val="{start}"/>"#);
        }
        if let Some(level) = &o.definition {
            list_level_xml(doc, ids, out, o.level as usize, level);
        }
        out.push_str("</w:lvlOverride>");
    }
    out.push_str("</w:num>");
}

/// One list level (w:lvl, 17.9.6), its parts in the schema's order. Its
/// paragraph format is only what Word allows there: the number's tab and
/// the indents ([MS-OI29500], the note on 17.9.22).
fn list_level_xml(
    doc: &Document,
    ids: &[String],
    out: &mut String,
    k: usize,
    l: &quill_core::numbering::ListLevel,
) {
    use quill_core::numbering::{LevelAlign, LevelSuffix};
    let _ = write!(
        out,
        r#"<w:lvl w:ilvl="{k}"><w:start w:val="{}"/>"#,
        l.start.max(0)
    );
    match &l.custom {
        Some(f) => {
            let _ = write!(
                out,
                r#"<w:numFmt w:val="{}" w:format="{}"/>"#,
                esc(&l.format),
                esc(f)
            );
        }
        None => {
            let format = match l.format.as_str() {
                "lowerAlphabetic" => "lowerLetter",
                "upperAlphabetic" => "upperLetter",
                other => other,
            };
            let _ = write!(out, r#"<w:numFmt w:val="{}"/>"#, esc(format));
        }
    }
    if let Some(r) = l.restart {
        let _ = write!(out, r#"<w:lvlRestart w:val="{}"/>"#, r.min(7));
    }
    if let Some(id) = l.style.and_then(|id| ids.get(id as usize)) {
        let _ = write!(out, r#"<w:pStyle w:val="{}"/>"#, esc(id));
    }
    if l.legal {
        out.push_str("<w:isLgl/>");
    }
    match l.suffix {
        LevelSuffix::Tab => {}
        LevelSuffix::Space => out.push_str(r#"<w:suff w:val="space"/>"#),
        LevelSuffix::Nothing => out.push_str(r#"<w:suff w:val="nothing"/>"#),
    }
    let _ = write!(out, r#"<w:lvlText w:val="{}"/>"#, esc(&l.text));
    let jc = match l.align {
        LevelAlign::Start => "left",
        LevelAlign::Center => "center",
        LevelAlign::End => "right",
    };
    let _ = write!(out, r#"<w:lvlJc w:val="{jc}"/>"#);
    let mut ppr = String::new();
    if let Some(t) = l.tab {
        let _ = write!(ppr, r#"<w:tabs><w:tab w:val="num" w:pos="{t}"/></w:tabs>"#);
    }
    if l.left != 0 || l.hanging != 0 {
        if l.hanging >= 0 {
            let _ = write!(
                ppr,
                r#"<w:ind w:left="{}" w:hanging="{}"/>"#,
                l.left, l.hanging
            );
        } else {
            let _ = write!(
                ppr,
                r#"<w:ind w:left="{}" w:firstLine="{}"/>"#,
                l.left, -l.hanging
            );
        }
    }
    if !ppr.is_empty() {
        let _ = write!(out, "<w:pPr>{ppr}</w:pPr>");
    }
    if l.chp.mask != 0 || l.chp.props.word != 0 {
        let mut c = CharProps {
            word: l.chp.props.word,
            ..Default::default()
        };
        CharacterFormat::copy_fields(&mut c, l.chp.props, l.chp.mask);
        let r = rpr(doc, &c, &CharProps::default());
        if !r.is_empty() {
            let _ = write!(out, "<w:rPr>{r}</w:rPr>");
        }
    }
    out.push_str("</w:lvl>");
}

fn comments_xml(doc: &Document, ids: &[String]) -> String {
    let mut out =
        format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:comments {W_NS}>"#);
    let ranges = doc.annotation_ranges();
    let mut seen = std::collections::HashSet::new();
    for id in quill_core::notes::annotation_ids(&doc.main.paras) {
        if !seen.insert(id) {
            continue;
        }
        let info = doc.annotation_info.get(&id).cloned().unwrap_or_default();
        let mut body = String::new();
        let paras = ranges.get(&id).map_or(Vec::new(), |r| {
            crate::export::annotation_paras(&doc.annotations.paras[r.clone()])
        });
        blocks(doc, ids, &paras, &mut body);
        let own = format!(r#"<w:commentReference w:id="{id}"/>"#);
        let mut body = body.replace(&own, "<w:annotationRef/>");
        // As for notes: a comment document.xml refers to must exist.
        if body.is_empty() {
            body.push_str(EMPTY_PARAGRAPH);
        }
        // Replies and resolved state name a comment by its last
        // paragraph's id.
        if let Some(at) = body.rfind("<w:p>") {
            body.replace_range(
                at..at + "<w:p>".len(),
                &format!(
                    r#"<w:p w14:paraId="{}" w14:textId="77777777">"#,
                    para_id(id)
                ),
            );
        }
        // Older annotations have only the day.
        let date = match info.date.len() {
            0 => String::new(),
            10 => format!(r#" w:date="{}T00:00:00Z""#, esc(&info.date)),
            _ => format!(r#" w:date="{}""#, esc(&info.date)),
        };
        let _ = write!(
            out,
            r#"<w:comment w:id="{id}" w:author="{}" w:initials="{}"{date}>{body}</w:comment>"#,
            esc(&info.author),
            esc(&info.initials)
        );
    }
    out.push_str("</w:comments>");
    out
}

/// The `w14:paraId` of annotation `id`'s last paragraph: 8 hex digits,
/// below 0x80000000 as Word requires.
fn para_id(id: u32) -> String {
    format!("{:08X}", 0x1000_0000 | (id & 0x0FFF_FFFF))
}

/// commentsExtended.xml: which comment each one replies to, and which are
/// resolved.
fn comments_extended_xml(doc: &Document) -> String {
    let mut out = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w15:commentsEx xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" mc:Ignorable="w15">"#,
    );
    let live = quill_core::notes::annotation_ids(&doc.main.paras);
    for &id in &live {
        let info = doc.annotation_info.get(&id).cloned().unwrap_or_default();
        let _ = write!(out, r#"<w15:commentEx w15:paraId="{}""#, para_id(id));
        if let Some(parent) = info.parent.filter(|p| live.contains(p)) {
            let _ = write!(out, r#" w15:paraIdParent="{}""#, para_id(parent));
        }
        let _ = write!(out, r#" w15:done="{}"/>"#, u8::from(info.done));
    }
    out.push_str("</w15:commentsEx>");
    out
}

/// The body of a note or comment with no text of its own: Word needs at
/// least one paragraph in each.
const EMPTY_PARAGRAPH: &str = "<w:p></w:p>";

/// footnotes.xml (or endnotes.xml): Word's two separators, then each
/// note, its own mark written as `footnoteRef`.
fn notes_xml(doc: &Document, ids: &[String], end: bool) -> String {
    let (root, el, r) = if end {
        ("endnotes", "endnote", "endnoteRef")
    } else {
        ("footnotes", "footnote", "footnoteRef")
    };
    let mut out = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:{root} {W_NS}><w:{el} w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:{el}><w:{el} w:type="continuationSeparator" w:id="0"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:{el}>"#
    );
    let ranges = doc.note_ranges();
    let mut seen = std::collections::HashSet::new();
    for id in quill_core::notes::note_ids(&doc.main.paras) {
        if !seen.insert(id) {
            continue;
        }
        let mut body = String::new();
        let paras = ranges
            .get(&id)
            .map_or(&[][..], |r| &doc.notes.paras[r.clone()]);
        blocks(doc, ids, paras, &mut body);
        let own = format!(r#"<w:footnoteReference w:id="{id}"/>"#);
        let custom = format!(r#"<w:footnoteReference w:customMarkFollows="1" w:id="{id}"/>"#);
        let mut body = body
            .replace(&own, &format!("<w:{r}/>"))
            .replace(&custom, "");
        // document.xml refers to every note, so one with no text is still
        // written: Word refuses a file whose reference names no note.
        if body.is_empty() {
            body.push_str(EMPTY_PARAGRAPH);
        }
        let _ = write!(out, r#"<w:{el} w:id="{id}">{body}</w:{el}>"#);
    }
    let _ = write!(out, "</w:{root}>");
    out
}

fn header_xml(doc: &Document, ids: &[String], section: usize, id: StoryId) -> String {
    let tag = if id.is_footer() { "ftr" } else { "hdr" };
    let mut out = String::new();
    let _ = write!(
        out,
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:{tag} {W_NS}>"#
    );
    blocks(doc, ids, &doc.header_story(section, id).paras, &mut out);
    let _ = write!(out, "</w:{tag}>");
    out
}

/// Where each comment's text starts and ends in the main text, as
/// (paragraph, byte offset) -> comment ids, while document.xml is being
/// written.
#[derive(Default)]
pub(crate) struct CommentEdges {
    pub(crate) starts: std::collections::HashMap<(usize, usize), Vec<u32>>,
    pub(crate) ends: std::collections::HashMap<(usize, usize), Vec<u32>>,
}

/// Where a table of contents and an index made earlier are in the main text.
type ContentRanges = (
    Option<std::ops::Range<usize>>,
    Option<std::ops::Range<usize>>,
);

thread_local! {
    static COMMENT_EDGES: std::cell::RefCell<CommentEdges> = Default::default();
    static CONTENT_RANGES: std::cell::RefCell<Option<ContentRanges>> = Default::default();
}

/// The ranges `document_xml` found for this save, or a fresh look.
fn content_ranges(doc: &Document) -> ContentRanges {
    CONTENT_RANGES
        .with(|c| c.borrow().clone())
        .unwrap_or_else(|| (doc.existing_toc(), index_range(doc)))
}

/// The index Quill writes as its own INDEX field: one laid out as Quill's
/// is. An index with its field kept from another program (marked text, see
/// `kept_field_mark`) is written as that field instead.
fn index_range(doc: &Document) -> Option<std::ops::Range<usize>> {
    let range = doc.existing_index()?;
    // A nearby caption is unrelated. Only an INDEX enclosing the
    // entries replaces the native field. The section can end on a blank.
    let mut entries = range.clone().filter(|&i| !doc.main.paras[i].is_empty());
    let first = entries.next()?;
    let last = entries.next_back().unwrap_or(first);
    let kept = quill_core::contents::field_pairs(&doc.main.paras)
        .iter()
        .any(|pair| {
            pair.first <= first
                && pair.last >= last
                && pair.start.text.split_whitespace().next() == Some("INDEX")
        });
    (!kept).then_some(range)
}

pub(crate) fn comment_edges(doc: &Document) -> CommentEdges {
    let live = quill_core::notes::annotation_ids(&doc.main.paras);
    // Each comment's first and last (paragraph, offset).
    type Span = ((usize, usize), (usize, usize));
    let mut span: std::collections::HashMap<u32, Span> = Default::default();
    for (i, p) in doc.main.paras.iter().enumerate() {
        for (s, e, c) in p.run_bounds() {
            if c.comment != 0 && live.contains(&c.comment) {
                span.entry(c.comment).or_insert(((i, s), (i, e))).1 = (i, e);
            }
        }
    }
    let mut edges = CommentEdges::default();
    let mut ids: Vec<_> = span.into_iter().collect();
    ids.sort();
    for (id, (start, end)) in ids {
        edges.starts.entry(start).or_default().push(id);
        edges.ends.entry(end).or_default().push(id);
    }
    edges
}

/// Which paragraph of the main text `p` is, if it is one.
pub(crate) fn main_index(doc: &Document, p: &Paragraph) -> Option<usize> {
    let paras = &doc.main.paras;
    let base = paras.as_ptr() as usize;
    let at = (p as *const Paragraph as usize).checked_sub(base)?;
    let i = at / std::mem::size_of::<Paragraph>();
    (i < paras.len() && std::ptr::eq(&paras[i], p)).then_some(i)
}

/// The comment range marks at `(para, offset)` of the main text.
fn comment_marks(out: &mut String, at: Option<(usize, usize)>, start: bool) {
    let Some(at) = at else {
        return;
    };
    COMMENT_EDGES.with(|e| {
        let e = e.borrow();
        let map = if start { &e.starts } else { &e.ends };
        for id in map.get(&at).into_iter().flatten() {
            let tag = if start {
                "commentRangeStart"
            } else {
                "commentRangeEnd"
            };
            let _ = write!(out, r#"<w:{tag} w:id="{id}"/>"#);
        }
    });
}

fn document_xml(doc: &Document, ids: &[String]) -> String {
    COMMENT_EDGES.with(|e| *e.borrow_mut() = comment_edges(doc));
    CONTENT_RANGES.with(|c| *c.borrow_mut() = Some((doc.existing_toc(), index_range(doc))));
    let out = document_body(doc, ids);
    COMMENT_EDGES.with(|e| *e.borrow_mut() = CommentEdges::default());
    CONTENT_RANGES.with(|c| *c.borrow_mut() = None);
    out
}

fn document_body(doc: &Document, ids: &[String]) -> String {
    let mut out = String::with_capacity(doc.main.paras.len() * 200);
    let _ = write!(
        out,
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document {W_NS}><w:body>"#
    );
    blocks(doc, ids, &doc.main.paras, &mut out);
    section_props(doc, doc.sections().len() - 1, &doc.section, &mut out);
    out.push_str("</w:body></w:document>");
    out
}

/// A table: its grid (every cell edge in any row), then the rows with each
/// cell's width, span, borders and shading. `paras` are those of the table
/// and what is in its cells, and the table is in a cell `outer` tables
/// deep (0 for one in the body).
/// A table row's paragraph range and its properties.
type TableRow = (quill_core::table::Row, quill_core::RowProps);

/// The column edges of a table: every row's lefts and its right edge,
/// sorted and without repeats.
fn table_edges(rows: &[TableRow], text_width: i32) -> Vec<i32> {
    let mut edges: Vec<i32> = Vec::new();
    for (_, props) in rows {
        let lefts = props.lefts(text_width);
        edges.extend(&lefts);
        edges.push(lefts[0].saturating_add(props.width()));
    }
    edges.sort_unstable();
    edges.dedup();
    edges
}

/// The alignment attribute value of a table row.
fn align_attr(align: quill_core::Align) -> &'static str {
    match align {
        quill_core::Align::Center => "center",
        quill_core::Align::Right => "right",
        _ => "left",
    }
}

/// Accessibility text and floating position for w:tblPr.
fn table_open_attrs(rows: &[TableRow]) -> (String, String) {
    let mut alt = String::new();
    if let Some(text) = rows.iter().find_map(|(_, p)| p.alt.as_ref()) {
        for (name, value) in [
            ("tblCaption", &text.title),
            ("tblDescription", &text.description),
        ] {
            if !value.is_empty() {
                let _ = write!(alt, r#"<w:{name} w:val="{}"/>"#, escape_attr(value));
            }
        }
    }
    let mut float = String::new();
    if let Some(f) = &rows[0].1.float {
        float_pr(&mut float, f);
    }
    (alt, float)
}

/// A row's own exceptions to the table's properties (cell spacing,
/// indent, cell margins), then its row properties: keeping, grid before,
/// alignment, height and header repeat.
fn write_row_props(
    out: &mut String,
    props: &quill_core::RowProps,
    first: &quill_core::RowProps,
    edges: &[i32],
    lefts: &[i32],
) {
    // A centered or right-aligned row keeps its indent for when it is
    // aligned left again; Word ignores it. A row whose cells are
    // further apart or closer than the first row's says so.
    let mut own = String::new();
    if props.cell_spacing != first.cell_spacing {
        let _ = write!(
            own,
            r#"<w:tblCellSpacing w:w="{}" w:type="dxa"/>"#,
            props.cell_spacing
        );
    }
    if props.align != quill_core::Align::Left {
        let _ = write!(
            own,
            r#"<w:tblInd w:w="{}" w:type="dxa"/>"#,
            props.indent - props.gap / 2
        );
    }
    if props.gap != first.gap
        || props.spacing.pad_top != first.spacing.pad_top
        || props.spacing.pad_bottom != first.spacing.pad_bottom
    {
        let _ = write!(
            own,
            r#"<w:tblCellMar><w:top w:w="{}" w:type="dxa"/><w:left w:w="{}" w:type="dxa"/><w:bottom w:w="{}" w:type="dxa"/><w:right w:w="{}" w:type="dxa"/></w:tblCellMar>"#,
            props.spacing.pad_top,
            props.gap / 2,
            props.spacing.pad_bottom,
            props.gap - props.gap / 2
        );
    }
    if !own.is_empty() {
        let _ = write!(out, "<w:tblPrEx>{own}</w:tblPrEx>");
    }
    out.push_str("<w:trPr>");
    let inside = out.len();
    if props.keep_whole {
        out.push_str("<w:cantSplit/>");
    }
    // A row that starts further in than the table skips grid columns.
    let before = edges.iter().filter(|&&e| e < lefts[0]).count();
    if before > 0 {
        let _ = write!(
            out,
            r#"<w:gridBefore w:val="{before}"/><w:wBefore w:w="{}" w:type="dxa"/>"#,
            lefts[0] - edges[0]
        );
    }
    let jc = align_attr(props.align);
    let _ = write!(out, r#"<w:jc w:val="{jc}"/>"#);
    match props.height {
        quill_core::RowHeight::Auto => {}
        quill_core::RowHeight::AtLeast(h) => {
            let _ = write!(out, r#"<w:trHeight w:val="{h}" w:hRule="atLeast"/>"#);
        }
        quill_core::RowHeight::Exactly(h) => {
            let _ = write!(out, r#"<w:trHeight w:val="{h}" w:hRule="exact"/>"#);
        }
    }
    if props.repeat_header {
        out.push_str("<w:tblHeader/>");
    }
    let own = out.split_off(inside);
    out.push_str(&word_settings::plain(Place::Row, own, props.word));
    out.push_str("</w:trPr>");
}

/// A cell's w:tcPr: width, grid span, vertical merge, borders, shading,
/// padding, vertical alignment and hidden mark. The caller writes the
/// cell's blocks and closes the cell after them.
fn write_cell(
    out: &mut String,
    cell: &quill_core::props::CellProps,
    span: usize,
    merged: quill_core::table::Merged,
    outlined: bool,
) {
    out.push_str("<w:tc><w:tcPr>");
    let inside = out.len();
    let _ = write!(out, r#"<w:tcW w:w="{}" w:type="dxa"/>"#, cell.width);
    if span > 1 {
        let _ = write!(out, r#"<w:gridSpan w:val="{span}"/>"#);
    }
    match merged {
        // Word marks a merge's top cell even with nothing merged under it.
        quill_core::table::Merged::No if cell.vmerge == quill_core::props::VMerge::Restart => {
            out.push_str(r#"<w:vMerge w:val="restart"/>"#)
        }
        quill_core::table::Merged::No => {}
        quill_core::table::Merged::Top(_) => out.push_str(r#"<w:vMerge w:val="restart"/>"#),
        quill_core::table::Merged::Under => out.push_str("<w:vMerge/>"),
    }
    cell_borders(out, cell, outlined);
    if cell.shading_color.is_some() {
        let _ = write!(
            out,
            r#"<w:shd w:val="clear" w:color="auto" w:fill="{}"/>"#,
            fill_attr(cell.shading_color)
        );
    }
    // A cell's own padding, on the sides it sets.
    let pad = &cell.pad;
    if pad != &quill_core::CellPad::default() {
        out.push_str("<w:tcMar>");
        for (name, side) in [
            ("top", pad.top),
            ("left", pad.left),
            ("bottom", pad.bottom),
            ("right", pad.right),
        ] {
            if let Some(t) = side {
                let _ = write!(out, r#"<w:{name} w:w="{t}" w:type="dxa"/>"#);
            }
        }
        out.push_str("</w:tcMar>");
    }
    match cell.valign {
        quill_core::props::VAlign::Top => {}
        quill_core::props::VAlign::Center => out.push_str(r#"<w:vAlign w:val="center"/>"#),
        quill_core::props::VAlign::Bottom => out.push_str(r#"<w:vAlign w:val="bottom"/>"#),
    }
    if cell.hide_mark {
        out.push_str("<w:hideMark/>");
    }
    let own = out.split_off(inside);
    out.push_str(&word_settings::cell(own, cell));
    out.push_str("</w:tcPr>");
}

fn table(
    doc: &Document,
    ids: &[String],
    paras: &[Paragraph],
    outer: u8,
    fields: &mut FieldMarks,
    offset: usize,
    out: &mut String,
) {
    let text_width = doc.props.text_width();
    let mut rows: Vec<TableRow> = Vec::new();
    let mut i = 0;
    while let Some(r) = quill_core::table::row_at_level(paras, i, outer + 1) {
        i = r.end + 1;
        let props = quill_core::table::row_props(paras, &r, text_width);
        rows.push((r, props));
    }
    if rows.is_empty() {
        for (i, p) in paras.iter().enumerate() {
            paragraph(
                doc,
                ids,
                p,
                fields.remove(&(offset + i)).unwrap_or_default(),
                out,
            );
        }
        return;
    }
    let all: Vec<_> = rows.iter().map(|(_, p)| p.clone()).collect();
    let merged = quill_core::table::merges(&all, text_width);
    let mut start = 0;
    for end in 1..=rows.len() {
        if end == rows.len() || starts_table(&all[start..end], &all[end], &merged[end]) {
            let part = TablePart {
                paras,
                offset,
                rows: &rows[start..end],
                merged: &merged[start..end],
            };
            table_part(doc, ids, &part, outer, fields, out);
            start = end;
        }
    }
}

/// Whether `row` starts a table of its own under the rows `above`. Tables that touch
/// have no paragraph between them, and each keeps its own place, description
/// and room round it. Cells merged across them keep them one table.
fn starts_table(
    above: &[quill_core::RowProps],
    row: &quill_core::RowProps,
    merged: &[quill_core::table::Merged],
) -> bool {
    let Some(last) = above.last() else {
        return false;
    };
    // Only rows with space between their cells have the outline, which is
    // the whole table's (see `spacing_pr`).
    let outlined = above.iter().find(|r| r.cell_spacing > 0);
    let other_outline = row.cell_spacing > 0 && outlined.is_some_and(|r| r.outline != row.outline);
    !merged.contains(&quill_core::table::Merged::Under)
        && (row.float != last.float
            || row.alt.is_some()
            || row.spacing.before > 0
            || last.spacing.after > 0
            || other_outline)
}

/// Rows written as one `w:tbl`, and which of their cells are merged down.
struct TablePart<'a> {
    /// The paragraphs the rows count from, and how far into the story
    /// those start.
    paras: &'a [Paragraph],
    offset: usize,
    rows: &'a [TableRow],
    merged: &'a [Vec<quill_core::table::Merged>],
}

/// One table of those `table` finds among `paras`.
fn table_part(
    doc: &Document,
    ids: &[String],
    part: &TablePart,
    outer: u8,
    fields: &mut FieldMarks,
    out: &mut String,
) {
    let text_width = doc.props.text_width();
    let (rows, merged) = (part.rows, part.merged);
    let edges = table_edges(rows, text_width);
    let first = &rows[0].1;
    let jc = align_attr(first.align);
    let (alt, float) = table_open_attrs(rows);
    let (spacing, outline) = spacing_pr(rows);
    let own = format!(
        r#"{float}<w:tblW w:w="0" w:type="auto"/><w:jc w:val="{jc}"/>{spacing}<w:tblInd w:w="{}" w:type="dxa"/>{outline}<w:tblLayout w:type="fixed"/><w:tblCellMar><w:top w:w="{}" w:type="dxa"/><w:left w:w="{}" w:type="dxa"/><w:bottom w:w="{}" w:type="dxa"/><w:right w:w="{}" w:type="dxa"/></w:tblCellMar><w:tblLook w:val="0000"/>{alt}"#,
        edges[0],
        first.spacing.pad_top,
        first.gap / 2,
        first.spacing.pad_bottom,
        first.gap - first.gap / 2
    );
    let own = word_settings::plain(Place::Table, own, first.table_word);
    let _ = write!(out, "<w:tbl><w:tblPr>{own}</w:tblPr><w:tblGrid>");
    for w in edges.windows(2) {
        let _ = write!(out, r#"<w:gridCol w:w="{}"/>"#, w[1].saturating_sub(w[0]));
    }
    out.push_str("</w:tblGrid>");
    for (ri, (row, props)) in rows.iter().enumerate() {
        let lefts = props.lefts(text_width);
        out.push_str("<w:tr>");
        write_row_props(out, props, first, &edges, &lefts);
        for (k, &(a, b)) in row.cells.iter().enumerate() {
            let cell = &props.cells[k];
            let l = lefts[k];
            let r = l.saturating_add(cell.width);
            let span = crate::odt::edges_between(&edges, l, r).max(1);
            // The table's outline is also the outside line of the cells
            // in a row without spacing, unless they say otherwise.
            let outlined = !outline.is_empty() && props.cell_spacing == 0;
            write_cell(out, cell, span, merged[ri][k], outlined);
            blocks_at(
                doc,
                ids,
                &part.paras[a..=b],
                outer + 1,
                fields,
                part.offset + a,
                out,
            );
            out.push_str("</w:tc>");
        }
        out.push_str("</w:tr>");
    }
    out.push_str("</w:tbl>");
}

/// A table's w:tblCellSpacing and, round the cells it sets apart, its
/// outline as w:tblBorders. The spacing is the first row's; the outline is
/// that of the first row to have spacing. Both empty without any.
fn spacing_pr(rows: &[TableRow]) -> (String, String) {
    let (mut spacing, mut outline) = (String::new(), String::new());
    let first = &rows[0].1;
    if first.cell_spacing > 0 {
        let _ = write!(
            spacing,
            r#"<w:tblCellSpacing w:w="{}" w:type="dxa"/>"#,
            first.cell_spacing
        );
    }
    if let Some((_, spaced)) = rows.iter().find(|(_, p)| p.cell_spacing > 0) {
        let o = &spaced.outline;
        if !o.is_none() {
            outline.push_str("<w:tblBorders>");
            border(&mut outline, "top", &o.top, false);
            border(&mut outline, "left", &o.left, false);
            border(&mut outline, "bottom", &o.bottom, false);
            border(&mut outline, "right", &o.right, false);
            outline.push_str("</w:tblBorders>");
        }
    }
    (spacing, outline)
}

/// A cell's own lines. `outlined` when the table has lines it would take
/// where it has none.
fn cell_borders(out: &mut String, cell: &quill_core::props::CellProps, outlined: bool) {
    let edges = &cell.borders;
    let diagonals = [("tl2br", &cell.diagonal_down), ("tr2bl", &cell.diagonal_up)];
    if !outlined && edges.is_none() && diagonals.iter().all(|(_, line)| line.is_none()) {
        return;
    }
    out.push_str("<w:tcBorders>");
    border(out, "top", &edges.top, false);
    border(out, "left", &edges.left, false);
    border(out, "bottom", &edges.bottom, edges.shadow);
    border(out, "right", &edges.right, edges.shadow);
    for (name, line) in diagonals {
        if !line.is_none() {
            border(out, name, line, false);
        }
    }
    out.push_str("</w:tcBorders>");
}

/// The hidden field marks of a story, by paragraph.
type FieldMarks = std::collections::HashMap<usize, Vec<quill_core::contents::EntrySpan>>;

/// The kind of a mark left out of the file.
const LOOSE_MARK: char = 'x';

/// Paragraphs and tables.
fn blocks(doc: &Document, ids: &[String], paras: &[Paragraph], out: &mut String) {
    // Pair once per story, including paragraphs inside table cells.
    let mut fields = FieldMarks::new();
    for pair in quill_core::contents::field_pairs(paras) {
        fields.entry(pair.first).or_default().push(pair.start);
        fields.entry(pair.last).or_default().push(pair.end);
    }
    // One end of a field whose other end is gone is not written.
    for (para, start, end) in quill_core::contents::loose_field_marks(paras) {
        let loose = quill_core::contents::EntrySpan {
            kind: LOOSE_MARK,
            flags: String::new(),
            text: String::new(),
            start,
            end,
        };
        fields.entry(para).or_default().push(loose);
    }
    blocks_at(doc, ids, paras, 0, &mut fields, 0, out);
}

/// The paragraphs of a story or cell that is `level` tables deep. Those
/// deeper make tables in it. The offset counts paragraphs from the story start.
fn blocks_at(
    doc: &Document,
    ids: &[String],
    paras: &[Paragraph],
    level: u8,
    fields: &mut FieldMarks,
    offset: usize,
    out: &mut String,
) {
    let mut i = 0;
    while i < paras.len() {
        if paras[i].pap.level() <= level {
            paragraph(
                doc,
                ids,
                &paras[i],
                fields.remove(&(offset + i)).unwrap_or_default(),
                out,
            );
            i += 1;
            continue;
        }
        // A table: rows end at row marks, cells at cell marks.
        let start = i;
        let mut end = i;
        while end < paras.len() && paras[end].pap.level() > level {
            end += 1;
        }
        table(
            doc,
            ids,
            &paras[start..end],
            level,
            fields,
            offset + start,
            out,
        );
        i = end;
    }
}

/// Styles the document needs: Normal, every style a paragraph uses, every
/// style those are based on or followed by, and all user styles.
fn styles_to_write(doc: &Document) -> Vec<StyleId> {
    // The whole sheet: a style used only in the notes, or one redefined
    // but not used yet, is part of the document too.
    (0..doc.styles.styles.len() as StyleId).collect()
}

/// The definition of the character style in place `i`, called `name`.
pub(super) fn character_style(doc: &Document, (i, name): (usize, &str), out: &mut String) {
    let style = &doc.styles.characters[i];
    let own = format!(r#"<w:name w:val="{}"/>"#, esc(&style.name));
    let own = word_settings::plain(Place::Style, own, style.word);
    let props = rpr_values(
        doc,
        &style.format.props,
        &CharProps::default(),
        style.format.mask,
        Highlighter::Shading,
    );
    let _ = write!(
        out,
        r#"<w:style w:type="character" w:styleId="{name}">{own}<w:rPr>{props}</w:rPr></w:style>"#
    );
}

/// The definition of paragraph style `id`. The styles have `ids` and `names`
/// by their numbers.
pub(super) fn paragraph_style(
    doc: &Document,
    (ids, style_names): (&[String], &[String]),
    id: StyleId,
    out: &mut String,
) {
    let normal = doc.styles.get(0);
    let defaults = CharProps {
        font: normal.chp.font,
        size: normal.chp.size,
        ..Default::default()
    };
    let s = doc.styles.get(id);
    let (base_pap, base_chp) = match s.based_on {
        Some(b) => (doc.styles.get(b).pap.clone(), doc.styles.get(b).chp),
        None => (ParaProps::default(), defaults),
    };
    let _ = write!(
        out,
        r#"<w:style w:type="paragraph"{} w:styleId="{}">"#,
        if id == 0 { r#" w:default="1""# } else { "" },
        esc(&ids[id as usize]),
    );
    let level = doc.styles.heading_level(id);
    let mut own = format!(r#"<w:name w:val="{}"/>"#, esc(&style_names[id as usize]));
    if let Some(b) = s.based_on {
        let _ = write!(own, r#"<w:basedOn w:val="{}"/>"#, esc(&ids[b as usize]));
    }
    if s.next != id {
        let _ = write!(own, r#"<w:next w:val="{}"/>"#, esc(&ids[s.next as usize]));
    }
    // A heading made in Quill shows in Word's gallery of styles.
    if level.is_some() && s.word == 0 {
        own.push_str(r#"<w:uiPriority w:val="9"/><w:qFormat/>"#);
    }
    out.push_str(&word_settings::plain(Place::Style, own, s.word));
    if let Some(level) = level {
        out.push_str("<w:pPr>");
        let mut p = ppr(&s.pap, &base_pap, true);
        let _ = write!(p, r#"<w:outlineLvl w:val="{}"/>"#, level - 1);
        let _ = write!(out, "{p}</w:pPr>");
    } else {
        let p = ppr(&s.pap, &base_pap, false);
        if !p.is_empty() {
            let _ = write!(out, "<w:pPr>{p}</w:pPr>");
        }
    }
    let r = rpr_for(doc, &s.chp, &base_chp, Highlighter::Shading);
    if !r.is_empty() {
        let _ = write!(out, "<w:rPr>{r}</w:rPr>");
    }
    out.push_str("</w:style>");
}

fn styles_xml(doc: &Document, ids: &[String]) -> String {
    let normal = doc.styles.get(0);
    let defaults = CharProps {
        font: normal.chp.font,
        size: normal.chp.size,
        ..Default::default()
    };
    let font = esc(doc.font_name(defaults.font));
    let mut out = String::new();
    let _ = write!(
        out,
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:styles {W_NS}><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="{font}" w:hAnsi="{font}" w:cs="{font}"/><w:sz w:val="{0}"/><w:szCs w:val="{0}"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr></w:pPr></w:pPrDefault></w:docDefaults>{1}"#,
        defaults.size,
        word_settings::latent_styles(doc.props.word)
    );
    let style_names = names::style_names(doc);
    for id in styles_to_write(doc) {
        paragraph_style(doc, (ids, &style_names), id, &mut out);
    }
    for i in 0..doc.styles.characters.len() {
        let name = names::character_id(i as u16 + 1);
        character_style(doc, (i, &name), &mut out);
    }
    out.push_str("</w:styles>");
    out
}

fn settings_xml(doc: &Document) -> String {
    let p = &doc.props;
    let mut extra = String::new();
    if let Some(view) = p.view {
        let val = match view {
            SavedView::Normal => "normal",
            SavedView::Outline => "outline",
            SavedView::PageLayout => "print",
        };
        let _ = write!(extra, r#"<w:view w:val="{val}"/>"#);
    }
    if p.mirror_margins {
        extra.push_str("<w:mirrorMargins/>");
    }
    if p.track_changes {
        extra.push_str("<w:trackRevisions/>");
    }
    let _ = write!(extra, r#"<w:defaultTabStop w:val="{}"/>"#, p.default_tab);
    if p.even_odd_headers {
        extra.push_str("<w:evenAndOddHeaders/>");
    }
    let _ = write!(
        extra,
        r#"<w:compat><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="{}"/></w:compat>"#,
        p.word_mode
    );
    let inside = word_settings::document(extra, p.word);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:settings {W_NS} xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">{inside}</w:settings>"#
    )
}

fn font_table_xml(doc: &Document) -> String {
    let mut out =
        format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:fonts {W_NS}>"#);
    // Word cannot open a file that lists a font with no name, which other
    // formats and older .qwp files may hold. A name of control characters
    // alone is empty once written, as XML cannot carry them.
    for f in doc.fonts.iter().filter(|f| !esc(f).is_empty()) {
        if let Some(alternate) = doc.font_alternates.get(&f.to_lowercase()) {
            let _ = write!(
                out,
                r#"<w:font w:name="{}"><w:altName w:val="{}"/></w:font>"#,
                esc(f),
                esc(alternate)
            );
        } else {
            let _ = write!(out, r#"<w:font w:name="{}"/>"#, esc(f));
        }
    }
    out.push_str("</w:fonts>");
    out
}

fn core_xml(doc: &Document, now: u64) -> String {
    let s = &doc.summary;
    let (y, mo, d) = zip::civil_from_days((now / 86_400) as i64);
    let t = now % 86_400;
    let stamp = format!(
        "{y:04}-{mo:02}-{d:02}T{:02}:{:02}:{:02}Z",
        t / 3600,
        t % 3600 / 60,
        t % 60
    );
    let mut o = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">"#,
    );
    let mut field = |tag: &str, v: &str| {
        if !v.is_empty() {
            let _ = write!(o, "<{tag}>{}</{tag}>", esc(v));
        }
    };
    field("dc:title", &s.title);
    field("dc:subject", &s.subject);
    field("dc:creator", &s.author);
    field("cp:keywords", &s.keywords);
    field("cp:version", &s.version);
    let _ = write!(
        o,
        r#"<dcterms:modified xsi:type="dcterms:W3CDTF">{stamp}</dcterms:modified>"#
    );
    o.push_str("</cp:coreProperties>");
    o
}
