//! Quill's own file format, `.qwp`: the document exactly as Quill holds it,
//! so saving never loses anything. .docx, RTF and text are for exchanging
//! documents with other programs. A Quill template, `.qwt`, is the same
//! format with the template flag set.
//!
//! A `.qwp` file is a ZIP archive:
//!
//! ```text
//! mimetype        "application/x-quillwp", stored first and uncompressed
//! meta.txt        a note for people: the format version and who wrote it
//! document.bin    the document (below)
//! objects/1.png   pictures, each file once however many entries share it
//! ```
//!
//! `document.bin` starts with the magic `QUILLDOC` and the format's major
//! and minor version (u16 each, little-endian). Then come fields, and
//! every value is made of fields too: a field is a tag, a length and that
//! many bytes, the tag and length as unsigned LEB128. Numbers are LEB128
//! (zigzag for signed ones), text is UTF-8, and a list is the same tag
//! repeated. A reader skips tags it does not know, so a newer minor
//! version can add fields, and such a file opens with a warning; a new
//! major version is refused. Fields that are missing take their default.
//! Files from Quill 0.35.0 (format 1.14) on must keep opening: read
//! `docs/qwp-compatibility.md` before changing the format, and keep the
//! specification, `docs/qwp-format-spec.md`, in step with this file.
//!
//! The ZIP's checksums are checked on reading, and what is read is
//! repaired rather than trusted: run lengths that do not fit the text,
//! and font, style and picture numbers that point nowhere.

mod bookmarks;

use quill_core::{APP_NAME, app_text};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use quill_core::bibstyle::BibStyle;
use quill_core::control::{Anchors, Control, ControlId, Field, Lock, Look, is_for_field};
use quill_core::document::{
    DocumentProps, FootnotePosition, LineNumbering, PageBorderDisplay, PageBorderLine, PageBorders,
    PageNumberFormat, SavedView, SavedWindow, SectionProps, SectionStart, SummaryInfo,
};
use quill_core::notes::AnnotationInfo;
use quill_core::props::{
    BorderLine, BorderStyle, Borders, CellProps, Frame, FrameH, FrameRel, FrameV, RowHeight,
    RowProps, Script, TabLeader, TableSpacing, VAlign, VMerge,
};
use quill_core::sources::{BibliographyOptions, Citation, CitationEntry, Name, Source, SourceKind};
use quill_core::{
    Align, CharProps, Crop, Document, ImageFormat, Kept, KeptFile, KeptKind, KeptLink, KeptTarget,
    LineSpacing, Mark, Object, ParaProps, Paragraph, Picture, Rgb, Run, Story, StoryId, Style,
    TabAlign, TabStop, Underline,
};

use crate::zip;

pub const MIMETYPE: &str = "application/x-quillwp";
const MAGIC: &[u8; 8] = b"QUILLDOC";
/// A file with a higher major version may hold things this Quill cannot
/// show, so it is refused; minor versions only add fields.
const MAJOR: u16 = 1;
/// 1.1: sections' own headers and footers. 1.2: bounded picture previews.
/// 1.3: hyperlinks. 1.4: tracked changes, and comments' ranges, replies and
/// resolved state. 1.5: live tables of contents. 1.6: solid shading colors.
/// 1.7: named character styles and direct-format masks. 1.8: paragraph styles
/// linked to a character style. 1.9: vertically merged cells. 1.10:
/// superscript and subscript as a flag, and each document's sizes for them.
/// 1.11: lists as Word defines them. 1.12: automatic paragraph spacing.
/// 1.13: sources, citations, the citation style and the live bibliography.
/// 1.14: bibliography entries are marked independently of paragraph style.
/// 1.15: the template flag, the window a document was saved from,
/// border line styles 7 to 15, Word's thin-thick lines, table rows'
/// cell spacing and the outline round spaced cells, and cells whose last
/// empty line the row leaves out (Word's hideMark). 1.16: a tab's own fill
/// character (leader 4, tag 5) and the character a Decimal tab lines up on
/// (tag 4). 1.17: a DOCX field boundary (CharProps tag 22). 1.18: Zotero's
/// citations and bibliographies: their codes (Document tag 19), the text
/// they show (CharProps tag 23) and Zotero's settings for the document
/// (DocumentProps tag 26). 1.19: the version of Word whose layout Word uses
/// for the document (DocumentProps tag 27), highlighted text (CharProps tag
/// 24), objects from Word kept as Word wrote them (Picture tag 20), and
/// Word's settings that Quill has nothing for (Document tag 20, named by
/// CharProps tag 25, ParaProps tag 26, Cell tag 14, Row tags 17 and 18,
/// Section tag 20, DocumentProps tag 28, Style tag 9 and CharacterStyle tag
/// 4), the fields of a form: what each is (Document tag 21) and the text in
/// it (Paragraph tag 9), and the bookmarks of a DOCX: what each is (Document tag
/// 22) and where it begins and ends (Paragraph tag 10).
const MINOR: u16 = 19;

/// Whether `bytes` is a `.qwp` file rather than some other ZIP (.docx).
pub fn is_quill(bytes: &[u8]) -> bool {
    zip::Archive::open(bytes)
        .ok()
        .and_then(|z| z.read("mimetype").ok().flatten())
        .is_some_and(|m| m == MIMETYPE.as_bytes())
}

// ----- writing -----

thread_local! {
    /// The settings from Word named by the file being written.
    static WORD_WRITTEN: RefCell<WordWritten> = Default::default();
    /// Those of the file being read: its numbers and this process's.
    static WORD_READ: RefCell<HashMap<u32, u32>> = Default::default();
    /// The fields of a form in the file being written.
    static CONTROLS_WRITTEN: RefCell<Vec<ControlId>> = Default::default();
    /// Those of the file being read.
    static CONTROLS_READ: RefCell<ControlsRead> = Default::default();
}

/// The fields of a form in a file being read.
#[derive(Default)]
struct ControlsRead {
    /// The file's numbers and this process's. One that the file has twice stands
    /// for nothing.
    ids: HashMap<u32, Option<ControlId>>,
    /// Something of them makes no sense. The text is there all the same.
    are_damaged: bool,
}

/// The sets of settings from Word (`quill_core::word_settings`) a file names,
/// numbered from one in the order it first names them, so that the same
/// document is always the same file.
#[derive(Default)]
struct WordWritten {
    numbers: HashMap<u32, u32>,
    order: Vec<u32>,
}

impl WordWritten {
    fn number(&mut self, id: u32) -> Option<u32> {
        if quill_core::word_settings::get(id).is_empty() {
            return None;
        }
        let next = self.order.len() as u32 + 1;
        let number = *self.numbers.entry(id).or_insert(next);
        if number == next {
            self.order.push(id);
        }
        Some(number)
    }
}

/// Fields being written.
#[derive(Default)]
struct Out(Vec<u8>);

fn leb(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let b = (v & 0x7F) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

impl Out {
    fn bytes(&mut self, tag: u32, data: &[u8]) {
        leb(&mut self.0, tag as u64);
        leb(&mut self.0, data.len() as u64);
        self.0.extend_from_slice(data);
    }

    fn uint(&mut self, tag: u32, v: u64) {
        let mut b = Vec::with_capacity(10);
        leb(&mut b, v);
        self.bytes(tag, &b);
    }

    fn int(&mut self, tag: u32, v: i64) {
        self.uint(tag, ((v << 1) ^ (v >> 63)) as u64);
    }

    fn flag(&mut self, tag: u32, v: bool) {
        self.uint(tag, v as u64);
    }

    /// Word's settings numbered `id`, when there are any: the number they
    /// have in this file's table of them (Document tag 20).
    fn word(&mut self, tag: u32, id: u32) {
        if let Some(number) = WORD_WRITTEN.with_borrow_mut(|w| w.number(id)) {
            self.uint(tag, number.into());
        }
    }

    fn text(&mut self, tag: u32, s: &str) {
        self.bytes(tag, s.as_bytes());
    }

    fn nest(&mut self, tag: u32, f: impl FnOnce(&mut Out)) {
        let mut inner = Out::default();
        f(&mut inner);
        self.bytes(tag, &inner.0);
    }
}

/// Write the document as a `.qwp` file, its entries dated `secs`.
pub fn write(doc: &Document, secs: u64) -> Vec<u8> {
    write_compact(&doc.compact_for_save(), secs)
}

/// Write an owned snapshot without making a second copy of its stories.
pub fn write_owned(doc: Document, secs: u64) -> Vec<u8> {
    write_compact(&doc.compact_owned_for_save(), secs)
}

/// The picture files a compact document needs, and each object's picture
/// and preview file names.
struct PackedPictures {
    files: Vec<(String, Arc<[u8]>)>,
    file_of: Vec<PictureFiles>,
}

/// The files of one picture.
struct PictureFiles {
    data: String,
    preview: Option<String>,
    /// Those of the object from Word it stands for, in the object's order.
    kept: Vec<String>,
}

/// Name every object's picture and preview file, adding each file once;
/// entries sharing data share the file. A compact document holds only
/// pictures.
fn pack_pictures(doc: &Document) -> PackedPictures {
    let mut files: Vec<(String, Arc<[u8]>)> = Vec::new();
    let mut file_of = Vec::new();
    for o in &doc.objects {
        let Object::Picture(p) = o else {
            unreachable!("compact documents contain no vacant objects")
        };
        let name = match files
            .iter()
            .find(|(_, d)| Arc::ptr_eq(d, &p.data) || *d == p.data)
        {
            Some((n, _)) => n.clone(),
            None => {
                let n = format!("objects/{}.{}", files.len() + 1, p.format.extension());
                files.push((n.clone(), p.data.clone()));
                n
            }
        };
        let preview = p.preview.as_ref().map(|data| {
            match files
                .iter()
                .find(|(_, d)| Arc::ptr_eq(d, data) || **d == **data)
            {
                Some((n, _)) => n.clone(),
                None => {
                    let n = format!("previews/{}.png", files.len() + 1);
                    files.push((n.clone(), data.clone()));
                    n
                }
            }
        });
        let mut kept = Vec::new();
        for f in p.kept.iter().flat_map(|k| &k.files) {
            let found = files
                .iter()
                .find(|(_, d)| Arc::ptr_eq(d, &f.data) || **d == *f.data);
            kept.push(match found {
                Some((n, _)) => n.clone(),
                None => {
                    let n = format!("kept/{}.{}", files.len() + 1, f.extension);
                    files.push((n.clone(), f.data.clone()));
                    n
                }
            });
        }
        file_of.push(PictureFiles {
            data: name,
            preview,
            kept,
        });
    }
    PackedPictures { files, file_of }
}

/// Every field of the model, in file order, written to `o`.
fn write_body_fields(o: &mut Out, doc: &Document, file_of: &[PictureFiles]) {
    WORD_WRITTEN.take();
    CONTROLS_WRITTEN.take();
    let bookmarks = bookmarks::number(doc);
    for f in &doc.fonts {
        o.text(1, f);
    }
    for (name, alternate) in &doc.font_alternates {
        o.nest(18, |o| {
            o.text(1, name);
            o.text(2, alternate);
        });
    }
    for s in &doc.styles.styles {
        o.nest(2, |o| style(o, s));
    }
    for s in &doc.styles.characters {
        o.nest(13, |o| {
            o.text(1, &s.name);
            o.uint(2, s.format.mask as u64);
            o.nest(3, |o| chp(o, &s.format.props));
            o.word(4, s.word);
        });
    }
    let numbering = &doc.styles.numbering;
    for d in &numbering.definitions {
        o.nest(14, |o| list_definition(o, d));
    }
    for l in &numbering.lists {
        o.nest(15, |o| list_instance(o, l));
    }
    for id in doc.zotero_ids() {
        if let Some(code) = quill_core::zotero::code(id) {
            o.nest(19, |o| {
                o.uint(1, id as u64);
                o.text(2, &code);
            });
        }
    }
    o.nest(3, |o| document_props(o, &doc.props));
    o.nest(4, |o| section(o, &doc.section));
    o.nest(5, |o| summary(o, &doc.summary));
    o.nest(6, |o| story(o, &doc.main));
    o.nest(7, |o| story(o, &doc.notes));
    o.nest(8, |o| story(o, &doc.annotations));
    for (k, id) in StoryId::HEADERS.into_iter().enumerate() {
        o.nest(9, |o| {
            o.uint(1, k as u64);
            o.nest(2, |o| story(o, doc.story(id)));
        });
    }
    for (obj, files) in doc.objects.iter().zip(file_of) {
        let Object::Picture(p) = obj else {
            unreachable!("compact documents contain no vacant objects")
        };
        o.nest(10, |o| picture(o, p, files));
    }
    let mut marks: Vec<_> = doc.note_marks.iter().collect();
    marks.sort();
    for (id, m) in marks {
        o.nest(11, |o| {
            o.uint(1, *id as u64);
            o.text(2, m);
        });
    }
    let mut infos: Vec<_> = doc.annotation_info.iter().collect();
    infos.sort_by_key(|(id, _)| **id);
    for (id, info) in infos {
        let AnnotationInfo {
            initials,
            author,
            date,
            parent,
            done,
        } = info;
        o.nest(12, |o| {
            o.uint(1, *id as u64);
            o.text(2, initials);
            o.text(3, author);
            o.text(4, date);
            if let Some(parent) = parent {
                o.uint(5, *parent as u64);
            }
            o.flag(6, *done);
        });
    }
    for src in &doc.sources {
        o.nest(16, |o| source(o, src));
    }
    let mut cites: Vec<_> = doc.citations.iter().collect();
    cites.sort_by_key(|(id, _)| **id);
    for (id, c) in cites {
        o.nest(17, |o| {
            o.uint(1, *id as u64);
            for e in &c.entries {
                o.nest(2, |o| {
                    o.text(1, &e.tag);
                    o.text(2, &e.prefix);
                    o.text(3, &e.suffix);
                    o.text(4, &e.pages);
                    o.uint(
                        5,
                        u64::from(e.no_author)
                            | u64::from(e.no_year) << 1
                            | u64::from(e.no_title) << 2,
                    );
                });
            }
        });
    }
    for (i, id) in CONTROLS_WRITTEN.take().into_iter().enumerate() {
        if let Some(c) = doc.control(id) {
            o.nest(21, |o| control(o, i as u64 + 1, c));
        }
    }
    bookmarks::write(o, doc, &bookmarks);
    word_settings(o);
}

/// The sets of settings from Word, after all that names one.
fn word_settings(o: &mut Out) {
    for (i, id) in WORD_WRITTEN.take().order.into_iter().enumerate() {
        o.nest(20, |o| {
            o.uint(1, i as u64 + 1);
            for (name, value) in quill_core::word_settings::get(id).iter() {
                o.nest(2, |o| {
                    o.text(1, name);
                    o.text(2, value);
                });
            }
        });
    }
}

fn write_compact(doc: &Document, secs: u64) -> Vec<u8> {
    let packed = pack_pictures(doc);
    let mut o = Out(Vec::new());
    write_body_fields(&mut o, doc, &packed.file_of);

    let mut bin = MAGIC.to_vec();
    bin.extend_from_slice(&MAJOR.to_le_bytes());
    bin.extend_from_slice(&MINOR.to_le_bytes());
    bin.extend_from_slice(&o.0);

    let mut z = zip::Writer::new(secs);
    z.add("mimetype", MIMETYPE.as_bytes());
    z.add(
        "meta.txt",
        format!(
            "Quill document, format {MAJOR}.{MINOR}\nWritten by Quill {}\n",
            env!("CARGO_PKG_VERSION")
        )
        .as_bytes(),
    );
    z.add("document.bin", &bin);
    for (name, data) in &packed.files {
        z.add(name, data);
    }
    z.finish()
}

// Every writer takes its struct apart field by field, so a field added to
// the model and not saved here stops the build.

fn chp(o: &mut Out, c: &CharProps) {
    let CharProps {
        character_style,
        direct_format,
        font,
        size,
        bold,
        italic,
        underline,
        strike,
        small_caps,
        all_caps,
        hidden,
        field_marker,
        color,
        highlight,
        position,
        script,
        spacing,
        object,
        link,
        rev,
        comment,
        zotero,
        word,
    } = *c;
    if character_style != 0 {
        o.uint(19, character_style as u64);
        o.uint(20, direct_format as u64);
    }
    o.uint(1, font as u64);
    o.uint(2, size as u64);
    o.flag(3, bold);
    o.flag(4, italic);
    o.uint(
        5,
        match underline {
            Underline::None => 0,
            Underline::Single => 1,
            Underline::Word => 2,
            Underline::Double => 3,
            Underline::Dotted => 4,
        },
    );
    o.flag(6, strike);
    o.flag(9, small_caps);
    o.flag(10, all_caps);
    o.flag(11, hidden);
    if field_marker {
        o.flag(22, true);
    }
    o.uint(12, color.0 as u64);
    if let Some(color) = highlight {
        o.uint(24, color.0 as u64);
    }
    o.int(13, position as i64);
    o.int(14, spacing as i64);
    o.uint(15, object as u64);
    // The link itself, not its number: numbers only last while Quill runs.
    if let Some(l) = quill_core::link::get(link) {
        o.nest(16, |o| {
            o.text(1, &l.url);
            o.flag(2, l.new_window);
            o.uint(3, l.hover.0 as u64);
            o.uint(4, l.visited.0 as u64);
        });
    }
    if comment != 0 {
        o.uint(18, comment as u64);
    }
    // The number of a code in the document's table (Document tag 19).
    if zotero != 0 {
        o.uint(23, zotero as u64);
    }
    o.word(25, word);
    match script {
        Script::None => {}
        Script::Super => o.uint(21, 1),
        Script::Sub => o.uint(21, 2),
    }
    // The same goes for tracked changes.
    if let Some(r) = quill_core::revision::get(rev) {
        o.nest(17, |o| {
            if let Some(s) = &r.inserted {
                o.nest(1, |o| stamp(o, s));
            }
            if let Some(s) = &r.deleted {
                o.nest(2, |o| stamp(o, s));
            }
            if let Some((s, old)) = &r.formatted {
                o.nest(3, |o| stamp(o, s));
                o.nest(4, |o| chp(o, &CharProps { rev: 0, ..*old }));
            }
        });
    }
}

fn stamp(o: &mut Out, s: &quill_core::revision::Stamp) {
    o.text(1, &s.author);
    o.text(2, &s.date);
}

fn border_line(o: &mut Out, b: &BorderLine) {
    let BorderLine {
        style,
        space,
        color,
        width,
    } = *b;
    o.uint(
        1,
        match style {
            BorderStyle::None => 0,
            BorderStyle::Dotted => 1,
            BorderStyle::Hairline => 2,
            BorderStyle::Single => 3,
            BorderStyle::Thick => 4,
            BorderStyle::Double => 5,
            BorderStyle::Dashed => 6,
            style => u64::from(thin_thick_code(style)),
        },
    );
    o.int(2, space as i64);
    if color != Rgb::BLACK {
        o.uint(3, color.0 as u64);
    }
    if width != 0 {
        o.uint(4, u64::from(width));
    }
}

fn borders(o: &mut Out, b: &Borders) {
    let Borders {
        top,
        bottom,
        left,
        right,
        between,
        shadow,
    } = b;
    o.nest(1, |o| border_line(o, top));
    o.nest(2, |o| border_line(o, bottom));
    o.nest(3, |o| border_line(o, left));
    o.nest(4, |o| border_line(o, right));
    o.nest(5, |o| border_line(o, between));
    o.flag(6, *shadow);
}

/// An enum that may carry a number: its kind, then the number.
fn kind(o: &mut Out, k: u64, v: Option<i32>) {
    o.uint(1, k);
    if let Some(v) = v {
        o.int(2, v as i64);
    }
}

fn frame(o: &mut Out, f: &Frame) {
    let Frame {
        h,
        h_rel,
        v,
        v_rel,
        width,
        from_text,
        drop_lines,
        in_margin,
        overlay,
        avoid_body,
    } = *f;
    position(o, (h, h_rel), (v, v_rel));
    if let Some(w) = width {
        o.int(5, w as i64);
    }
    o.int(6, from_text as i64);
    o.uint(7, drop_lines as u64);
    o.flag(8, in_margin);
    o.flag(9, overlay);
    o.flag(10, avoid_body);
}

/// Where a frame or a floating table sits: tags 1 to 4 of either.
fn position(o: &mut Out, (h, h_rel): (FrameH, FrameRel), (v, v_rel): (FrameV, FrameRel)) {
    o.nest(1, |o| match h {
        FrameH::Left => kind(o, 0, None),
        FrameH::Center => kind(o, 1, None),
        FrameH::Right => kind(o, 2, None),
        FrameH::Inside => kind(o, 3, None),
        FrameH::Outside => kind(o, 4, None),
        FrameH::At(t) => kind(o, 5, Some(t)),
    });
    o.uint(2, rel(h_rel));
    o.nest(3, |o| match v {
        FrameV::InLine => kind(o, 0, None),
        FrameV::Top => kind(o, 1, None),
        FrameV::Center => kind(o, 2, None),
        FrameV::Bottom => kind(o, 3, None),
        FrameV::At(t) => kind(o, 4, Some(t)),
    });
    o.uint(4, rel(v_rel));
}

fn rel(r: FrameRel) -> u64 {
    match r {
        FrameRel::Column => 0,
        FrameRel::Margin => 1,
        FrameRel::Page => 2,
    }
}

fn align(a: Align) -> u64 {
    match a {
        Align::Left => 0,
        Align::Center => 1,
        Align::Right => 2,
        Align::Justify => 3,
    }
}

fn pap(o: &mut Out, p: &ParaProps) {
    let ParaProps {
        style,
        align: al,
        left,
        right,
        first,
        before,
        after,
        before_is_auto: _,
        after_is_auto: _,
        contextual_spacing,
        line,
        tabs,
        page_break_before,
        keep_with_next,
        keep_together,
        widow_control,
        suppress_line_numbers,
        borders: b,
        shading_color,
        in_table,
        nest,
        frame: fr,
        list_back,
        list,
        word,
    } = p;
    o.uint(1, *style as u64);
    o.uint(2, align(*al));
    o.int(3, *left as i64);
    o.int(4, *right as i64);
    o.int(5, *first as i64);
    o.int(6, *before as i64);
    o.int(7, *after as i64);
    o.nest(8, |o| match *line {
        LineSpacing::Auto => kind(o, 0, None),
        LineSpacing::AtLeast(t) => kind(o, 1, Some(t)),
        LineSpacing::Exactly(t) => kind(o, 2, Some(t)),
        LineSpacing::Multiple(m) => kind(o, 3, Some(m as i32)),
    });
    for t in tabs {
        let TabStop {
            pos,
            align: ta,
            leader,
            on,
        } = *t;
        o.nest(9, |o| {
            o.int(1, pos as i64);
            o.uint(
                2,
                match ta {
                    TabAlign::Left => 0,
                    TabAlign::Center => 1,
                    TabAlign::Right => 2,
                    TabAlign::Decimal => 3,
                    TabAlign::Bar => 4,
                },
            );
            o.uint(
                3,
                match leader {
                    TabLeader::None => 0,
                    TabLeader::Dots => 1,
                    TabLeader::Dashes => 2,
                    TabLeader::Underline => 3,
                    TabLeader::Char(_) => 4,
                },
            );
            // 1.16: the character a Decimal tab lines up on, if not a
            // period, and a leader's own character. The character is kept on
            // any tab, so one changed to another type and back keeps it,
            // and what is saved reads back the same.
            if on != TabStop::POINT {
                o.uint(4, on as u64);
            }
            if let TabLeader::Char(fill) = leader {
                o.uint(5, fill as u64);
            }
        });
    }
    o.flag(10, *page_break_before);
    o.flag(11, *keep_with_next);
    o.flag(12, *keep_together);
    o.flag(13, *suppress_line_numbers);
    o.flag(25, *contextual_spacing);
    // Stored upside down so that a paragraph with the default (on) writes
    // nothing extra.
    if !*widow_control {
        o.flag(20, true);
    }
    o.nest(14, |o| borders(o, b));
    if let Some(color) = shading_color {
        o.uint(19, color.0 as u64);
    }
    o.flag(16, *in_table);
    if *nest > 0 {
        o.uint(18, *nest as u64);
    }
    if let Some(f) = fr {
        o.nest(17, |o| frame(o, f));
    }
    if *list_back != 0 {
        o.uint(21, *list_back as u64);
    }
    if let Some(r) = list {
        o.nest(22, |o| {
            o.uint(1, r.list as u64);
            o.uint(2, r.level as u64);
        });
    }
    // Only automatic spacing still in force is kept.
    if p.auto_before() {
        o.flag(23, true);
    }
    if p.auto_after() {
        o.flag(24, true);
    }
    o.word(26, *word);
}

fn list_definition(o: &mut Out, d: &quill_core::numbering::ListDefinition) {
    let quill_core::numbering::ListDefinition {
        name,
        kind,
        levels,
        nsid,
        template,
        style_link,
        num_style_link,
    } = d;
    o.text(1, name);
    o.uint(2, *kind as u64);
    o.uint(3, *nsid as u64);
    o.uint(4, *template as u64);
    if let Some(s) = style_link {
        o.text(5, s);
    }
    if let Some(s) = num_style_link {
        o.text(6, s);
    }
    for l in levels {
        o.nest(7, |o| list_level(o, l));
    }
}

fn list_level(o: &mut Out, l: &quill_core::numbering::ListLevel) {
    let quill_core::numbering::ListLevel {
        start,
        format,
        custom,
        text,
        restart,
        legal,
        align,
        suffix,
        left,
        hanging,
        tab,
        style,
        chp: format_chp,
    } = l;
    o.int(1, *start as i64);
    o.text(2, format);
    if let Some(c) = custom {
        o.text(3, c);
    }
    o.text(4, text);
    if let Some(r) = restart {
        o.uint(5, *r as u64);
    }
    o.flag(6, *legal);
    o.uint(7, *align as u64);
    o.uint(8, *suffix as u64);
    o.int(9, *left as i64);
    o.int(10, *hanging as i64);
    if let Some(t) = tab {
        o.int(11, *t as i64);
    }
    if let Some(s) = style {
        o.uint(12, *s as u64);
    }
    o.uint(13, format_chp.mask as u64);
    o.nest(14, |o| chp(o, &format_chp.props));
}

fn list_instance(o: &mut Out, l: &quill_core::numbering::ListInstance) {
    let quill_core::numbering::ListInstance {
        definition,
        overrides,
    } = l;
    o.uint(1, *definition as u64);
    for ov in overrides {
        let quill_core::numbering::LevelOverride {
            level,
            start,
            definition,
        } = ov;
        o.nest(2, |o| {
            o.uint(1, *level as u64);
            if let Some(s) = start {
                o.int(2, *s as i64);
            }
            if let Some(d) = definition {
                o.nest(3, |o| list_level(o, d));
            }
        });
    }
}

fn row(o: &mut Out, r: &RowProps) {
    let RowProps {
        repeat_header,
        cells,
        gap,
        indent,
        height,
        align: al,
        spacing,
        keep_whole,
        alt,
        float,
        cell_spacing,
        outline,
        word,
        table_word,
    } = r;
    for c in cells {
        let CellProps {
            width,
            borders: b,
            diagonal_down,
            diagonal_up,
            shading_color,
            valign,
            vmerge,
            pad,
            hide_mark,
            word,
        } = c;
        o.nest(1, |o| {
            o.int(1, *width as i64);
            o.nest(2, |o| borders(o, b));
            for (tag, line) in [(11, diagonal_down), (12, diagonal_up)] {
                if *line != BorderLine::default() {
                    o.nest(tag, |o| border_line(o, line));
                }
            }
            if let Some(color) = shading_color {
                o.uint(5, color.0 as u64);
            }
            // Top, the default, is left out, as older files had it.
            match valign {
                VAlign::Top => {}
                VAlign::Center => o.uint(4, 1),
                VAlign::Bottom => o.uint(4, 2),
            }
            match vmerge {
                VMerge::None => {}
                VMerge::Restart => o.uint(6, 1),
                VMerge::Continue => o.uint(6, 2),
            }
            // A cell's own padding, side by side; a side left out is the
            // table's.
            for (tag, side) in [
                (7, pad.left),
                (8, pad.top),
                (9, pad.right),
                (10, pad.bottom),
            ] {
                if let Some(t) = side {
                    o.int(tag, t as i64);
                }
            }
            if *hide_mark {
                o.uint(13, 1);
            }
            o.word(14, *word);
        });
    }
    o.int(2, *gap as i64);
    o.int(3, *indent as i64);
    o.nest(4, |o| match *height {
        RowHeight::Auto => kind(o, 0, None),
        RowHeight::AtLeast(t) => kind(o, 1, Some(t)),
        RowHeight::Exactly(t) => kind(o, 2, Some(t)),
    });
    o.uint(5, align(*al));
    if *repeat_header {
        o.uint(10, 1);
    }
    if *keep_whole {
        o.uint(11, 1);
    }
    if let Some(alt) = alt {
        o.text(12, &alt.title);
        o.text(13, &alt.description);
    }
    if let Some(float) = float {
        o.nest(14, |o| {
            position(o, (float.h, float.h_rel), (float.v, float.v_rel));
            let from = float.from_text;
            o.int(11, from.left as i64);
            o.int(12, from.top as i64);
            o.int(13, from.right as i64);
            o.int(14, from.bottom as i64);
        });
    }
    let TableSpacing {
        pad_top,
        pad_bottom,
        before,
        after,
    } = spacing;
    for (tag, t) in [(6, pad_top), (7, pad_bottom), (8, before), (9, after)] {
        if *t != 0 {
            o.int(tag, *t as i64);
        }
    }
    if *cell_spacing != 0 {
        o.int(15, *cell_spacing as i64);
    }
    if *outline != Borders::default() {
        o.nest(16, |o| borders(o, outline));
    }
    o.word(17, *word);
    o.word(18, *table_word);
}

fn page_borders(o: &mut Out, borders: &PageBorders) {
    for (i, side) in borders.sides.iter().enumerate() {
        if let Some(side) = side {
            o.nest(i as u32 + 1, |o| {
                o.text(1, &side.style);
                if let Some(color) = side.color {
                    o.uint(2, color.0 as u64);
                }
                o.uint(3, side.size as u64);
                o.uint(4, side.space as u64);
                o.flag(5, side.shadow);
            });
        }
    }
    o.uint(
        5,
        match borders.display {
            PageBorderDisplay::All => 0,
            PageBorderDisplay::First => 1,
            PageBorderDisplay::ExceptFirst => 2,
        },
    );
    o.flag(6, borders.from_page_edge);
    o.flag(7, borders.behind_text);
}

fn section(o: &mut Out, s: &SectionProps) {
    let SectionProps {
        start,
        columns,
        column_spacing,
        header_from_top,
        footer_from_bottom,
        different_first_page,
        page_number_format,
        restart_page_numbers,
        page_number_start,
        margin_page_numbers,
        page_number_from_top,
        page_number_from_right,
        line_numbers,
        line_count_by,
        line_from_text,
        headers,
        margins,
        page_borders: border,
        word,
    } = s;
    o.uint(
        1,
        match start {
            SectionStart::NoBreak => 0,
            SectionStart::NewColumn => 1,
            SectionStart::NewPage => 2,
            SectionStart::EvenPage => 3,
            SectionStart::OddPage => 4,
        },
    );
    o.uint(2, *columns as u64);
    o.int(3, *column_spacing as i64);
    o.int(4, *header_from_top as i64);
    o.int(5, *footer_from_bottom as i64);
    o.flag(6, *different_first_page);
    o.uint(
        7,
        match page_number_format {
            PageNumberFormat::Arabic => 0,
            PageNumberFormat::UpperRoman => 1,
            PageNumberFormat::LowerRoman => 2,
            PageNumberFormat::UpperLetter => 3,
            PageNumberFormat::LowerLetter => 4,
        },
    );
    o.flag(8, *restart_page_numbers);
    if *page_number_start != 1 {
        o.uint(18, *page_number_start as u64);
    }
    o.flag(9, *margin_page_numbers);
    o.int(10, *page_number_from_top as i64);
    o.int(11, *page_number_from_right as i64);
    o.uint(
        13,
        match line_numbers {
            LineNumbering::Off => 0,
            LineNumbering::ByPage => 1,
            LineNumbering::BySection => 2,
            LineNumbering::Continuous => 3,
        },
    );
    o.uint(14, *line_count_by as u64);
    if let Some(t) = line_from_text {
        o.int(15, *t as i64);
    }
    // The section's own headers and footers; none means Same as Previous.
    if let Some(set) = headers {
        o.nest(16, |o| {
            for (k, st) in set.iter().enumerate() {
                o.nest(1, |o| {
                    o.uint(1, k as u64);
                    o.nest(2, |o| story(o, st));
                });
            }
        });
    }
    if let Some(m) = margins {
        o.nest(17, |o| {
            for (i, v) in [m.left, m.right, m.top, m.bottom, m.gutter]
                .into_iter()
                .enumerate()
            {
                o.int(i as u32 + 1, v as i64);
            }
        });
    }
    if let Some(border) = border {
        o.nest(19, |o| page_borders(o, border));
    }
    o.word(20, *word);
}

fn document_props(o: &mut Out, p: &DocumentProps) {
    let DocumentProps {
        page_width,
        page_height,
        margin_left,
        margin_right,
        margin_top,
        margin_bottom,
        top_exact,
        bottom_exact,
        gutter,
        mirror_margins,
        default_tab,
        even_odd_headers,
        footnote_position,
        footnote_restart_each_page,
        footnote_start,
        track_changes,
        live_toc,
        citation_style,
        bibliography,
        zotero_data,
        word_mode,
        view,
        template,
        window,
        word,
    } = p;
    o.int(1, *page_width as i64);
    o.int(2, *page_height as i64);
    o.int(3, *margin_left as i64);
    o.int(4, *margin_right as i64);
    o.int(5, *margin_top as i64);
    o.int(6, *margin_bottom as i64);
    o.flag(7, *top_exact);
    o.flag(8, *bottom_exact);
    o.int(9, *gutter as i64);
    o.flag(10, *mirror_margins);
    o.int(11, *default_tab as i64);
    o.flag(14, *even_odd_headers);
    o.uint(
        15,
        match footnote_position {
            FootnotePosition::BottomOfPage => 0,
            FootnotePosition::BeneathText => 1,
            FootnotePosition::EndOfSection => 2,
            FootnotePosition::EndOfDocument => 3,
        },
    );
    o.flag(16, *footnote_restart_each_page);
    o.uint(17, *footnote_start as u64);
    o.flag(18, *track_changes);
    if let Some(t) = live_toc {
        o.nest(19, |o| {
            o.flag(1, t.outline);
            o.flag(2, t.page_numbers);
            o.uint(3, t.from as u64);
            o.uint(4, t.to as u64);
            o.flag(5, t.entries);
        });
    }
    if let Some(view) = view {
        o.uint(
            20,
            match view {
                SavedView::Normal => 0,
                SavedView::Outline => 1,
                SavedView::PageLayout => 2,
            },
        );
    }
    o.uint(22, style_code(*citation_style));
    if let Some(b) = bibliography {
        o.nest(23, |o| {
            o.text(1, &b.title);
            o.flag(2, b.cited_only);
        });
    }
    // Written only for a template, so other documents' files are unchanged.
    if *template {
        o.flag(24, true);
    }
    if let Some(w) = window {
        o.nest(25, |o| {
            if let Some([left, top, width, height]) = w.frame {
                o.int(1, left as i64);
                o.int(2, top as i64);
                o.uint(3, width.max(0) as u64);
                o.uint(4, height.max(0) as u64);
            }
            o.uint(5, w.zoom as u64);
        });
    }
    if !zotero_data.is_empty() {
        o.text(26, zotero_data);
    }
    if *word_mode != DocumentProps::NEWEST_WORD_MODE {
        o.uint(27, *word_mode as u64);
    }
    o.word(28, *word);
}

pub(crate) fn encode_source(s: &Source) -> Vec<u8> {
    let mut out = Out(Vec::new());
    source(&mut out, s);
    out.0
}

pub(crate) fn decode_source(bytes: &[u8]) -> Option<Source> {
    let mut source = read_source(bytes).ok()?;
    source.keep_in_bounds();
    (!source.tag.is_empty()).then_some(source)
}

// These numbers belong to the QWP wire format. Keep them independent of
// the order of menus and the names in Word's bibliography XML.
fn kind_code(value: SourceKind) -> u64 {
    match value {
        SourceKind::Book => 0,
        SourceKind::JournalArticle => 1,
        SourceKind::BookChapter => 2,
        SourceKind::Conference => 3,
        SourceKind::Report => 4,
        SourceKind::Website => 5,
        SourceKind::Misc => 6,
    }
}

fn read_kind_code(code: u64) -> SourceKind {
    match code {
        1 => SourceKind::JournalArticle,
        2 => SourceKind::BookChapter,
        3 => SourceKind::Conference,
        4 => SourceKind::Report,
        5 => SourceKind::Website,
        6 => SourceKind::Misc,
        _ => SourceKind::Book,
    }
}

fn style_code(value: BibStyle) -> u64 {
    match value {
        BibStyle::Apa => 0,
        BibStyle::Mla => 1,
        BibStyle::Chicago => 2,
        BibStyle::Ieee => 3,
    }
}

fn read_style_code(code: u64) -> BibStyle {
    match code {
        1 => BibStyle::Mla,
        2 => BibStyle::Chicago,
        3 => BibStyle::Ieee,
        _ => BibStyle::Apa,
    }
}

fn source(o: &mut Out, s: &Source) {
    o.text(1, &s.tag);
    o.uint(2, kind_code(s.kind));
    for (tag, list) in [(3, &s.authors), (4, &s.editors)] {
        for n in list {
            o.nest(tag, |o| match n {
                Name::Person {
                    last,
                    first,
                    middle,
                } => {
                    o.text(2, last);
                    o.text(3, first);
                    o.text(4, middle);
                }
                Name::Org(org) => {
                    o.flag(1, true);
                    o.text(2, org);
                }
            });
        }
    }
    for (tag, value) in [
        (10, &s.title),
        (11, &s.container),
        (12, &s.year),
        (13, &s.month),
        (14, &s.day),
        (15, &s.volume),
        (16, &s.issue),
        (17, &s.pages),
        (18, &s.edition),
        (19, &s.publisher),
        (20, &s.city),
        (21, &s.url),
        (22, &s.doi),
        (23, &s.accessed),
    ] {
        if !value.is_empty() {
            o.text(tag, value);
        }
    }
}

fn summary(o: &mut Out, s: &SummaryInfo) {
    let SummaryInfo {
        title,
        subject,
        author,
        version,
        keywords,
    } = s;
    o.text(1, title);
    o.text(2, subject);
    o.text(3, author);
    o.text(4, version);
    o.text(5, keywords);
}

fn style(o: &mut Out, s: &Style) {
    let Style {
        name,
        based_on,
        next,
        pap: p,
        chp: c,
        builtin,
        character,
        own_chp,
        word,
    } = s;
    o.text(1, name);
    if let Some(b) = based_on {
        o.uint(2, *b as u64);
    }
    o.uint(3, *next as u64);
    o.nest(4, |o| pap(o, p));
    o.nest(5, |o| chp(o, c));
    o.flag(6, *builtin);
    // A linked character style, and the style's own formatting under it.
    if *character != 0 {
        o.uint(7, *character as u64);
        o.nest(8, |o| chp(o, own_chp));
    }
    o.word(9, *word);
}

fn paragraph(o: &mut Out, p: &Paragraph) {
    let Paragraph {
        text,
        runs,
        pap: pp,
        mark,
        mark_chp,
        row: r,
        section: s,
        bibliography_entry,
        identity: _,
        bookmarks,
        controls,
    } = p;
    o.text(1, text);
    for run in runs {
        let Run { len, chp: c } = run;
        o.nest(2, |o| {
            o.uint(1, *len as u64);
            o.nest(2, |o| chp(o, c));
        });
    }
    o.nest(3, |o| pap(o, pp));
    o.uint(
        4,
        match mark {
            Mark::Paragraph => 0,
            Mark::CellEnd => 1,
            Mark::RowEnd => 2,
            Mark::SectionBreak => 3,
        },
    );
    o.nest(5, |o| chp(o, mark_chp));
    if let Some(r) = r {
        o.nest(6, |o| row(o, r));
    }
    if let Some(s) = s {
        o.nest(7, |o| section(o, s));
    }
    if *bibliography_entry {
        o.flag(8, true);
    }
    for Field { id, start, end } in controls.fields() {
        // They are numbered from one, in the order of the text.
        let number = CONTROLS_WRITTEN.with_borrow_mut(|written| {
            written.push(id);
            written.len()
        });
        o.nest(9, |o| {
            o.uint(1, number as u64);
            o.uint(2, start as u64);
            o.uint(3, end as u64);
        });
    }
    bookmarks::write_edges(o, bookmarks);
}

/// A field of a form, which the text knows by `number`.
fn control(o: &mut Out, number: u64, c: &Control) {
    let Control {
        number: in_word,
        name,
        tag,
        lock: Lock { stays, is_fixed },
        look: Look(look),
    } = c;
    o.uint(1, number);
    if let Some(in_word) = in_word {
        o.int(2, (*in_word).into());
    }
    for (field, value) in [(3, name), (4, tag)] {
        if !value.is_empty() {
            o.text(field, value);
        }
    }
    if *stays || *is_fixed {
        o.uint(5, u64::from(*stays) | u64::from(*is_fixed) << 1);
    }
    o.nest(6, |o| chp(o, look));
}

fn story(o: &mut Out, s: &Story) {
    let Story { paras } = s;
    for p in paras {
        o.nest(1, |o| paragraph(o, p));
    }
}

fn picture(o: &mut Out, p: &Picture, files: &PictureFiles) {
    let Picture {
        data: _,
        preview: _,
        preview_pixels,
        format,
        pixels,
        natural,
        size,
        crop,
        description,
        caption,
        link,
        decorative,
        kept,
    } = p;
    o.uint(
        1,
        match format {
            ImageFormat::Png => 0,
            ImageFormat::Jpeg => 1,
        },
    );
    o.uint(2, pixels.0 as u64);
    o.uint(3, pixels.1 as u64);
    o.int(4, natural.0 as i64);
    o.int(5, natural.1 as i64);
    o.int(6, size.0 as i64);
    o.int(7, size.1 as i64);
    let Crop {
        left,
        top,
        right,
        bottom,
    } = *crop;
    o.int(8, left as i64);
    o.int(9, top as i64);
    o.int(10, right as i64);
    o.int(11, bottom as i64);
    o.text(12, &files.data);
    if let (Some(file), Some((w, h))) = (&files.preview, preview_pixels) {
        o.text(13, file);
        o.uint(14, *w as u64);
        o.uint(15, *h as u64);
    }
    if !description.is_empty() {
        o.text(16, description);
    }
    if !caption.is_empty() {
        o.text(17, caption);
    }
    if !link.is_empty() {
        o.text(18, link);
    }
    if *decorative {
        o.uint(19, 1);
    }
    if let Some(kept) = kept {
        o.nest(20, |o| kept_object(o, kept, &files.kept));
    }
}

/// An object from Word that Quill keeps but cannot show.
fn kept_object(o: &mut Out, object: &Kept, names: &[String]) {
    let Kept {
        kind,
        xml,
        links,
        files,
        floating,
        likeness,
    } = object;
    o.uint(
        1,
        match kind {
            KeptKind::Shape => 0,
            KeptKind::Chart => 1,
            KeptKind::SmartArt => 2,
            KeptKind::Picture => 3,
        },
    );
    o.text(2, xml);
    for link in links {
        o.nest(3, |o| kept_link(o, link));
    }
    for (file, name) in files.iter().zip(names) {
        let KeptFile {
            extension: _,
            content_type,
            data: _,
            links,
        } = file;
        o.nest(4, |o| {
            o.text(1, name);
            o.text(2, content_type);
            for link in links {
                o.nest(3, |o| kept_link(o, link));
            }
        });
    }
    if *floating {
        o.flag(5, true);
    }
    if *likeness {
        o.flag(6, true);
    }
}

fn kept_link(o: &mut Out, link: &KeptLink) {
    let KeptLink { id, kind, target } = link;
    o.text(1, id);
    o.text(2, kind);
    match target {
        KeptTarget::Outside(to) => o.text(3, to),
        KeptTarget::File(n) => o.uint(4, *n as u64),
    }
}

// ----- reading -----

/// Something in the file did not parse: it is damaged, or not Quill's.
struct Damaged;

fn unleb(b: &[u8], at: &mut usize) -> Result<u64, Damaged> {
    let mut v = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *b.get(*at).ok_or(Damaged)?;
        *at += 1;
        v |= ((byte & 0x7F) as u64) << shift;
        if byte & 0x80 == 0 {
            return Ok(v);
        }
    }
    Err(Damaged)
}

/// The fields of a value, in order.
fn fields(b: &[u8]) -> Result<Vec<(u32, &[u8])>, Damaged> {
    const MAX_FIELDS: usize = quill_core::limits::MAX_RUNS + 1024;
    let mut out = Vec::new();
    let mut at = 0;
    while at < b.len() {
        let tag = unleb(b, &mut at)?;
        let len = unleb(b, &mut at)? as usize;
        let end = at.checked_add(len).ok_or(Damaged)?;
        let body = b.get(at..end).ok_or(Damaged)?;
        if out.len() >= MAX_FIELDS {
            return Err(Damaged);
        }
        out.push((tag.min(u32::MAX as u64) as u32, body));
        at = end;
    }
    Ok(out)
}

fn uint(b: &[u8]) -> Result<u64, Damaged> {
    unleb(b, &mut 0)
}

fn int(b: &[u8]) -> Result<i64, Damaged> {
    let v = uint(b)?;
    Ok(((v >> 1) as i64) ^ -((v & 1) as i64))
}

/// Narrowing that clamps rather than wraps, so a bad number stays in range.
fn i32_of(b: &[u8]) -> Result<i32, Damaged> {
    Ok(int(b)?.clamp(i32::MIN as i64, i32::MAX as i64) as i32)
}

fn u16_of(b: &[u8]) -> Result<u16, Damaged> {
    Ok(uint(b)?.min(u16::MAX as u64) as u16)
}

fn u32_of(b: &[u8]) -> Result<u32, Damaged> {
    Ok(uint(b)?.min(u32::MAX as u64) as u32)
}

fn flag(b: &[u8]) -> Result<bool, Damaged> {
    Ok(uint(b)? != 0)
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// An enum's kind and number, written by `kind`.
fn read_kind(b: &[u8]) -> Result<(u64, i32), Damaged> {
    let (mut k, mut v) = (0, 0);
    for (tag, f) in fields(b)? {
        match tag {
            1 => k = uint(f)?,
            2 => v = i32_of(f)?,
            _ => {}
        }
    }
    Ok((k, v))
}

fn read_chp(b: &[u8]) -> Result<CharProps, Damaged> {
    read_chp_in(b, true)
}

/// The settings from Word the file numbers so (Document tag 20).
fn read_word(b: &[u8]) -> Result<u32, Damaged> {
    let number = u32_of(b)?;
    Ok(WORD_READ.with_borrow(|w| w.get(&number).copied().unwrap_or(0)))
}

/// Tag 20: one set of settings from Word, and the number the rest of the
/// file knows it by. A setting this Quill does not write to a .docx is left
/// out: nothing else can use it.
fn read_word_settings(b: &[u8]) -> Result<(), Damaged> {
    let mut number = 0;
    let mut settings = quill_core::word_settings::Settings::new();
    for (tag, f) in fields(b)? {
        match tag {
            1 => number = u32_of(f)?,
            2 => {
                let (mut name, mut value) = (String::new(), String::new());
                for (tag, f) in fields(f)? {
                    match tag {
                        1 => name = text(f),
                        2 => value = text(f),
                        _ => {}
                    }
                }
                if crate::docx::word_settings::is_sound(&name, &value) {
                    settings.insert(name, value);
                }
            }
            _ => {}
        }
    }
    let id = quill_core::word_settings::intern(settings);
    WORD_READ.with_borrow_mut(|w| w.insert(number, id));
    Ok(())
}

/// Note that something of the file's form fields makes no sense.
fn note_damaged_controls() {
    CONTROLS_READ.with_borrow_mut(|read| read.are_damaged = true);
}

/// Tag 21: what a field of a form is, and the number the text knows it by. A
/// damaged one is no reason to refuse the text.
fn read_control(doc: &mut Document, b: &[u8]) {
    let Ok((number, control)) = control_of(b) else {
        return note_damaged_controls();
    };
    let id = doc.add_control(control);
    let is_twice = CONTROLS_READ.with_borrow_mut(|read| {
        let is_twice = read.ids.contains_key(&number);
        read.ids.insert(number, id.filter(|_| !is_twice));
        is_twice
    });
    if is_twice || id.is_none() {
        note_damaged_controls();
    }
}

fn control_of(b: &[u8]) -> Result<(u32, Control), Damaged> {
    let (mut number, mut control) = (None, Control::default());
    let short = |f| {
        let mut name = text(f);
        let len = name.len();
        quill_core::limits::clip_name(&mut name);
        if name.len() < len {
            note_damaged_controls();
        }
        name
    };
    for (tag, f) in fields(b)? {
        match tag {
            1 => number = Some(u32_of(f)?),
            2 => control.number = Some(i32::try_from(int(f)?).map_err(|_| Damaged)?),
            3 => control.name = short(f),
            4 => control.tag = short(f),
            5 => {
                let lock = uint(f)?;
                // A lock that is not known keeps all there is.
                control.lock = Lock {
                    stays: lock & 1 != 0 || lock > 3,
                    is_fixed: lock & 2 != 0 || lock > 3,
                };
            }
            6 => control.look = Look(read_chp_in(f, false)?),
            _ => {}
        }
    }
    Ok((number.ok_or(Damaged)?, control))
}

/// Paragraph tag 9: the bytes of `text` that are in a field of a form, each of
/// whole characters that a field can have. One that is damaged is left out.
fn read_control_ranges(ranges: &[&[u8]], text: &str) -> Anchors {
    let mut controls = Anchors::default();
    for b in ranges {
        let is_kept = control_range_of(b).is_ok_and(|Field { id, start, end }| {
            let value = text.get(start..end);
            value.is_some_and(|value| value.chars().all(is_for_field))
                && controls.push(id, start, end)
        });
        if !is_kept {
            note_damaged_controls();
        }
    }
    controls
}

fn control_range_of(b: &[u8]) -> Result<Field, Damaged> {
    let (mut id, mut start, mut end) = (None, None, None);
    let offset = |f| usize::try_from(uint(f)?).map_err(|_| Damaged);
    for (tag, f) in fields(b)? {
        match tag {
            1 => {
                let number = u32_of(f)?;
                id = CONTROLS_READ.with_borrow(|read| read.ids.get(&number).copied().flatten());
            }
            2 => start = Some(offset(f)?),
            3 => end = Some(offset(f)?),
            _ => {}
        }
    }
    Ok(Field {
        id: id.ok_or(Damaged)?,
        start: start.ok_or(Damaged)?,
        end: end.ok_or(Damaged)?,
    })
}

/// Keep the fields of a form that are as the rest of Quill has them: each in one
/// place, in the main text. Returns whether any was not, or was damaged.
fn settle_controls(doc: &mut Document) -> bool {
    let ControlsRead { ids, are_damaged } = CONTROLS_READ.take();
    if ids.is_empty() {
        return are_damaged;
    }
    let mut is_sound = !are_damaged;
    let paras = doc.main.paras.iter_mut();
    let main: Vec<Anchors> = paras.map(|p| std::mem::take(&mut p.controls)).collect();
    // What is left is in a note, a comment or a header.
    doc.each_paragraph_mut(&mut |p| {
        is_sound &= p.controls.is_empty();
        p.controls = Anchors::default();
    });
    let mut seen = std::collections::HashSet::new();
    for (p, controls) in doc.main.paras.iter_mut().zip(main) {
        for Field { id, start, end } in controls.fields() {
            is_sound &= seen.insert(id) && p.controls.push(id, start, end);
        }
    }
    // One that is nowhere had a place.
    !is_sound || seen.len() < ids.len()
}

/// A character format, with its tracked change only when `tracked`.
fn read_chp_in(b: &[u8], tracked: bool) -> Result<CharProps, Damaged> {
    let mut c = CharProps::default();
    for (tag, f) in fields(b)? {
        match tag {
            1 => c.font = u16_of(f)?,
            2 => c.size = u16_of(f)?,
            3 => c.bold = flag(f)?,
            4 => c.italic = flag(f)?,
            5 => {
                c.underline = match uint(f)? {
                    1 => Underline::Single,
                    2 => Underline::Word,
                    3 => Underline::Double,
                    4 => Underline::Dotted,
                    _ => Underline::None,
                }
            }
            6 => c.strike = flag(f)?,
            9 => c.small_caps = flag(f)?,
            10 => c.all_caps = flag(f)?,
            11 => c.hidden = flag(f)?,
            22 => c.field_marker = flag(f)?,
            12 => c.color = Rgb(u32_of(f)? & 0xFF_FFFF),
            24 => c.highlight = Some(Rgb(u32_of(f)? & 0xFF_FFFF)),
            13 => c.position = i32_of(f)?,
            14 => c.spacing = i32_of(f)?,
            15 => c.object = u32_of(f)?,
            16 => c.link = read_link(f)?,
            17 if tracked => c.rev = read_revision(f)?,
            18 => c.comment = u32_of(f)?,
            23 if tracked => c.zotero = u32_of(f)?,
            25 => c.word = read_word(f)?,
            19 => c.character_style = u16_of(f)?,
            20 => c.direct_format = u16_of(f)? & quill_core::character_styles::CharacterFormat::ALL,
            21 => {
                c.script = match u16_of(f)? {
                    1 => Script::Super,
                    2 => Script::Sub,
                    _ => Script::None,
                }
            }
            _ => {}
        }
    }
    Ok(c)
}

fn read_revision(b: &[u8]) -> Result<u32, Damaged> {
    use quill_core::revision::{Revision, Stamp};
    let read_stamp = |b: &[u8]| -> Result<Stamp, Damaged> {
        let (mut author, mut date) = (String::new(), String::new());
        for (tag, f) in fields(b)? {
            match tag {
                1 => author = text(f),
                2 => date = text(f),
                _ => {}
            }
        }
        Ok(Stamp::new(&author, &date))
    };
    let mut r = Revision::default();
    let (mut by, mut old) = (None, None);
    for (tag, f) in fields(b)? {
        match tag {
            1 => r.inserted = Some(read_stamp(f)?),
            2 => r.deleted = Some(read_stamp(f)?),
            3 => by = Some(read_stamp(f)?),
            // A format change's old format is read without its own
            // revision, so a damaged file can't nest them.
            4 => old = Some(read_chp_in(f, false)?),
            _ => {}
        }
    }
    if let (Some(by), Some(old)) = (by, old) {
        r.formatted = Some((by, old));
    }
    Ok(quill_core::revision::intern(r))
}

fn read_link(b: &[u8]) -> Result<u32, Damaged> {
    let mut l = quill_core::Link::new("");
    for (tag, f) in fields(b)? {
        match tag {
            1 => l.url = text(f),
            2 => l.new_window = flag(f)?,
            3 => l.hover = Rgb(u32_of(f)? & 0xFF_FFFF),
            4 => l.visited = Rgb(u32_of(f)? & 0xFF_FFFF),
            _ => {}
        }
    }
    Ok(if l.url.is_empty() {
        0
    } else {
        quill_core::link::intern(l)
    })
}

/// A thin-thick line's style number, 7 to 15 in `BorderStyle::THIN_THICK`
/// order. The RTF writer's exact Quill record uses the same numbers.
pub(crate) fn thin_thick_code(style: BorderStyle) -> u8 {
    BorderStyle::THIN_THICK
        .iter()
        .position(|&s| s == style)
        .map_or(0, |i| 7 + i as u8)
}

pub(crate) fn thin_thick_from_code(n: u64) -> Option<BorderStyle> {
    let i = usize::try_from(n.checked_sub(7)?).ok()?;
    BorderStyle::THIN_THICK.get(i).copied()
}

fn read_border_line(b: &[u8]) -> Result<BorderLine, Damaged> {
    let mut l = BorderLine::default();
    for (tag, f) in fields(b)? {
        match tag {
            1 => {
                l.style = match uint(f)? {
                    1 => BorderStyle::Dotted,
                    2 => BorderStyle::Hairline,
                    3 => BorderStyle::Single,
                    4 => BorderStyle::Thick,
                    5 => BorderStyle::Double,
                    6 => BorderStyle::Dashed,
                    n => thin_thick_from_code(n).unwrap_or(BorderStyle::None),
                }
            }
            2 => l.space = i32_of(f)?,
            3 => l.color = Rgb(uint(f)? as u32 & 0xFF_FFFF),
            4 => l.width = uint(f)?.min(u64::from(BorderLine::MAX_WIDTH)) as u8,
            _ => {}
        }
    }
    Ok(l)
}

fn read_borders(b: &[u8]) -> Result<Borders, Damaged> {
    let mut x = Borders::default();
    for (tag, f) in fields(b)? {
        match tag {
            1 => x.top = read_border_line(f)?,
            2 => x.bottom = read_border_line(f)?,
            3 => x.left = read_border_line(f)?,
            4 => x.right = read_border_line(f)?,
            5 => x.between = read_border_line(f)?,
            6 => x.shadow = flag(f)?,
            _ => {}
        }
    }
    Ok(x)
}

fn read_rel(b: &[u8]) -> Result<FrameRel, Damaged> {
    Ok(match uint(b)? {
        1 => FrameRel::Margin,
        2 => FrameRel::Page,
        _ => FrameRel::Column,
    })
}

fn read_align(b: &[u8]) -> Result<Align, Damaged> {
    Ok(match uint(b)? {
        1 => Align::Center,
        2 => Align::Right,
        3 => Align::Justify,
        _ => Align::Left,
    })
}

fn read_frame(b: &[u8]) -> Result<Frame, Damaged> {
    let mut fr = Frame::default();
    for (tag, f) in fields(b)? {
        match tag {
            1 => {
                fr.h = match read_kind(f)? {
                    (1, _) => FrameH::Center,
                    (2, _) => FrameH::Right,
                    (3, _) => FrameH::Inside,
                    (4, _) => FrameH::Outside,
                    (5, t) => FrameH::At(t),
                    _ => FrameH::Left,
                }
            }
            2 => fr.h_rel = read_rel(f)?,
            3 => {
                fr.v = match read_kind(f)? {
                    (1, _) => FrameV::Top,
                    (2, _) => FrameV::Center,
                    (3, _) => FrameV::Bottom,
                    (4, t) => FrameV::At(t),
                    _ => FrameV::InLine,
                }
            }
            4 => fr.v_rel = read_rel(f)?,
            5 => fr.width = Some(i32_of(f)?),
            6 => fr.from_text = i32_of(f)?,
            7 => fr.drop_lines = uint(f)?.min(u8::MAX as u64) as u8,
            8 => fr.in_margin = flag(f)?,
            9 => fr.overlay = flag(f)?,
            10 => fr.avoid_body = flag(f)?,
            _ => {}
        }
    }
    Ok(fr)
}

fn read_list_definition(b: &[u8]) -> Result<quill_core::numbering::ListDefinition, Damaged> {
    use quill_core::numbering::{LEVELS, ListDefinition, ListKind, ListLevel};
    let mut d = ListDefinition::standard(false);
    d.levels.clear();
    for (tag, f) in fields(b)? {
        match tag {
            1 => d.name = text(f),
            2 => {
                d.kind = match uint(f)? {
                    0 => ListKind::SingleLevel,
                    2 => ListKind::Multilevel,
                    _ => ListKind::HybridMultilevel,
                }
            }
            3 => d.nsid = u32_of(f)?,
            4 => d.template = u32_of(f)?,
            5 => d.style_link = Some(text(f)),
            6 => d.num_style_link = Some(text(f)),
            7 if d.levels.len() < LEVELS => d.levels.push(read_list_level(f)?),
            7 => return Err(Damaged),
            _ => {}
        }
    }
    while d.levels.len() < LEVELS {
        d.levels.push(ListLevel::numbered(d.levels.len()));
    }
    Ok(d)
}

fn read_list_level(b: &[u8]) -> Result<quill_core::numbering::ListLevel, Damaged> {
    use quill_core::numbering::{LevelAlign, LevelSuffix, ListLevel, MAX_LEVEL_TEXT};
    let mut l = ListLevel::numbered(0);
    let (mut mask, mut props) = (0, CharProps::default());
    for (tag, f) in fields(b)? {
        match tag {
            1 => l.start = i32_of(f)?.max(0),
            2 => l.format = text(f),
            3 => l.custom = Some(text(f)),
            4 => l.text = text(f).chars().take(MAX_LEVEL_TEXT).collect(),
            5 => l.restart = Some(u16_of(f)?.min(8) as u8),
            6 => l.legal = flag(f)?,
            7 => {
                l.align = match uint(f)? {
                    1 => LevelAlign::Center,
                    2 => LevelAlign::End,
                    _ => LevelAlign::Start,
                }
            }
            8 => {
                l.suffix = match uint(f)? {
                    1 => LevelSuffix::Space,
                    2 => LevelSuffix::Nothing,
                    _ => LevelSuffix::Tab,
                }
            }
            9 => l.left = i32_of(f)?,
            10 => l.hanging = i32_of(f)?,
            11 => l.tab = Some(i32_of(f)?),
            12 => l.style = Some(u16_of(f)?),
            13 => mask = u16_of(f)?,
            14 => props = read_chp(f)?,
            _ => {}
        }
    }
    l.chp = quill_core::character_styles::CharacterFormat::new(props, mask).with_word(props.word);
    Ok(l)
}

fn read_list_instance(b: &[u8]) -> Result<quill_core::numbering::ListInstance, Damaged> {
    use quill_core::numbering::{LEVELS, LevelOverride, ListInstance};
    let mut l = ListInstance {
        definition: 0,
        overrides: Vec::new(),
    };
    for (tag, f) in fields(b)? {
        match tag {
            1 => l.definition = u32_of(f)?,
            2 if l.overrides.len() < LEVELS => {
                let mut o = LevelOverride {
                    level: 0,
                    start: None,
                    definition: None,
                };
                for (tag, f) in fields(f)? {
                    match tag {
                        1 => o.level = u16_of(f)?.min(8) as u8,
                        2 => o.start = Some(i32_of(f)?.max(0)),
                        3 => o.definition = Some(read_list_level(f)?),
                        _ => {}
                    }
                }
                l.overrides.push(o);
            }
            2 => return Err(Damaged),
            _ => {}
        }
    }
    Ok(l)
}

fn read_pap(b: &[u8]) -> Result<ParaProps, Damaged> {
    let mut p = ParaProps::default();
    for (tag, f) in fields(b)? {
        match tag {
            1 => p.style = u16_of(f)?,
            2 => p.align = read_align(f)?,
            3 => p.left = i32_of(f)?,
            4 => p.right = i32_of(f)?,
            5 => p.first = i32_of(f)?,
            6 => p.before = i32_of(f)?,
            7 => p.after = i32_of(f)?,
            8 => {
                p.line = match read_kind(f)? {
                    (1, t) => LineSpacing::AtLeast(t),
                    (2, t) => LineSpacing::Exactly(t),
                    (3, m) => LineSpacing::Multiple(m.clamp(0, u16::MAX as i32) as u16),
                    _ => LineSpacing::Auto,
                }
            }
            9 => {
                let mut t = TabStop::default();
                let mut fill = None;
                for (tag, f) in fields(f)? {
                    match tag {
                        1 => t.pos = i32_of(f)?,
                        2 => {
                            t.align = match uint(f)? {
                                1 => TabAlign::Center,
                                2 => TabAlign::Right,
                                3 => TabAlign::Decimal,
                                4 => TabAlign::Bar,
                                _ => TabAlign::Left,
                            }
                        }
                        3 => {
                            t.leader = match uint(f)? {
                                1 => TabLeader::Dots,
                                2 => TabLeader::Dashes,
                                3 => TabLeader::Underline,
                                // Its text, tag 5, may come after.
                                4 => TabLeader::Char(' '),
                                _ => TabLeader::None,
                            }
                        }
                        4 => {
                            t.on = u32::try_from(uint(f)?)
                                .ok()
                                .and_then(char::from_u32)
                                .filter(|c| !c.is_control())
                                .unwrap_or(TabStop::POINT)
                        }
                        5 => {
                            fill = u32::try_from(uint(f)?)
                                .ok()
                                .and_then(char::from_u32)
                                .map(TabLeader::from_char)
                        }
                        _ => {}
                    }
                }
                // A character leader without its character, or with a space
                // or control character, fills nothing; a period, hyphen or
                // underscore is Word's own leader.
                if let TabLeader::Char(_) = t.leader {
                    t.leader = fill.unwrap_or(TabLeader::None);
                }
                p.tabs.push(t);
            }
            10 => p.page_break_before = flag(f)?,
            11 => p.keep_with_next = flag(f)?,
            12 => p.keep_together = flag(f)?,
            13 => p.suppress_line_numbers = flag(f)?,
            20 => p.widow_control = !flag(f)?,
            14 => p.borders = read_borders(f)?,
            19 => p.shading_color = Some(Rgb(u32_of(f)? & 0xFF_FFFF)),
            16 => p.in_table = flag(f)?,
            18 => p.nest = u16_of(f)?.min(quill_core::limits::MAX_TABLE_LEVEL as u16 - 1) as u8,
            17 => p.frame = Some(read_frame(f)?),
            21 => p.list_back = u16_of(f)?,
            22 => {
                let mut r = quill_core::numbering::ListRef::default();
                for (tag, f) in fields(f)? {
                    match tag {
                        1 => r.list = u32_of(f)?,
                        2 => r.level = u16_of(f)?.min(8) as u8,
                        _ => {}
                    }
                }
                p.list = Some(r);
            }
            23 => p.before_is_auto = flag(f)?,
            24 => p.after_is_auto = flag(f)?,
            25 => p.contextual_spacing = flag(f)?,
            26 => p.word = read_word(f)?,
            _ => {}
        }
    }
    Ok(p)
}

fn read_float(b: &[u8]) -> Result<quill_core::props::TableFloat, Damaged> {
    // The position is read as a frame's is; the distances are its own.
    let at = read_frame(b)?;
    let mut from_text = quill_core::props::Padding::default();
    for (tag, f) in fields(b)? {
        match tag {
            11 => from_text.left = i32_of(f)?,
            12 => from_text.top = i32_of(f)?,
            13 => from_text.right = i32_of(f)?,
            14 => from_text.bottom = i32_of(f)?,
            _ => {}
        }
    }
    Ok(quill_core::props::TableFloat {
        h: at.h,
        h_rel: at.h_rel,
        v: at.v,
        v_rel: at.v_rel,
        from_text,
    })
}

fn read_row(b: &[u8], budget: &mut crate::ReadBudget) -> Result<RowProps, Damaged> {
    let mut r = RowProps {
        repeat_header: false,
        cells: Vec::new(),
        gap: 0,
        indent: 0,
        height: RowHeight::Auto,
        align: Align::Left,
        spacing: Default::default(),
        keep_whole: false,
        alt: None,
        float: None,
        cell_spacing: 0,
        outline: Default::default(),
        word: 0,
        table_word: 0,
    };
    let mut alt = quill_core::props::TableAlt::default();
    for (tag, f) in fields(b)? {
        match tag {
            1 => {
                // A cell costs far more to hold than to name, so the row
                // stops as soon as its cells would pass the limit.
                if !budget.cells_fit(r.cells.len() + 1) {
                    return Err(Damaged);
                }
                let mut c = CellProps::default();
                for (tag, f) in fields(f)? {
                    match tag {
                        1 => c.width = i32_of(f)?,
                        2 => c.borders = read_borders(f)?,
                        5 => c.shading_color = Some(Rgb(u32_of(f)? & 0xFF_FFFF)),
                        4 => {
                            c.valign = match u16_of(f)? {
                                1 => VAlign::Center,
                                2 => VAlign::Bottom,
                                _ => VAlign::Top,
                            }
                        }
                        6 => {
                            c.vmerge = match u16_of(f)? {
                                1 => VMerge::Restart,
                                2 => VMerge::Continue,
                                _ => VMerge::None,
                            }
                        }
                        7 => c.pad.left = Some(i32_of(f)?),
                        8 => c.pad.top = Some(i32_of(f)?),
                        9 => c.pad.right = Some(i32_of(f)?),
                        10 => c.pad.bottom = Some(i32_of(f)?),
                        11 => c.diagonal_down = read_border_line(f)?,
                        12 => c.diagonal_up = read_border_line(f)?,
                        13 => c.hide_mark = flag(f)?,
                        14 => c.word = read_word(f)?,
                        _ => {}
                    }
                }
                r.cells.push(c);
            }
            2 => r.gap = i32_of(f)?,
            3 => r.indent = i32_of(f)?,
            4 => {
                r.height = match read_kind(f)? {
                    (1, t) => RowHeight::AtLeast(t),
                    (2, t) => RowHeight::Exactly(t),
                    _ => RowHeight::Auto,
                }
            }
            5 => r.align = read_align(f)?,
            6 => r.spacing.pad_top = i32_of(f)?,
            7 => r.spacing.pad_bottom = i32_of(f)?,
            8 => r.spacing.before = i32_of(f)?,
            9 => r.spacing.after = i32_of(f)?,
            10 => r.repeat_header = flag(f)?,
            11 => r.keep_whole = flag(f)?,
            12 => alt.title = text(f),
            13 => alt.description = text(f),
            14 => r.float = Some(read_float(f)?),
            15 => r.cell_spacing = i32_of(f)?.clamp(0, quill_core::props::MAX_CELL_SPACING),
            16 => r.outline = read_borders(f)?,
            17 => r.word = read_word(f)?,
            18 => r.table_word = read_word(f)?,
            _ => {}
        }
    }
    r.alt = quill_core::props::TableAlt::new(alt.title, alt.description);
    Ok(r)
}

fn read_page_border_line(b: &[u8]) -> Result<PageBorderLine, Damaged> {
    let mut line = PageBorderLine {
        style: "single".into(),
        color: None,
        size: 4,
        space: 0,
        shadow: false,
    };
    for (tag, f) in fields(b)? {
        match tag {
            1 => {
                let style = std::str::from_utf8(f).map_err(|_| Damaged)?;
                if style.len() <= 64 && style.bytes().all(|b| b.is_ascii_alphanumeric()) {
                    line.style = style.to_owned();
                }
            }
            2 => line.color = Some(Rgb(u32_of(f)? & 0xFF_FFFF)),
            3 => line.size = u16_of(f)?,
            4 => line.space = u16_of(f)?,
            5 => line.shadow = flag(f)?,
            _ => {}
        }
    }
    Ok(line)
}

fn read_page_borders(b: &[u8]) -> Result<PageBorders, Damaged> {
    let mut borders = PageBorders::default();
    for (tag, f) in fields(b)? {
        match tag {
            1..=4 => borders.sides[tag as usize - 1] = Some(read_page_border_line(f)?),
            5 => {
                borders.display = match uint(f)? {
                    1 => PageBorderDisplay::First,
                    2 => PageBorderDisplay::ExceptFirst,
                    _ => PageBorderDisplay::All,
                }
            }
            6 => borders.from_page_edge = flag(f)?,
            7 => borders.behind_text = flag(f)?,
            _ => {}
        }
    }
    Ok(borders)
}

fn read_section(b: &[u8], budget: &mut crate::ReadBudget) -> Result<SectionProps, Damaged> {
    // A missing distance means none, not the default.
    let mut s = SectionProps {
        line_from_text: None,
        ..SectionProps::default()
    };
    for (tag, f) in fields(b)? {
        match tag {
            1 => {
                s.start = match uint(f)? {
                    0 => SectionStart::NoBreak,
                    1 => SectionStart::NewColumn,
                    3 => SectionStart::EvenPage,
                    4 => SectionStart::OddPage,
                    _ => SectionStart::NewPage,
                }
            }
            2 => s.columns = u16_of(f)?.max(1),
            3 => s.column_spacing = i32_of(f)?,
            4 => s.header_from_top = i32_of(f)?,
            5 => s.footer_from_bottom = i32_of(f)?,
            6 => s.different_first_page = flag(f)?,
            7 => {
                s.page_number_format = match uint(f)? {
                    1 => PageNumberFormat::UpperRoman,
                    2 => PageNumberFormat::LowerRoman,
                    3 => PageNumberFormat::UpperLetter,
                    4 => PageNumberFormat::LowerLetter,
                    _ => PageNumberFormat::Arabic,
                }
            }
            8 => s.restart_page_numbers = flag(f)?,
            18 => s.page_number_start = uint(f)?.clamp(1, u32::MAX as u64) as u32,
            9 => s.margin_page_numbers = flag(f)?,
            10 => s.page_number_from_top = i32_of(f)?,
            11 => s.page_number_from_right = i32_of(f)?,
            13 => {
                s.line_numbers = match uint(f)? {
                    1 => LineNumbering::ByPage,
                    2 => LineNumbering::BySection,
                    3 => LineNumbering::Continuous,
                    _ => LineNumbering::Off,
                }
            }
            14 => s.line_count_by = u16_of(f)?.max(1),
            15 => s.line_from_text = Some(i32_of(f)?),
            16 => {
                let mut set = vec![Story::new(Paragraph::default()); StoryId::HEADERS.len()];
                for (tag, f) in fields(f)? {
                    if tag != 1 {
                        continue;
                    }
                    let (mut k, mut st) = (usize::MAX, None);
                    for (tag, f) in fields(f)? {
                        match tag {
                            1 => k = uint(f)?.min(usize::MAX as u64) as usize,
                            2 => st = Some(read_story(f, budget)?),
                            _ => {}
                        }
                    }
                    if let (Some(slot), Some(st)) = (set.get_mut(k), st) {
                        *slot = st;
                    }
                }
                s.headers = Some(Arc::new(set));
            }
            17 => {
                let mut m = quill_core::SectionMargins::default();
                for (tag, f) in fields(f)? {
                    let slot = match tag {
                        1 => &mut m.left,
                        2 => &mut m.right,
                        3 => &mut m.top,
                        4 => &mut m.bottom,
                        5 => &mut m.gutter,
                        _ => continue,
                    };
                    *slot = i32_of(f)?;
                }
                s.margins = Some(m);
            }
            19 => s.page_borders = Some(Box::new(read_page_borders(f)?)),
            20 => s.word = read_word(f)?,
            _ => {}
        }
    }
    Ok(s)
}

fn read_document_props(b: &[u8]) -> Result<DocumentProps, Damaged> {
    let mut p = DocumentProps::default();
    for (tag, f) in fields(b)? {
        match tag {
            1 => p.page_width = i32_of(f)?,
            2 => p.page_height = i32_of(f)?,
            3 => p.margin_left = i32_of(f)?,
            4 => p.margin_right = i32_of(f)?,
            5 => p.margin_top = i32_of(f)?,
            6 => p.margin_bottom = i32_of(f)?,
            7 => p.top_exact = flag(f)?,
            8 => p.bottom_exact = flag(f)?,
            9 => p.gutter = i32_of(f)?,
            10 => p.mirror_margins = flag(f)?,
            11 => p.default_tab = i32_of(f)?,
            14 => p.even_odd_headers = flag(f)?,
            15 => {
                p.footnote_position = match uint(f)? {
                    1 => FootnotePosition::BeneathText,
                    2 => FootnotePosition::EndOfSection,
                    3 => FootnotePosition::EndOfDocument,
                    _ => FootnotePosition::BottomOfPage,
                }
            }
            16 => p.footnote_restart_each_page = flag(f)?,
            17 => p.footnote_start = u16_of(f)?.max(1),
            18 => p.track_changes = flag(f)?,
            19 => {
                let mut t = quill_core::contents::TocOptions::default();
                for (tag, g) in fields(f)? {
                    match tag {
                        1 => t.outline = flag(g)?,
                        2 => t.page_numbers = flag(g)?,
                        3 => t.from = (uint(g)?.clamp(1, 9)) as u8,
                        4 => t.to = (uint(g)?.clamp(1, 9)) as u8,
                        5 => t.entries = flag(g)?,
                        _ => {}
                    }
                }
                t.to = t.to.max(t.from);
                p.live_toc = Some(t);
            }
            20 => {
                p.view = match uint(f)? {
                    0 => Some(SavedView::Normal),
                    1 => Some(SavedView::Outline),
                    2 => Some(SavedView::PageLayout),
                    _ => None,
                }
            }
            22 => p.citation_style = read_style_code(uint(f)?),
            23 => {
                let mut b = BibliographyOptions::default();
                for (tag, g) in fields(f)? {
                    match tag {
                        1 => b.title = text(g),
                        2 => b.cited_only = flag(g)?,
                        _ => {}
                    }
                }
                p.bibliography = Some(b);
            }
            24 => p.template = flag(f)?,
            25 => p.window = Some(read_window(f)?),
            26 => p.zotero_data = text(f),
            27 => {
                p.word_mode = uint(f)?.clamp(
                    DocumentProps::OLDEST_WORD_MODE.into(),
                    DocumentProps::NEWEST_WORD_MODE.into(),
                ) as u8;
            }
            28 => p.word = read_word(f)?,
            _ => {}
        }
    }
    Ok(p)
}

/// A saved window. A frame with a part missing, or a size no screen has,
/// is left out; the zoom is checked when the window opens.
fn read_window(b: &[u8]) -> Result<SavedWindow, Damaged> {
    let mut frame = [None; 4];
    let mut zoom = 0;
    for (tag, f) in fields(b)? {
        match tag {
            1 | 2 => frame[tag as usize - 1] = Some(i32_of(f)?),
            3 | 4 => frame[tag as usize - 1] = Some(uint(f)?.min(i32::MAX as u64) as i32),
            5 => zoom = u32_of(f)?,
            _ => {}
        }
    }
    let frame = match frame {
        [Some(left), Some(top), Some(width), Some(height)]
            if [left, top].iter().all(|v| v.abs() <= 1_000_000)
                && [width, height].iter().all(|v| (1..=100_000).contains(v)) =>
        {
            Some([left, top, width, height])
        }
        _ => None,
    };
    Ok(SavedWindow { frame, zoom })
}

fn read_name(b: &[u8]) -> Result<Name, Damaged> {
    let (mut org, mut a, mut first, mut middle) =
        (false, String::new(), String::new(), String::new());
    for (tag, f) in fields(b)? {
        match tag {
            1 => org = flag(f)?,
            2 => a = text(f),
            3 => first = text(f),
            4 => middle = text(f),
            _ => {}
        }
    }
    Ok(if org {
        Name::Org(a)
    } else {
        Name::Person {
            last: a,
            first,
            middle,
        }
    })
}

fn read_source(b: &[u8]) -> Result<Source, Damaged> {
    let mut s = Source::default();
    for (tag, f) in fields(b)? {
        match tag {
            1 => s.tag = text(f),
            2 => s.kind = read_kind_code(uint(f)?),
            3 if s.authors.len() < quill_core::limits::MAX_SOURCE_NAMES => {
                s.authors.push(read_name(f)?)
            }
            4 if s.editors.len() < quill_core::limits::MAX_SOURCE_NAMES => {
                s.editors.push(read_name(f)?)
            }
            10 => s.title = text(f),
            11 => s.container = text(f),
            12 => s.year = text(f),
            13 => s.month = text(f),
            14 => s.day = text(f),
            15 => s.volume = text(f),
            16 => s.issue = text(f),
            17 => s.pages = text(f),
            18 => s.edition = text(f),
            19 => s.publisher = text(f),
            20 => s.city = text(f),
            21 => s.url = text(f),
            22 => s.doi = text(f),
            23 => s.accessed = text(f),
            _ => {}
        }
    }
    Ok(s)
}

fn read_entry(b: &[u8]) -> Result<CitationEntry, Damaged> {
    let mut e = CitationEntry::default();
    for (tag, f) in fields(b)? {
        match tag {
            1 => e.tag = text(f),
            2 => e.prefix = text(f),
            3 => e.suffix = text(f),
            4 => e.pages = text(f),
            5 => {
                let bits = uint(f)?;
                e.no_author = bits & 1 != 0;
                e.no_year = bits & 2 != 0;
                e.no_title = bits & 4 != 0;
            }
            _ => {}
        }
    }
    Ok(e)
}

fn read_summary(b: &[u8]) -> Result<SummaryInfo, Damaged> {
    let mut s = SummaryInfo::default();
    for (tag, f) in fields(b)? {
        match tag {
            1 => s.title = text(f),
            2 => s.subject = text(f),
            3 => s.author = text(f),
            4 => s.version = text(f),
            5 => s.keywords = text(f),
            _ => {}
        }
    }
    Ok(s)
}

fn read_style(b: &[u8]) -> Result<Style, Damaged> {
    let mut s = Style {
        name: String::new(),
        based_on: None,
        next: 0,
        pap: ParaProps::default(),
        chp: CharProps::default(),
        builtin: false,
        character: 0,
        own_chp: CharProps::default(),
        word: 0,
    };
    for (tag, f) in fields(b)? {
        match tag {
            1 => s.name = text(f),
            2 => s.based_on = Some(u16_of(f)?),
            3 => s.next = u16_of(f)?,
            4 => s.pap = read_pap(f)?,
            5 => s.chp = read_chp(f)?,
            6 => s.builtin = flag(f)?,
            7 => s.character = u16_of(f)?,
            8 => s.own_chp = read_chp(f)?,
            9 => s.word = read_word(f)?,
            _ => {}
        }
    }
    if s.character == 0 {
        s.own_chp = s.chp;
    }
    Ok(s)
}

fn read_paragraph(b: &[u8], budget: &mut crate::ReadBudget) -> Result<Paragraph, Damaged> {
    let mut p = Paragraph::default();
    let (mut controls, mut edges) = (Vec::new(), Vec::new());
    for (tag, f) in fields(b)? {
        match tag {
            1 => p.text = std::str::from_utf8(f).map_err(|_| Damaged)?.to_owned(),
            2 => {
                let mut run = Run {
                    len: 0,
                    chp: CharProps::default(),
                };
                for (tag, f) in fields(f)? {
                    match tag {
                        1 => run.len = uint(f)?.min(usize::MAX as u64) as usize,
                        2 => run.chp = read_chp(f)?,
                        _ => {}
                    }
                }
                p.runs.push(run);
            }
            3 => p.pap = read_pap(f)?,
            4 => {
                p.mark = match uint(f)? {
                    1 => Mark::CellEnd,
                    2 => Mark::RowEnd,
                    3 => Mark::SectionBreak,
                    _ => Mark::Paragraph,
                }
            }
            5 => p.mark_chp = read_chp(f)?,
            6 => p.row = Some(Box::new(read_row(f, budget)?)),
            7 => p.section = Some(Box::new(read_section(f, budget)?)),
            8 => p.bibliography_entry = uint(f)? != 0,
            9 => controls.push(f),
            10 => edges.push(f),
            _ => {}
        }
    }
    p.controls = read_control_ranges(&controls, &p.text);
    p.bookmarks = bookmarks::read_edges(&edges);
    Ok(p)
}

/// How many stories may sit inside one another while reading. A real file
/// needs two: the main text, and the headers of a section in it. A file
/// that nests further is damaged, and reading it any deeper would run out
/// of stack and take the whole program down.
const MAX_STORY_DEPTH: usize = 8;

thread_local! {
    static STORY_DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Counts one story being read; the count drops again when it is done.
struct DepthGuard;

impl DepthGuard {
    fn enter() -> Result<DepthGuard, Damaged> {
        STORY_DEPTH.with(|d| {
            if d.get() >= MAX_STORY_DEPTH {
                return Err(Damaged);
            }
            d.set(d.get() + 1);
            Ok(DepthGuard)
        })
    }
}

impl Drop for DepthGuard {
    fn drop(&mut self) {
        STORY_DEPTH.with(|d| d.set(d.get() - 1));
    }
}

fn read_story(b: &[u8], budget: &mut crate::ReadBudget) -> Result<Story, Damaged> {
    let _depth = DepthGuard::enter()?;
    let mut paras = Vec::new();
    for (tag, f) in fields(b)? {
        if tag == 1 {
            let paragraph = read_paragraph(f, budget)?;
            if !budget.add_paragraph(&paragraph) || budget.full() {
                return Err(Damaged);
            }
            paras.push(paragraph);
        }
    }
    Ok(Story { paras })
}

/// Read a `.qwp` file.
pub fn read(bytes: &[u8]) -> Result<Document, String> {
    read_reported(bytes).map(|(doc, _)| doc)
}

/// Read a `.qwp` file, noting when a newer Quill wrote it in a newer minor
/// version, whose fields this one skips.
pub fn read_reported(bytes: &[u8]) -> Result<(Document, crate::report::ImportReport), String> {
    let z = zip::Archive::open(bytes).map_err(|e| e.to_string())?;
    let mime = z.read("mimetype").map_err(|e| e.to_string())?;
    if !matches!(mime.as_deref(), Some(m) if m == MIMETYPE.as_bytes()) {
        return Err("This is not a Quill document.".into());
    }
    let bin = z
        .read("document.bin")
        .map_err(|e| e.to_string())?
        .ok_or("The document is missing from the file.")?;
    let rest = bin
        .strip_prefix(MAGIC.as_slice())
        .ok_or("The document in the file is damaged.")?;
    let (Some(major), Some(minor)) = (rest.get(0..2), rest.get(2..4)) else {
        return Err("The document in the file is damaged.".into());
    };
    let major = u16::from_le_bytes([major[0], major[1]]);
    let minor = u16::from_le_bytes([minor[0], minor[1]]);
    if major > MAJOR {
        return Err(app_text!(
            "This document was saved by a newer version of ",
            ". Open it there and save a \
             copy as Word Document."
        )
        .into());
    }
    let mut report = crate::report::ImportReport::default();
    if major == MAJOR && minor > MINOR {
        report.note(crate::report::NEWER_QUILL);
    }
    let mut budget = crate::ReadBudget::default();
    let (doc, damaged) =
        read_body(&rest[4..], &z, &mut budget).map_err(|_| match budget.too_large() {
            Some(why) => format!("The document is too large for {APP_NAME}: {why}."),
            None => "The document in the file is damaged.".to_string(),
        })?;
    damaged.into_iter().for_each(|what| report.note(what));
    Ok((doc, report))
}

/// What reading the top-level body fields collects besides the document.
struct BodyFields {
    character_names: quill_core::character_styles::CharacterNames,
    fonts: Vec<String>,
    styles: Vec<Style>,
    objects: Vec<Object>,
    /// Picture files read so far, so entries sharing one share its data.
    loaded: HashMap<String, Arc<[u8]>>,
    /// Zotero's codes: the file's numbers and this process's.
    zotero: HashMap<u32, u32>,
}

impl BodyFields {
    /// Apply one top-level field of the body.
    fn field(
        &mut self,
        doc: &mut Document,
        tag: u32,
        f: &[u8],
        z: &zip::Archive,
        budget: &mut crate::ReadBudget,
    ) -> Result<(), Damaged> {
        match tag {
            1 => self.fonts.push(text(f)),
            2 => self.styles.push(read_style(f)?),
            13 => self.character_style(doc, f)?,
            14 => {
                if doc.styles.numbering.definitions.len()
                    >= quill_core::limits::MAX_LIST_DEFINITIONS
                {
                    return Err(Damaged);
                }
                let d = read_list_definition(f)?;
                doc.styles.numbering.definitions.push(d);
            }
            15 => {
                if doc.styles.numbering.lists.len() >= quill_core::limits::MAX_LISTS {
                    return Err(Damaged);
                }
                let l = read_list_instance(f)?;
                doc.styles.numbering.lists.push(l);
            }
            3 => doc.props = read_document_props(f)?,
            4 => doc.section = read_section(f, budget)?,
            5 => doc.summary = read_summary(f)?,
            6 => doc.main = read_story(f, budget)?,
            7 => doc.notes = read_story(f, budget)?,
            8 => doc.annotations = read_story(f, budget)?,
            9 => Self::header_story(doc, f, budget)?,
            10 => self
                .objects
                .push(read_picture(f, z, &mut self.loaded, budget)?),
            11 => Self::note_mark(doc, f)?,
            12 => Self::annotation_field(doc, f)?,
            16 => {
                let src = read_source(f)?;
                if doc.sources.len() < quill_core::limits::MAX_SOURCES {
                    doc.sources.push(src);
                }
            }
            17 => Self::citation_field(doc, f)?,
            18 if doc.font_alternates.len() < 4096 => Self::font_alternate(doc, f)?,
            19 => self.zotero_code(f)?,
            _ => {}
        }
        Ok(())
    }

    /// Tag 13: a named character style.
    fn character_style(&mut self, doc: &mut Document, f: &[u8]) -> Result<(), Damaged> {
        let (mut name, mut mask, mut props) = (String::new(), 0, CharProps::default());
        let mut word = 0;
        for (tag, f) in fields(f)? {
            match tag {
                1 => name = text(f),
                2 => mask = u16_of(f)?,
                3 => props = read_chp(f)?,
                4 => word = read_word(f)?,
                _ => {}
            }
        }
        if self
            .character_names
            .add(
                &mut doc.styles,
                &name,
                quill_core::character_styles::CharacterFormat::new(props, mask)
                    .with_word(props.word),
            )
            .is_none()
        {
            return Err(Damaged);
        }
        if let Some(style) = doc.styles.characters.last_mut() {
            style.word = word;
        }
        Ok(())
    }

    /// Tag 9: the story of one header or footer.
    fn header_story(
        doc: &mut Document,
        f: &[u8],
        budget: &mut crate::ReadBudget,
    ) -> Result<(), Damaged> {
        let (mut k, mut s) = (usize::MAX, None);
        for (tag, f) in fields(f)? {
            match tag {
                1 => k = uint(f)?.min(usize::MAX as u64) as usize,
                2 => s = Some(read_story(f, budget)?),
                _ => {}
            }
        }
        if let (Some(&id), Some(s)) = (StoryId::HEADERS.get(k), s) {
            *story_mut(doc, id) = s;
        }
        Ok(())
    }

    /// Tag 11: a note's mark text.
    fn note_mark(doc: &mut Document, f: &[u8]) -> Result<(), Damaged> {
        let (mut id, mut m) = (0, String::new());
        for (tag, f) in fields(f)? {
            match tag {
                1 => id = u32_of(f)?,
                2 => m = text(f),
                _ => {}
            }
        }
        doc.note_marks.insert(id, m);
        Ok(())
    }

    /// Tag 12: an annotation's author, date, reply and resolved state.
    fn annotation_field(doc: &mut Document, f: &[u8]) -> Result<(), Damaged> {
        let (mut id, mut info) = (0, AnnotationInfo::default());
        for (tag, f) in fields(f)? {
            match tag {
                1 => id = u32_of(f)?,
                2 => info.initials = text(f),
                3 => info.author = text(f),
                4 => info.date = text(f),
                5 => info.parent = Some(u32_of(f)?),
                6 => info.done = flag(f)?,
                _ => {}
            }
        }
        doc.annotation_info.insert(id, info);
        Ok(())
    }

    /// Tag 17: a citation and its entries.
    fn citation_field(doc: &mut Document, f: &[u8]) -> Result<(), Damaged> {
        let (mut id, mut c) = (0, Citation::default());
        for (tag, g) in fields(f)? {
            match tag {
                1 => id = u32_of(g)?,
                2 if c.entries.len() < quill_core::limits::MAX_CITATION_ENTRIES => {
                    c.entries.push(read_entry(g)?)
                }
                _ => {}
            }
        }
        if doc.citations.len() < quill_core::limits::MAX_CITATIONS {
            doc.citations.insert(id, c);
        }
        Ok(())
    }

    /// Tag 19: a Zotero code and the number runs know it by.
    fn zotero_code(&mut self, f: &[u8]) -> Result<(), Damaged> {
        let (mut number, mut code) = (0, String::new());
        for (tag, f) in fields(f)? {
            match tag {
                1 => number = u32_of(f)?,
                2 => code = text(f),
                _ => {}
            }
        }
        if number != 0 {
            let id = quill_core::zotero::intern(&code);
            self.zotero.insert(number, id);
        }
        Ok(())
    }

    /// Tag 18: a font and the name it is shown as.
    fn font_alternate(doc: &mut Document, f: &[u8]) -> Result<(), Damaged> {
        let (mut name, mut alternate) = ("", "");
        for (tag, data) in fields(f)? {
            match tag {
                1 => name = std::str::from_utf8(data).map_err(|_| Damaged)?,
                2 => alternate = std::str::from_utf8(data).map_err(|_| Damaged)?,
                _ => {}
            }
        }
        if !name.is_empty() && !alternate.is_empty() && name.len() <= 1020 && alternate.len() <= 255
        {
            doc.font_alternates
                .insert(name.to_owned(), alternate.to_owned());
        }
        Ok(())
    }
}

/// The document, and what in it was damaged and left out.
fn read_body(
    b: &[u8],
    z: &zip::Archive,
    budget: &mut crate::ReadBudget,
) -> Result<(Document, Vec<&'static str>), Damaged> {
    let mut doc = Document::for_import();
    let mut body = BodyFields {
        character_names: quill_core::character_styles::CharacterNames::of(&doc.styles),
        fonts: Vec::new(),
        styles: Vec::new(),
        objects: Vec::new(),
        loaded: HashMap::new(),
        zotero: HashMap::new(),
    };
    // What the rest names by number comes first, wherever the file has it.
    WORD_READ.take();
    CONTROLS_READ.take();
    bookmarks::begin();
    for (tag, f) in fields(b)? {
        if tag == 20 {
            read_word_settings(f)?;
        }
    }
    for (tag, f) in fields(b)? {
        match tag {
            21 => read_control(&mut doc, f),
            22 => bookmarks::read(&mut doc, f),
            _ => {}
        }
    }
    for (tag, f) in fields(b)? {
        body.field(&mut doc, tag, f, z, budget)?;
    }
    if !body.fonts.is_empty() {
        doc.fonts = body.fonts;
    }
    // Every list uses a definition the file holds.
    let numbering = &doc.styles.numbering;
    if numbering
        .lists
        .iter()
        .any(|l| l.definition as usize >= numbering.definitions.len())
    {
        return Err(Damaged);
    }
    if !body.styles.is_empty() {
        doc.styles.styles = body.styles;
    }
    doc.objects = body.objects;
    // Only text is Zotero's, never a style.
    for s in &mut doc.styles.styles {
        s.chp.zotero = 0;
        s.own_chp.zotero = 0;
    }
    doc.renumber_zotero(&body.zotero);
    let mut damaged = Vec::new();
    if settle_controls(&mut doc) {
        damaged.push(crate::report::DAMAGED_FIELDS);
    }
    if !bookmarks::settle(&mut doc) {
        damaged.push(crate::report::DAMAGED_BOOKMARKS);
    }
    repair(&mut doc);
    doc.styles.ensure_normal_character();
    doc.styles.ensure_title_styles();
    if let Some(entries) = doc.existing_bibliography() {
        for p in &mut doc.main.paras[entries] {
            p.bibliography_entry = true;
        }
    }
    doc.forget_history();
    doc.mark_saved();
    Ok((doc, damaged))
}

/// The header or footer story `id`, to fill in.
fn story_mut(doc: &mut Document, id: StoryId) -> &mut Story {
    let k = StoryId::HEADERS.iter().position(|&s| s == id).unwrap_or(0);
    &mut doc.headers[k]
}

fn read_picture(
    b: &[u8],
    z: &zip::Archive,
    loaded: &mut HashMap<String, Arc<[u8]>>,
    budget: &mut crate::ReadBudget,
) -> Result<Object, Damaged> {
    let (mut format, mut pixels, mut natural, mut size) =
        (ImageFormat::Png, (0, 0), (0, 0), (0, 0));
    let mut crop = Crop::default();
    let mut file = String::new();
    let mut preview_file = String::new();
    let mut preview_pixels = None;
    let mut description = String::new();
    let mut caption = String::new();
    let mut link = String::new();
    let mut decorative = false;
    let mut kept = None;
    for (tag, f) in fields(b)? {
        match tag {
            1 => {
                format = if uint(f)? == 1 {
                    ImageFormat::Jpeg
                } else {
                    ImageFormat::Png
                }
            }
            2 => pixels.0 = u32_of(f)?,
            3 => pixels.1 = u32_of(f)?,
            4 => natural.0 = i32_of(f)?,
            5 => natural.1 = i32_of(f)?,
            6 => size.0 = i32_of(f)?,
            7 => size.1 = i32_of(f)?,
            8 => crop.left = i32_of(f)?,
            9 => crop.top = i32_of(f)?,
            10 => crop.right = i32_of(f)?,
            11 => crop.bottom = i32_of(f)?,
            12 => file = text(f),
            13 => preview_file = text(f),
            14 => preview_pixels.get_or_insert((0, 0)).0 = u32_of(f)?,
            15 => preview_pixels.get_or_insert((0, 0)).1 = u32_of(f)?,
            16 => description = text(f),
            17 => caption = text(f),
            18 => link = text(f),
            19 => decorative = uint(f)? != 0,
            20 => kept = read_kept(f, z, loaded, budget)?.map(Arc::new),
            _ => {}
        }
    }
    let data = stored_file(file, z, loaded, budget)?;
    let preview = if preview_file.is_empty() {
        None
    } else {
        let d = stored_file(preview_file, z, loaded, budget)?;
        let (format, w, h, _, _) = quill_core::picture::image_info(&d).ok_or(Damaged)?;
        if format != ImageFormat::Png || preview_pixels != Some((w, h)) {
            return Err(Damaged);
        }
        Some(d)
    };
    quill_core::limits::clip_picture_text(&mut description);
    quill_core::limits::clip_picture_text(&mut caption);
    if link.len() > quill_core::link::MAX_URL_BYTES {
        link.clear();
    }
    Ok(Object::Picture(Picture {
        data,
        preview,
        preview_pixels,
        format,
        pixels,
        natural,
        size,
        crop,
        description,
        caption,
        link,
        decorative,
        kept,
    }))
}

/// The bytes of a file in the document, shared by all that use it.
fn stored_file(
    name: String,
    z: &zip::Archive,
    loaded: &mut HashMap<String, Arc<[u8]>>,
    budget: &mut crate::ReadBudget,
) -> Result<Arc<[u8]>, Damaged> {
    let bytes = z.entry_size(&name).ok_or(Damaged)?;
    if !budget.add_picture(&name, bytes) || budget.full() {
        return Err(Damaged);
    }
    if let Some(data) = loaded.get(&name) {
        return Ok(data.clone());
    }
    let data: Arc<[u8]> = z.read(&name).map_err(|_| Damaged)?.ok_or(Damaged)?.into();
    loaded.insert(name, data.clone());
    Ok(data)
}

/// An object from Word. None for one that would break a .docx file, whose
/// picture is then only a picture.
fn read_kept(
    b: &[u8],
    z: &zip::Archive,
    loaded: &mut HashMap<String, Arc<[u8]>>,
    budget: &mut crate::ReadBudget,
) -> Result<Option<Kept>, Damaged> {
    let mut kept = Kept::default();
    for (tag, f) in fields(b)? {
        match tag {
            1 => {
                kept.kind = match uint(f)? {
                    1 => KeptKind::Chart,
                    2 => KeptKind::SmartArt,
                    3 => KeptKind::Picture,
                    _ => KeptKind::Shape,
                }
            }
            2 => kept.xml = text(f),
            3 => kept.links.push(read_kept_link(f)?),
            4 => {
                let mut name = String::new();
                let mut content_type = String::new();
                let mut links = Vec::new();
                for (tag, f) in fields(f)? {
                    match tag {
                        1 => name = text(f),
                        2 => content_type = text(f),
                        3 => links.push(read_kept_link(f)?),
                        _ => {}
                    }
                }
                let extension = name.rsplit_once('.').map_or("", |(_, e)| e);
                kept.files.push(KeptFile {
                    extension: crate::docx::kept::plain_extension(extension),
                    content_type,
                    data: stored_file(name, z, loaded, budget)?,
                    links,
                });
            }
            5 => kept.floating = uint(f)? != 0,
            6 => kept.likeness = uint(f)? != 0,
            _ => {}
        }
    }
    Ok(crate::docx::kept::is_sound(&kept).then_some(kept))
}

fn read_kept_link(b: &[u8]) -> Result<KeptLink, Damaged> {
    let mut link = KeptLink {
        id: String::new(),
        kind: String::new(),
        target: KeptTarget::Outside(String::new()),
    };
    for (tag, f) in fields(b)? {
        match tag {
            1 => link.id = text(f),
            2 => link.kind = text(f),
            3 => link.target = KeptTarget::Outside(text(f)),
            4 => link.target = KeptTarget::File(u32_of(f)?),
            _ => {}
        }
    }
    Ok(link)
}

/// Make what was read safe to use: every story has a paragraph, runs fit
/// their text, and font, style and picture numbers point at something.
fn repair(doc: &mut Document) {
    doc.keep_sources_in_bounds();
    let fonts = doc.fonts.len().max(1) as u16;
    let styles = doc.styles.styles.len().max(1) as u16;
    let characters = doc.styles.characters.len();
    let fix_chp = |c: &mut CharProps| {
        if c.character_style as usize > characters {
            c.character_style = 0;
            c.direct_format = 0;
        }
        if c.font >= fonts {
            c.font = 0;
        }
    };
    let fix_pap = |p: &mut ParaProps| {
        if p.style >= styles {
            p.style = 0;
        }
    };
    for s in &mut doc.styles.characters {
        fix_chp(&mut s.format.props);
    }
    for s in &mut doc.styles.styles {
        fix_pap(&mut s.pap);
        fix_chp(&mut s.chp);
        if s.based_on.is_some_and(|b| b >= styles) {
            s.based_on = None;
        }
        if s.next >= styles {
            s.next = 0;
        }
    }
    doc.styles.break_based_on_loops();
    // A look has only what text typed in the field can have.
    doc.mend_looks(|c| {
        fix_chp(c);
        (c.object, c.link, c.comment, c.field_marker) = (0, 0, 0, false);
        c.keep_in_bounds();
    });
    let fix_story = |story: &mut Story, keep_section_headers: bool| {
        if story.paras.is_empty() {
            story.paras.push(Paragraph::default());
        }
        for p in &mut story.paras {
            // Only sections in the main text can own headers and footers.
            // A damaged native file may put them inside another story, but
            // no document operation can make or use that extra level.
            if !keep_section_headers && let Some(section) = &mut p.section {
                section.headers = None;
            }
            fix_pap(&mut p.pap);
            fix_chp(&mut p.mark_chp);
            // Runs must cover the text exactly, on char boundaries, with
            // nothing empty; if not, the text keeps the first run's format.
            let total = p
                .runs
                .iter()
                .try_fold(0usize, |total, run| total.checked_add(run.len));
            let mut at = 0;
            let sound = total == Some(p.text.len())
                && p.runs.iter().all(|r| {
                    at += r.len;
                    r.len > 0 && p.text.is_char_boundary(at)
                });
            if !sound {
                let chp = p.runs.first().map_or(p.mark_chp, |r| r.chp);
                p.runs.clear();
                if !p.text.is_empty() {
                    p.runs.push(Run {
                        len: p.text.len(),
                        chp,
                    });
                }
            }
            // Neighboring runs with the same format become one, except
            // pictures: each keeps its own run, as editing leaves them.
            let mut merged: Vec<Run> = Vec::with_capacity(p.runs.len());
            for mut r in p.runs.drain(..) {
                fix_chp(&mut r.chp);
                match merged.last_mut() {
                    Some(last) if last.chp == r.chp && r.chp.object == 0 => last.len += r.len,
                    _ => merged.push(r),
                }
            }
            p.runs = merged;
        }
    };
    fix_story(&mut doc.notes, false);
    fix_story(&mut doc.annotations, false);
    for h in &mut doc.headers {
        fix_story(h, false);
    }
    // Sections' own headers and footers, on their breaks and the last.
    let fix_section = |s: &mut SectionProps| {
        if let Some(set) = &mut s.headers {
            for st in Arc::make_mut(set) {
                fix_story(st, false);
            }
        }
    };
    fix_section(&mut doc.section);
    for p in &mut doc.main.paras {
        if let Some(s) = &mut p.section {
            fix_section(s);
        }
    }
    fix_story(&mut doc.main, true);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_and_style_codes_keep_their_qwp_meaning() {
        for style in BibStyle::ALL {
            assert_eq!(read_style_code(style_code(style)), style);
        }
        for kind in SourceKind::ALL {
            assert_eq!(read_kind_code(kind_code(kind)), kind);
        }
        assert_eq!(read_style_code(200), BibStyle::Apa);
        assert_eq!(read_kind_code(200), SourceKind::Book);
    }

    fn field(tag: u32, body: &[u8]) -> Vec<u8> {
        let mut o = Out::default();
        o.bytes(tag, body);
        o.0
    }

    /// A story whose only paragraph has a section whose headers hold a
    /// story of the same kind, `levels` times over.
    fn nested_story(levels: usize) -> Vec<u8> {
        let mut story = Vec::new();
        for _ in 0..levels {
            let entry = field(2, &story);
            let set = field(1, &entry);
            let section = field(16, &set);
            let para = field(7, &section);
            story = field(1, &para);
        }
        story
    }

    #[test]
    fn a_zotero_number_without_a_code_reads_as_ordinary_text() {
        let mut doc = quill_core::text::from_plain_text("See here.");
        let long = "x".repeat(quill_core::zotero::MAX_CODE_BYTES + 1);
        let mut chp_with =
            |n| doc.main.paras[0].format_range(n, n + 1, &mut |c| c.zotero = 7 + n as u32);
        (0..3).for_each(&mut chp_with);
        doc.styles.styles[0].chp.zotero = 7;
        let mut o = Out(Vec::new());
        // 7 has a code, 8 has none and 9 has one that is too long.
        for (n, code) in [(7, "ITEM a"), (9, long.as_str()), (0, "ITEM b")] {
            o.nest(19, |o| {
                o.uint(1, n);
                o.text(2, code);
            });
        }
        for s in &doc.styles.styles {
            o.nest(2, |o| style(o, s));
        }
        o.nest(6, |o| story(o, &doc.main));
        let bytes = write(&Document::new(), 0);
        let z = zip::Archive::open(&bytes).unwrap();
        let (back, _) = read_body(&o.0, &z, &mut crate::ReadBudget::default())
            .unwrap_or_else(|_| panic!("damaged"));
        let fields = back.zotero_fields();
        assert_eq!(fields.len(), 1);
        assert_eq!(&*fields[0].code(), "ITEM a");
        assert_eq!(back.zotero_text(&fields[0]), "S");
        assert!(back.styles.styles.iter().all(|s| s.chp.zotero == 0));
    }

    #[test]
    fn a_row_stops_building_at_the_cell_limit() {
        // Two bytes per empty cell, on one row: the cells are not
        // paragraphs, so only the cell limit stops them.
        let mut row = Vec::new();
        for _ in 0..quill_core::limits::MAX_CELLS + 1000 {
            row.extend(field(1, &[]));
        }
        let story = field(1, &field(6, &row));
        let mut budget = crate::ReadBudget::default();
        assert!(read_story(&story, &mut budget).is_err());
        let why = budget.too_large().unwrap();
        assert!(why.contains("table cells"), "{why}");
    }

    #[test]
    fn a_story_stops_building_at_the_paragraph_limit() {
        // Two bytes per empty paragraph: a small file asking for far more
        // paragraphs than Quill holds must stop at the limit, not build all.
        let mut story = Vec::new();
        for _ in 0..quill_core::limits::MAX_PARAGRAPHS + 1000 {
            story.extend(field(1, &[]));
        }
        let mut budget = crate::ReadBudget::default();
        assert!(read_story(&story, &mut budget).is_err());
        assert!(budget.too_large().is_some());
        assert!(budget.size.paragraphs <= quill_core::limits::MAX_PARAGRAPHS + 1);
    }

    #[test]
    fn picture_bytes_are_refused_before_their_entries_are_read() {
        let mut budget = crate::ReadBudget::default();
        assert!(budget.add_picture(
            "objects/one.png",
            quill_core::limits::MAX_PICTURE_DATA_BYTES
        ));
        // A second placement of the same file is free.
        assert!(budget.add_picture("objects/one.png", usize::MAX));
        assert!(!budget.add_picture("objects/two.png", 1));
        assert!(
            budget
                .too_large()
                .is_some_and(|why| why.contains("picture data"))
        );
    }

    #[test]
    fn stories_nested_without_end_are_damaged_not_a_crash() {
        let read = |bytes: &[u8]| read_story(bytes, &mut crate::ReadBudget::default());
        // A real file nests two deep; a few more still read.
        assert!(read(&nested_story(2)).is_ok());
        assert!(read(&nested_story(MAX_STORY_DEPTH - 1)).is_ok());
        // A crafted one that nests thousands deep is refused, on a small
        // stack as well as a large one.
        let deep = nested_story(5_000);
        assert!(deep.len() < 100_000);
        assert!(read(&deep).is_err());
        // The count went back to zero, so the next file reads as usual.
        assert!(read(&nested_story(2)).is_ok());
    }

    #[test]
    fn repair_drops_headers_nested_inside_another_header() {
        let mut doc = Document::new();
        let mut nested = Story::new(Paragraph::default());
        nested.paras[0].text = "héllo".into();
        nested.paras[0].runs = vec![
            Run {
                len: 2,
                chp: Default::default(),
            },
            Run {
                len: 900,
                chp: Default::default(),
            },
        ];
        let mut header = Story::new(Paragraph::default());
        header.paras[0].section = Some(Box::new(SectionProps {
            headers: Some(Arc::new(vec![nested])),
            ..Default::default()
        }));
        doc.main.paras[0].section = Some(Box::new(SectionProps {
            headers: Some(Arc::new(vec![header])),
            ..Default::default()
        }));

        repair(&mut doc);

        let header = &doc.main.paras[0]
            .section
            .as_ref()
            .unwrap()
            .headers
            .as_ref()
            .unwrap()[0];
        assert!(header.paras[0].section.as_ref().unwrap().headers.is_none());
        write(&doc, 0);
    }

    #[test]
    fn repair_replaces_run_lengths_that_overflow() {
        let mut doc = Document::new();
        doc.main.paras[0].text = "x".into();
        doc.main.paras[0].runs = vec![
            Run {
                len: usize::MAX,
                chp: Default::default(),
            },
            Run {
                len: 1,
                chp: Default::default(),
            },
        ];

        repair(&mut doc);

        assert_eq!(doc.main.paras[0].runs.len(), 1);
        assert_eq!(doc.main.paras[0].runs[0].len, 1);
    }

    /// `doc` saved, with its document.bin's version set to `major.minor`
    /// and a field no Quill knows added at its end.
    fn from_a_newer_quill(doc: &Document, major: u16, minor: u16) -> Vec<u8> {
        let bytes = write(doc, 0);
        let saved = zip::Archive::open(&bytes).unwrap();
        let mut bin = saved.read("document.bin").unwrap().unwrap();
        bin[8..10].copy_from_slice(&major.to_le_bytes());
        bin[10..12].copy_from_slice(&minor.to_le_bytes());
        bin.extend(field(9000, b"a feature from the future"));
        let mut z = zip::Writer::new(0);
        let names: Vec<String> = saved.names().map(str::to_string).collect();
        for name in names {
            let data = match name.as_str() {
                "document.bin" => bin.clone(),
                _ => saved.read(&name).unwrap().unwrap(),
            };
            z.add(&name, &data);
        }
        z.finish()
    }

    #[test]
    fn a_newer_minor_version_opens_what_it_can_with_a_warning() {
        let doc = quill_core::text::from_plain_text("Kept text");
        let (back, report) = read_reported(&from_a_newer_quill(&doc, MAJOR, MINOR + 1)).unwrap();
        assert_eq!(back.main.paras[0].text, "Kept text");
        assert_eq!(report.notes(), [crate::report::NEWER_QUILL]);
        // This version's own files, and older ones, open with no warning.
        for minor in [MINOR, MINOR - 1] {
            let (_, report) = read_reported(&from_a_newer_quill(&doc, MAJOR, minor)).unwrap();
            assert!(report.is_empty());
        }
    }

    #[test]
    fn a_newer_major_version_is_refused() {
        let doc = quill_core::text::from_plain_text("Text");
        let error = read(&from_a_newer_quill(&doc, MAJOR + 1, 0)).unwrap_err();
        assert!(error.contains("newer version"), "{error}");
    }

    /// The template flag comes back, and a document that is not a template
    /// gets no field for it, so its file is what it was before 1.15.
    #[test]
    fn the_template_flag_is_kept_and_written_only_when_set() {
        let mut doc = quill_core::text::from_plain_text("Dear");
        let mut plain = Out::default();
        document_props(&mut plain, &doc.props);
        doc.props.template = true;
        let mut marked = Out::default();
        document_props(&mut marked, &doc.props);
        assert_eq!(marked.0[..plain.0.len()], plain.0[..]);
        assert_eq!(&marked.0[plain.0.len()..], &[24, 1, 1]);
        assert!(read(&write(&doc, 0)).unwrap().props.template);
        doc.props.template = false;
        assert!(!read(&write(&doc, 0)).unwrap().props.template);
    }

    /// A tab's own fill character and the character a Decimal tab lines up on
    /// come back; a plain tab writes neither (1.16).
    #[test]
    fn tab_fill_text_and_alignment_character_come_back() {
        let mut doc = quill_core::text::from_plain_text("Total\t1,50");
        let plain = TabStop {
            pos: 720,
            ..Default::default()
        };
        let own = TabStop {
            pos: 2880,
            align: TabAlign::Decimal,
            leader: TabLeader::Char('>'),
            on: ',',
        };
        // A left tab that keeps a character from when it was an On tab.
        let left = TabStop {
            pos: 4320,
            on: ':',
            ..plain
        };
        doc.format_paras(quill_core::StoryId::Main, 0, 0, |p| {
            p.set_tab(plain);
            p.set_tab(own);
            p.set_tab(left);
        });
        let back = read(&write(&doc, 0)).unwrap();
        assert_eq!(back.main.paras[0].pap.tabs, vec![plain, own, left]);
        assert_eq!(own.leader.fill_char(), Some('>'));
        // A plain tab is as before: position, type and leader only.
        let mut written = Out::default();
        let mut p = ParaProps::default();
        p.set_tab(plain);
        pap(&mut written, &p);
        let mut tab = Out::default();
        tab.nest(9, |o| {
            o.int(1, 720);
            o.uint(2, 0);
            o.uint(3, 0);
        });
        let at = written.0.windows(tab.0.len()).position(|w| w == tab.0);
        assert!(at.is_some(), "{:?}", written.0);
    }

    /// The window comes back as it was saved, with a frame off to the left
    /// of the main screen and without one (full screen). A frame with a
    /// part missing or a size of nothing is dropped and the zoom kept.
    #[test]
    fn the_saved_window_comes_back() {
        let mut doc = quill_core::text::from_plain_text("Dear");
        assert_eq!(read(&write(&doc, 0)).unwrap().props.window, None);
        for window in [
            SavedWindow {
                frame: Some([-1200, 40, 900, 700]),
                zoom: 12550,
            },
            SavedWindow {
                frame: None,
                zoom: 15000,
            },
        ] {
            doc.props.window = Some(window);
            assert_eq!(read(&write(&doc, 0)).unwrap().props.window, Some(window));
        }
        let mut part = Out::default();
        part.int(1, 10);
        part.int(2, 20);
        part.uint(3, 900);
        part.uint(5, 9000);
        let mut empty = Out::default();
        for (tag, v) in [(1, 10), (2, 20)] {
            empty.int(tag, v);
        }
        empty.uint(3, 0);
        empty.uint(4, 700);
        empty.uint(5, 9000);
        for bad in [part, empty] {
            assert_eq!(
                read_window(&bad.0).ok(),
                Some(SavedWindow {
                    frame: None,
                    zoom: 9000
                })
            );
        }
    }
}
