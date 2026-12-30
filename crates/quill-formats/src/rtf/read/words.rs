//! Control words: what each one does to the reader, by group.

use super::{
    Charset, Dest, HeaderRead, InfoField, MAX_TABLE_ENTRIES, NoteRead, Pict, Reader, RevWords,
    SYMBOL_CHARSET, StdRow, rtf_character_mask,
};
use crate::report as notes;
use crate::xml::Element;
use quill_core::document::{FootnotePosition, SavedView};
use quill_core::limits::MAX_TABLE_LEVEL;
use quill_core::para::{Mark, Paragraph, chars};
use quill_core::props::{
    Align, BorderLine, BorderStyle, CharProps, LineSpacing, ParaProps, Rgb, TabAlign, TabLeader,
    TabStop, Underline,
};
use quill_core::{PageNumberFormat, SectionProps, SectionStart};

/// One group of control words: takes the word and its parameter and
/// returns whether the word was one of the group's.
type Words = fn(&mut Reader, &str, Option<i32>) -> bool;

/// Words that start or end a group's text: fields, notes, comments,
/// headers, revisions and the tables and destinations around the text.
/// Tried in this order, before the destination is checked for skipping.
const DESTINATIONS: [Words; 4] = [
    Reader::field_word,
    Reader::note_word,
    Reader::revision_word,
    Reader::destination_word,
];

/// Words that set the document's, section's, paragraph's or characters'
/// properties, or stand for text. No word is in two groups.
const PROPERTIES: [Words; 7] = [
    Reader::document_word,
    Reader::section_word,
    Reader::text_word,
    Reader::character_word,
    Reader::paragraph_word,
    Reader::frame_word,
    Reader::border_word,
];

impl Reader {
    /// A control word, with its parameter if it has one. The groups are
    /// tried in order and the first to take the word ends it, so a word a
    /// group takes only in some places goes on to the groups after it.
    pub(super) fn word(&mut self, w: &str, p: Option<i32>) {
        if self.row_word(w, p) || self.equation_word(w, p) {
            return;
        }
        let character_mask = rtf_character_mask(w);
        if self.st.dest == Dest::StyleSheet {
            self.character_mask |= character_mask;
        } else if self.st.chp.character_style != 0 {
            self.st.chp.direct_format |= character_mask;
        }
        // Destinations first.
        if DESTINATIONS.iter().any(|words| words(self, w, p)) {
            return;
        }
        if matches!(self.st.dest, Dest::Skip | Dest::Ignore) {
            return;
        }
        if self.list_word(w, p) {
            return;
        }
        let v = p.unwrap_or(0);
        match self.st.dest {
            Dest::Pict => return self.pict_word(w, v),
            Dest::ColorTable => {
                match w {
                    "red" => self.color.0 = v as u8,
                    "green" => self.color.1 = v as u8,
                    "blue" => self.color.2 = v as u8,
                    _ => {}
                }
                return;
            }
            Dest::FontTable | Dest::FontAlternate => return self.font_table_word(w, v),
            _ => {}
        }
        for words in PROPERTIES {
            if words(self, w, p) {
                return;
            }
        }
    }

    /// The words of a table row's definition, which count in any
    /// destination but an equation. Shading and border colors also go to
    /// the paragraph.
    fn row_word(&mut self, w: &str, p: Option<i32>) -> bool {
        let v = p.unwrap_or(0);
        let level = self.table_level();
        if w == "trowd" {
            self.std_rows[level] = StdRow::start();
            return true;
        }
        if matches!(w, "cbpat" | "clcbpat") {
            let color = (v > 0)
                .then(|| self.colors.get(v as usize).copied())
                .flatten();
            if w == "clcbpat" {
                self.std_rows[level].cell.shading_color = color;
            } else {
                self.st.shd_base = color;
                self.pap_mut().shading_color =
                    quill_core::props::shading_fill(self.st.shd_tenths, color);
            }
            return true;
        }
        if w == "brdrcf" {
            let color = self.colors.get(v as usize).copied().unwrap_or(Rgb::BLACK);
            self.std_rows[level].set_color(color);
            let side = self.st.border;
            let b = &mut self.pap_mut().borders;
            match side {
                Some(0) => b.top.color = color,
                Some(1) => b.bottom.color = color,
                Some(2) => b.left.color = color,
                Some(3) => b.right.color = color,
                Some(4) => b.between.color = color,
                Some(5) => {
                    for l in [&mut b.top, &mut b.bottom, &mut b.left, &mut b.right] {
                        l.color = color;
                    }
                }
                _ => {}
            }
            return true;
        }
        self.st.dest != Dest::Math && self.std_rows[level].word(w, v)
    }

    /// The start of an equation, and every word inside one but \\u and
    /// \\uc, which go on to be read as in text.
    fn equation_word(&mut self, w: &str, p: Option<i32>) -> bool {
        let v = p.unwrap_or(0);
        if self.st.dest == Dest::Math {
            // The font still says what character set bytes are in.
            if w == "f" {
                self.st.font = v;
            }
            // Unicode escapes still need their fallback skipped.
            if w == "u" {
                self.math_group = false;
                return false;
            }
            if w == "uc" {
                return false;
            }
            self.math_word(w, v);
            return true;
        }
        if w == "mmath" && matches!(self.st.dest, Dest::Text | Dest::Header(_)) {
            self.st.dest = Dest::Math;
            self.math_group = false;
            self.math.clear();
            let root = Element {
                name: "math".into(),
                ..Element::default()
            };
            self.math.push((self.stack.len(), root));
            return true;
        }
        false
    }

    /// Fields: their instructions and results, and the page number, date
    /// and time characters.
    fn field_word(&mut self, w: &str, _: Option<i32>) -> bool {
        match w {
            "field" if matches!(self.st.dest, Dest::Text | Dest::Header(_)) => {
                self.field_depth = Some(self.stack.len());
                self.field_instr.clear();
                self.field_locked = false;
            }
            "fldlock" if self.field_depth == Some(self.stack.len()) => self.field_locked = true,
            "fldinst" if matches!(self.st.dest, Dest::Text | Dest::Header(_)) => {
                self.field_instr.clear();
                self.st.dest = Dest::FieldInst;
            }
            // A page number, date or time becomes Quill's field and its
            // stored result is skipped; a button shows the text in its
            // instruction; any other field keeps its result, as does a
            // locked one.
            "fldrslt" if matches!(self.st.dest, Dest::Text | Dest::Header(_)) => {
                self.field_depth = None;
                let instr = std::mem::take(&mut self.field_instr);
                let known = crate::docx::read::known_field(&instr).filter(|_| !self.field_locked);
                match known {
                    Some(c) => {
                        let at = self.para.len();
                        self.para.insert(at, &c.to_string(), self.text_chp());
                        self.st.dest = Dest::Skip;
                    }
                    None if let Some(shown) = crate::docx::read::button_text(&instr) => {
                        let at = self.para.len();
                        self.para.insert(at, &shown, self.text_chp());
                        self.st.dest = Dest::Skip;
                        self.report.note(notes::FIELDS);
                    }
                    None if let Some(link) = crate::docx::read::hyperlink_field(&instr) => {
                        // The result's text is the link's; the group's end
                        // ends it.
                        self.st.chp.link = quill_core::link::intern(link);
                    }
                    None if instr
                        .trim_start()
                        .to_ascii_uppercase()
                        .starts_with("HYPERLINK") =>
                    {
                        self.report.note(notes::HYPERLINKS)
                    }
                    None if !instr.trim().is_empty() => self.report.note(notes::FIELDS),
                    None => {}
                }
            }
            "chpgn" | "chdate" | "chtime"
                if matches!(self.st.dest, Dest::Text | Dest::Header(_)) =>
            {
                let c = match w {
                    "chpgn" => chars::FIELD_PAGE,
                    "chdate" => chars::FIELD_DATE,
                    _ => chars::FIELD_TIME,
                };
                let at = self.para.len();
                self.para.insert(at, &c.to_string(), self.text_chp());
            }
            _ => return false,
        }
        true
    }

    /// Footnotes, comments and their marks, and headers and footers: each
    /// is read into its own paragraphs until its group ends.
    fn note_word(&mut self, w: &str, _: Option<i32>) -> bool {
        match w {
            "footnote" if self.note.is_none() && self.st.dest == Dest::Text => {
                let (id, custom) = match self.pending_ref.take() {
                    Some(id) => (id, false),
                    None => {
                        self.next_note += 1;
                        (self.next_note, true)
                    }
                };
                self.open_note(id, custom, false);
            }
            "atnid" => {
                self.atn_initials.clear();
                self.st.dest = Dest::AtnId;
            }
            "atnauthor" => {
                self.atn_author.clear();
                self.st.dest = Dest::AtnAuthor;
            }
            "quillatndate" => {
                self.atn_date.clear();
                self.st.dest = Dest::AtnDate;
            }
            "atndate" | "atnparent" => {
                self.tag.clear();
                self.st.dest = if w == "atndate" {
                    Dest::AtnDttm
                } else {
                    Dest::AtnReplyTo
                };
            }
            "atrfstart" | "atrfend" | "atnref" | "quillatnparent" => {
                self.tag.clear();
                self.st.dest = match w {
                    "atrfstart" => Dest::AtrfStart,
                    "atrfend" => Dest::AtrfEnd,
                    "atnref" => Dest::AtnRef,
                    _ => Dest::AtnParent,
                };
            }
            "quillatndone" => {
                self.atn_done = true;
                self.st.dest = Dest::Skip;
            }
            "header" | "headerr" | "footer" | "footerr" | "headerf" | "footerf" | "headerl"
            | "footerl"
                if self.header.is_none() && self.note.is_none() =>
            {
                let index = match w {
                    "header" | "headerr" => 0,
                    "footer" | "footerr" => 1,
                    "headerf" => 2,
                    "footerf" => 3,
                    "headerl" => 4,
                    _ => 5,
                };
                self.open_header(index);
            }
            "annotation" if self.note.is_none() && self.st.dest == Dest::Text => {
                let id = match self.pending_atn.take() {
                    Some(id) => id,
                    None => {
                        self.next_note += 1;
                        self.next_note
                    }
                };
                self.open_note(id, false, true);
            }
            "chatn" if self.st.dest == Dest::Text => self.annotation_start(),
            "chftn" if self.st.dest == Dest::Text => self.footnote_mark(),
            _ => return false,
        }
        true
    }

    /// Begin a footnote or annotation `note` with `id`, saving the
    /// paragraph and lists of the text it interrupts.
    fn open_note(&mut self, id: u32, custom: bool, annotation: bool) {
        let chp = self.st.chp;
        self.note = Some(NoteRead {
            id,
            depth: self.stack.len(),
            custom,
            annotation,
            para: std::mem::replace(&mut self.para, Paragraph::new(ParaProps::default(), chp)),
            paras: std::mem::take(&mut self.paras),
            pap: std::mem::take(&mut self.pap),
            list_text: self.lists.text_end.take(),
        });
    }

    /// Begin header or footer `index`, saving the paragraph and lists of
    /// the text it interrupts.
    fn open_header(&mut self, index: usize) {
        let chp = self.st.chp;
        self.header = Some(HeaderRead {
            index,
            depth: self.stack.len(),
            para: std::mem::replace(&mut self.para, Paragraph::new(ParaProps::default(), chp)),
            paras: std::mem::take(&mut self.paras),
            pap: std::mem::take(&mut self.pap),
            list_text: self.lists.text_end.take(),
        });
        self.st.dest = Dest::Header(index);
    }

    /// A `\chatn` annotation mark: in an annotation being read it marks
    /// that note, otherwise it starts the annotation and records its
    /// writer, date and reply.
    fn annotation_start(&mut self) {
        let id = match &self.note {
            Some(n) => n.id,
            None => {
                self.next_note += 1;
                let id = self.next_note;
                self.pending_atn = Some(id);
                self.doc.annotation_info.insert(
                    id,
                    quill_core::notes::AnnotationInfo {
                        initials: self.atn_initials.trim().to_string(),
                        author: self.atn_author.trim().to_string(),
                        date: self.atn_date.trim().to_string(),
                        done: std::mem::take(&mut self.atn_done),
                        ..Default::default()
                    },
                );
                if let Some(tag) = self.atn_parent.take() {
                    self.parents.push((id, tag));
                }
                self.atn_order.push(id);
                id
            }
        };
        let chp = CharProps {
            object: id,
            ..self.st.chp
        };
        let at = self.para.len();
        self.para.insert(at, &chars::ANNOTATION.to_string(), chp);
    }

    /// A `\chftn` footnote mark: in a footnote being read it marks that
    /// note, otherwise it starts the next footnote.
    fn footnote_mark(&mut self) {
        let id = match &self.note {
            Some(n) => n.id,
            None => {
                self.next_note += 1;
                self.pending_ref = Some(self.next_note);
                self.next_note
            }
        };
        let chp = CharProps {
            object: id,
            ..self.text_chp()
        };
        let at = self.para.len();
        self.para.insert(at, &chars::FOOTNOTE.to_string(), chp);
    }

    /// Tracked changes: who made them and when, and the table of authors.
    fn revision_word(&mut self, w: &str, p: Option<i32>) -> bool {
        let v = p.unwrap_or(0);
        let on = p.is_none_or(|v| v != 0);
        match w {
            "revised" | "deleted" | "revauth" | "revdttm" | "revauthdel" | "revdttmdel"
            | "crauth" | "crdate" => {
                let r = &mut self.st.rev;
                match w {
                    "revised" => r.revised = on,
                    "deleted" => r.deleted = on,
                    "revauth" => r.revauth = v,
                    "revdttm" => r.revdttm = v,
                    "revauthdel" => r.revauthdel = v,
                    "revdttmdel" => r.revdttmdel = v,
                    "crauth" => r.crauth = v,
                    _ => r.crdate = v,
                }
                self.update_rev();
            }
            "revtbl" => {
                self.rev_authors.clear();
                self.rev_author.clear();
                self.st.dest = Dest::RevTbl;
            }
            "oldcprops" => self.st.dest = Dest::OldProps,
            "revisions" => self.doc.props.track_changes = on,
            _ => return false,
        }
        true
    }

    /// The tables and other destinations: what follows is read as their
    /// contents, or skipped. A few words only note what is lost and go on.
    fn destination_word(&mut self, w: &str, p: Option<i32>) -> bool {
        let v = p.unwrap_or(0);
        match w {
            "fonttbl" => self.st.dest = Dest::FontTable,
            "colortbl" => self.st.dest = Dest::ColorTable,
            "stylesheet" => self.st.dest = Dest::StyleSheet,
            "info" => self.st.dest = Dest::Info(InfoField::None),
            "title" | "subject" | "author" | "keywords"
                if matches!(self.st.dest, Dest::Info(_)) =>
            {
                let f = match w {
                    "title" => InfoField::Title,
                    "subject" => InfoField::Subject,
                    "author" => InfoField::Author,
                    _ => InfoField::Keywords,
                };
                self.st.dest = Dest::Info(f);
            }
            "operator" | "comment" | "doccomm" | "creatim" | "revtim" | "printim" | "buptim"
            | "company" | "category" | "manager" | "hlinkbase" => {
                self.st.dest = Dest::Ignore;
            }
            "pict" => {
                self.pict = Pict {
                    fallback: self.st.dest == Dest::Skip,
                    ..Pict::default()
                };
                self.st.dest = Dest::Pict;
            }
            "quillpicdesc" if self.st.dest == Dest::Pict => self.st.dest = Dest::PicDesc,
            "quillpiccap" if self.st.dest == Dest::Pict => self.st.dest = Dest::PicCaption,
            "listtext" | "pntext" if matches!(self.st.dest, Dest::Text | Dest::Header(_)) => {
                self.st.list_text = true;
                self.lists.text_start = self.para.len();
            }
            "listtable" => self.st.dest = Dest::ListTable,
            "listoverridetable" => self.st.dest = Dest::ListOverrideTable,
            "object" => {
                self.report.note(notes::OBJECTS);
                self.st.dest = Dest::Skip;
            }
            "shp" | "do" => {
                self.report.note(notes::DRAWINGS);
                return false;
            }
            "shptxt" => {
                self.report.note(notes::TEXT_BOXES_LOST);
                return false;
            }
            "xe" | "tc" => {
                self.report.note(notes::INDEX_ENTRIES);
                self.st.dest = Dest::Skip;
            }
            "pgwsxn" | "pghsxn" => {
                let first = if w == "pgwsxn" {
                    &mut self.page_size.0
                } else {
                    &mut self.page_size.1
                };
                match *first {
                    None => *first = Some(v),
                    Some(size) if size != v => self.report.note(notes::PAGE_STYLES),
                    Some(_) => {}
                }
                return false;
            }
            "quillversion" => self.st.dest = Dest::Info(InfoField::Version),
            "quillrow" => {
                self.row_data.clear();
                self.st.dest = Dest::RowData;
            }
            "quilltbltitle" => self.st.dest = Dest::TableTitle,
            "quilltbldesc" => self.st.dest = Dest::TableDesc,
            "quillpad" => {
                self.pad_data.clear();
                self.st.dest = Dest::PadData;
            }
            // Not yet supported: kept out of the text rather than shown as
            // gibberish.
            "nonshppict" | "footnote" | "fldinst" | "annotation" | "bkmkstart" | "bkmkend"
            | "themedata" | "colorschememapping" | "latentstyles" | "datastore" | "rsidtbl"
            | "generator" | "pntext" | "pntxtb" | "pntxta" | "listtext" => {
                self.st.dest = Dest::Skip;
            }
            _ => return false,
        }
        true
    }

    /// A picture's format, size, scale and cropping.
    fn pict_word(&mut self, w: &str, v: i32) {
        let p = &mut self.pict;
        match w {
            "pngblip" => p.format = Some(quill_core::ImageFormat::Png),
            "jpegblip" => p.format = Some(quill_core::ImageFormat::Jpeg),
            "dibitmap" => p.dib = true,
            "picwgoal" => p.goal.0 = v,
            "pichgoal" => p.goal.1 = v,
            "picscalex" => p.scale.0 = v,
            "picscaley" => p.scale.1 = v,
            "piccropl" => p.crop[0] = v,
            "piccropt" => p.crop[1] = v,
            "piccropr" => p.crop[2] = v,
            "piccropb" => p.crop[3] = v,
            "quillcropl" => p.exact_crop[0] = Some(v),
            "quillcropt" => p.exact_crop[1] = Some(v),
            "quillcropr" => p.exact_crop[2] = Some(v),
            "quillcropb" => p.exact_crop[3] = Some(v),
            "quillsizew" => p.exact_size[0] = Some(v),
            "quillsizeh" => p.exact_size[1] = Some(v),
            _ => {}
        }
    }

    /// A font's number, character set and the escaped characters of its
    /// name.
    fn font_table_word(&mut self, w: &str, v: i32) {
        if w == "f" {
            self.font_num = v;
        } else if w == "falt" {
            self.st.dest = Dest::FontAlternate;
        } else if w == "u" {
            // A name's other characters, and its semicolons: only a
            // plain one ends it.
            let c = if v < 0 { (v + 65536) as u32 } else { v as u32 };
            if let Some(c) = char::from_u32(c) {
                match self.st.dest {
                    Dest::FontAlternate => self.font_alternate.push(c),
                    _ => self.font_name.push(c),
                }
            }
            self.skip = self.st.uc;
        } else if w == "uc" {
            self.st.uc = v.max(0) as usize;
        } else if w == "fcharset" {
            // The character set a font's bytes are in, as a code page.
            let page = match v {
                2 => SYMBOL_CHARSET,
                161 => 1253,
                162 => 1254,
                163 => 1258,
                177 => 1255,
                178 => 1256,
                186 => 1257,
                204 => 1251,
                222 => 874,
                238 => 1250,
                _ => 0,
            };
            if page != 0 && self.font_pages.len() < MAX_TABLE_ENTRIES {
                self.font_pages.insert(self.font_num, page);
            }
        }
    }

    /// The document's character set, default font, page and footnote
    /// settings.
    fn document_word(&mut self, w: &str, p: Option<i32>) -> bool {
        let v = p.unwrap_or(0);
        let on = p.is_none_or(|v| v != 0);
        match w {
            "mac" => self.charset = Charset::Mac,
            "ansi" | "pc" | "pca" => self.charset = Charset::Ansi,
            "ansicpg" => self.codepage = u16::try_from(v).unwrap_or(1252),
            "deff" => {
                self.default_font = v;
                self.st.font = v;
            }
            "paperw" => self.doc.props.page_width = v,
            "paperh" => self.doc.props.page_height = v,
            "margl" => self.doc.props.margin_left = v,
            "margr" => self.doc.props.margin_right = v,
            "margt" => {
                self.doc.props.margin_top = v.abs();
                self.doc.props.top_exact = v < 0;
            }
            "margb" => {
                self.doc.props.margin_bottom = v.abs();
                self.doc.props.bottom_exact = v < 0;
            }
            "gutter" => self.doc.props.gutter = v,
            "deftab" if v > 0 => self.doc.props.default_tab = v,
            "viewkind" => {
                self.doc.props.view = match v {
                    1 => Some(SavedView::PageLayout),
                    2 => Some(SavedView::Outline),
                    4 => Some(SavedView::Normal),
                    _ => None,
                }
            }
            "margmirror" => self.doc.props.mirror_margins = true,
            "facingp" => self.doc.props.even_odd_headers = on,
            // Footnote settings.
            "ftnbj" => self.doc.props.footnote_position = FootnotePosition::BottomOfPage,
            "ftntj" => self.doc.props.footnote_position = FootnotePosition::BeneathText,
            "endnotes" => self.doc.props.footnote_position = FootnotePosition::EndOfSection,
            "enddoc" => self.doc.props.footnote_position = FootnotePosition::EndOfDocument,
            "ftnstart" => self.doc.props.footnote_start = v.clamp(1, 32767) as u16,
            "ftnrstpg" => self.doc.props.footnote_restart_each_page = true,
            _ => return false,
        }
        true
    }

    /// Section settings, for the section they come before.
    fn section_word(&mut self, w: &str, p: Option<i32>) -> bool {
        let v = p.unwrap_or(0);
        match w {
            "sectd" => {
                self.sec = SectionProps {
                    start: SectionStart::NewPage,
                    headers: self.sec.headers.take(),
                    ..SectionProps::default()
                }
            }
            "sbknone" => self.sec.start = SectionStart::NoBreak,
            "sbkcol" => self.sec.start = SectionStart::NewColumn,
            "sbkpage" => self.sec.start = SectionStart::NewPage,
            "sbkeven" => self.sec.start = SectionStart::EvenPage,
            "sbkodd" => self.sec.start = SectionStart::OddPage,
            "cols" => self.sec.columns = v.clamp(1, 100) as u16,
            "colsx" => self.sec.column_spacing = v.max(0),
            "headery" => self.sec.header_from_top = v.max(0),
            "footery" => self.sec.footer_from_bottom = v.max(0),
            "titlepg" => self.sec.different_first_page = true,
            "pgnrestart" => self.sec.restart_page_numbers = true,
            "pgnstarts" => self.sec.page_number_start = v.clamp(1, 99_999) as u32,
            "pgndec" => self.sec.page_number_format = PageNumberFormat::Arabic,
            "pgnucrm" => self.sec.page_number_format = PageNumberFormat::UpperRoman,
            "pgnlcrm" => self.sec.page_number_format = PageNumberFormat::LowerRoman,
            "pgnucltr" => self.sec.page_number_format = PageNumberFormat::UpperLetter,
            "pgnlcltr" => self.sec.page_number_format = PageNumberFormat::LowerLetter,
            "pgnx" => {
                self.sec.margin_page_numbers = true;
                self.sec.page_number_from_right = v.max(0);
            }
            "pgny" => {
                self.sec.margin_page_numbers = true;
                self.sec.page_number_from_top = v.max(0);
            }
            "linemod" if v > 0 => {
                self.sec.line_count_by = v.min(100) as u16;
                if self.sec.line_numbers == quill_core::LineNumbering::Off {
                    self.sec.line_numbers = quill_core::LineNumbering::BySection;
                }
            }
            "linex" => self.sec.line_from_text = Some(v.max(0)),
            "lineppage" => self.sec.line_numbers = quill_core::LineNumbering::ByPage,
            "linerestart" => self.sec.line_numbers = quill_core::LineNumbering::BySection,
            "linecont" => self.sec.line_numbers = quill_core::LineNumbering::Continuous,
            "marglsxn" | "margrsxn" | "margtsxn" | "margbsxn" | "guttersxn" => {
                // A section's own margins start from the document's, and
                // ones that match them are not the section's own.
                let defaults = self.doc.props.margins();
                let m = self.sec.margins.get_or_insert(defaults);
                match w {
                    "marglsxn" => m.left = v,
                    "margrsxn" => m.right = v,
                    "margtsxn" => m.top = v,
                    "margbsxn" => m.bottom = v,
                    _ => m.gutter = v.max(0),
                }
                if *m == defaults {
                    self.sec.margins = None;
                }
            }
            _ => return false,
        }
        true
    }

    /// Text: \\u escapes, the ends of paragraphs, sections, cells and rows,
    /// and the characters words stand for.
    fn text_word(&mut self, w: &str, p: Option<i32>) -> bool {
        let v = p.unwrap_or(0);
        match w {
            "uc" => self.st.uc = v.max(0) as usize,
            "u" => {
                let c = if v < 0 { (v + 65536) as u32 } else { v as u32 };
                // An emoji or other character beyond U+FFFF comes as a pair.
                let c = match (self.high_surrogate.take(), c) {
                    (_, 0xD800..=0xDBFF) => {
                        self.high_surrogate = Some(c);
                        self.skip = self.st.uc;
                        return true;
                    }
                    (Some(high), 0xDC00..=0xDFFF) => {
                        0x10000 + ((high - 0xD800) << 10) + (c - 0xDC00)
                    }
                    (_, c) => c,
                };
                match char::from_u32(c) {
                    // An escaped semicolon is part of a style's name, not
                    // the end of it.
                    Some(c) if self.st.dest == Dest::StyleSheet => self.style_name.push(c),
                    Some(c) => self.ch(c),
                    None => {}
                }
                self.skip = self.st.uc;
            }
            "par" => {
                if matches!(self.st.dest, Dest::Text | Dest::Header(_)) {
                    self.end_paragraph(Mark::Paragraph)
                }
            }
            "sect" => {
                self.end_paragraph(Mark::SectionBreak);
                let first_section = self
                    .paras
                    .iter()
                    .filter(|p| p.mark == Mark::SectionBreak)
                    .count()
                    == 1;
                if let Some(headers) = &self.sec.headers {
                    self.previous_headers = Some(headers.clone());
                    if first_section {
                        self.doc.headers = (**headers).clone();
                    }
                }
                let props = SectionProps {
                    headers: self.sec.headers.take().filter(|_| !first_section),
                    ..self.sec.clone()
                };
                if let Some(p) = self.paras.last_mut() {
                    p.section = Some(Box::new(props));
                }
            }
            "cell" => self.end_paragraph(Mark::CellEnd),
            "row" => self.end_row(0),
            "nestcell" => {
                if self.pap.level() < 2 {
                    self.pap_mut().set_level(2);
                }
                self.end_paragraph(Mark::CellEnd);
            }
            "nestrow" => self.end_row(self.table_level().max(1)),
            // The row definition of a table inside a cell, which ends in
            // its `\nestrow`; and the copy for programs that cannot nest.
            "nesttableprops" => self.st.std_level = self.pap.level().clamp(2, MAX_TABLE_LEVEL),
            "nonesttables" => self.st.dest = Dest::Skip,
            "itap" => {
                let level = v.clamp(0, MAX_TABLE_LEVEL as i32) as u8;
                if level > 0 {
                    self.pap_mut().set_level(level);
                }
            }
            "line" => self.ch(chars::LINE_BREAK),
            "page" => self.ch(chars::PAGE_BREAK),
            "column" => self.ch(chars::COLUMN_BREAK),
            "tab" => self.ch(chars::TAB),
            "emdash" => self.ch('\u{2014}'),
            "endash" => self.ch('\u{2013}'),
            "bullet" => self.ch('•'),
            "lquote" => self.ch('‘'),
            "rquote" => self.ch('’'),
            "ldblquote" => self.ch('“'),
            "rdblquote" => self.ch('”'),
            "emspace" | "enspace" => self.ch(' '),
            _ => return false,
        }
        true
    }

    /// Character formatting and character styles.
    fn character_word(&mut self, w: &str, p: Option<i32>) -> bool {
        let v = p.unwrap_or(0);
        let on = p.is_none_or(|v| v != 0);
        match w {
            "plain" => {
                self.st.font = self.default_font;
                self.st.rev = RevWords::default();
                self.st.behind_text = [None; 2];
                // \plain resets formatting, not the link it is inside.
                self.st.chp = CharProps {
                    font: self.font(self.default_font),
                    size: 24,
                    link: self.st.chp.link,
                    ..Default::default()
                }
            }
            "f" => {
                self.st.chp.font = self.font(v);
                self.st.font = v;
            }
            "fs" => self.st.chp.size = v.clamp(2, 3200) as u16,
            "b" => self.st.chp.bold = on,
            "i" => self.st.chp.italic = on,
            "strike" | "striked" => self.st.chp.strike = on,
            "scaps" => self.st.chp.small_caps = on,
            "caps" => self.st.chp.all_caps = on,
            "v" => self.st.chp.hidden = on,
            "ul" => {
                self.st.chp.underline = if on {
                    Underline::Single
                } else {
                    Underline::None
                }
            }
            "ulw" => self.st.chp.underline = Underline::Word,
            "uldb" => self.st.chp.underline = Underline::Double,
            "uld" | "uldash" | "uldashd" => self.st.chp.underline = Underline::Dotted,
            "ulnone" => self.st.chp.underline = Underline::None,
            "cf" => self.st.chp.color = self.colors.get(v as usize).copied().unwrap_or(Rgb::BLACK),
            "highlight" | "chcbpat" => {
                let color = (v > 0)
                    .then(|| self.colors.get(v as usize).copied())
                    .flatten();
                self.st.behind_text[usize::from(w == "chcbpat")] = color;
                let [marker, shading] = self.st.behind_text;
                self.st.chp.highlight = marker.or(shading);
            }
            "up" => self.st.chp.position = if p.is_none() { 60 } else { v * 10 },
            "dn" => self.st.chp.position = -(if p.is_none() { 60 } else { v * 10 }),
            "super" => self.st.chp.script = quill_core::Script::Super,
            "sub" => self.st.chp.script = quill_core::Script::Sub,
            "nosupersub" => self.st.chp.script = quill_core::Script::None,
            "expndtw" => self.st.chp.spacing = v,
            "expnd" => self.st.chp.spacing = v * 5,
            "quillchardirect" => {
                self.st.chp.direct_format =
                    (v as u16) & quill_core::character_styles::CharacterFormat::ALL
            }
            "cs" if self.st.dest == Dest::StyleSheet => {
                self.style_character = true;
                self.style_num = v;
            }
            "cs" => {
                if let Some(id) = self.character_ids.get(&v).copied() {
                    let format = self.resolve_character(v);
                    self.doc.styles.characters[id as usize - 1].format = format;
                    let base = self.doc.styles.get(self.pap.style).chp;
                    // The named style is a fresh layer over this paragraph.
                    let metadata = self.st.chp;
                    self.st.chp = format.resolved(base);
                    self.st.chp.object = metadata.object;
                    self.st.chp.link = metadata.link;
                    self.st.chp.comment = metadata.comment;
                    self.st.chp.rev = metadata.rev;
                    self.st.chp.character_style = id;
                } else {
                    self.st.chp.character_style = 0;
                    self.st.chp.direct_format = 0;
                }
            }
            _ => return false,
        }
        true
    }

    /// Paragraph formatting, paragraph styles and tab stops.
    fn paragraph_word(&mut self, w: &str, p: Option<i32>) -> bool {
        let v = p.unwrap_or(0);
        match w {
            // The `\\listtext` group before (or at the start of) a list
            // paragraph resets nothing of the paragraph's: LibreOffice
            // writes it after the paragraph's own.
            "pard" | "s" if self.st.list_text => {}
            "ls" => {
                let level = self.pap_mut().list.map_or(0, |r| r.level);
                self.pap_mut().list = (v > 0).then_some(quill_core::numbering::ListRef {
                    list: v as u32,
                    level,
                });
            }
            "ilvl" => {
                let list = self.pap_mut().list.map_or(0, |r| r.list);
                self.pap_mut().list = Some(quill_core::numbering::ListRef {
                    list,
                    level: v.clamp(0, 8) as u8,
                });
            }
            "pard" => {
                // Word omits properties inherited from Normal, including
                // the space after a paragraph in a table cell.
                let normal = self.styles.get(&0).copied();
                *self.pap_mut() = normal
                    .map_or_else(ParaProps::default, |id| self.doc.styles.get(id).pap.clone());
                self.st.tab_align = TabAlign::Left;
                self.st.tab_leader = TabLeader::None;
                self.st.shd_tenths = 0;
                self.st.shd_base = None;
            }
            "s" => {
                if self.st.dest == Dest::StyleSheet {
                    self.style_num = v;
                } else {
                    let level = self.pap.level();
                    let id = self.styles.get(&v).copied().unwrap_or(0);
                    self.pap = self.doc.styles.get(id).pap.clone();
                    self.pap.style = id;
                    self.pap.set_level(level);
                }
            }
            "sbasedon" => self.style_based = Some(v),
            "snext" => self.style_next = Some(v),
            "intbl" => self.pap_mut().in_table = true,
            "ql" => self.pap_mut().align = Align::Left,
            "qc" => self.pap_mut().align = Align::Center,
            "qr" => self.pap_mut().align = Align::Right,
            "qj" => self.pap_mut().align = Align::Justify,
            "li" => self.pap_mut().left = v,
            "ri" => self.pap_mut().right = v,
            "fi" => self.pap_mut().first = v,
            // Under automatic spacing (\sbauto1, \saauto1, in either order)
            // the stored value is ignored, as Word does.
            "sb" if !self.pap_mut().before_is_auto => self.pap_mut().before = v,
            "sa" if !self.pap_mut().after_is_auto => self.pap_mut().after = v,
            "sbauto" => self.pap_mut().set_auto_before(v != 0),
            "saauto" => self.pap_mut().set_auto_after(v != 0),
            "sl" => {
                self.pap_mut().line = match v {
                    0 => LineSpacing::Auto,
                    v if v < 0 => LineSpacing::Exactly(-v),
                    v => LineSpacing::AtLeast(v),
                }
            }
            "slmult" => {
                if v == 1
                    && let LineSpacing::AtLeast(t) = self.pap_mut().line
                {
                    self.pap_mut().line = if t == 240 {
                        LineSpacing::Auto
                    } else {
                        LineSpacing::Multiple(t as u16)
                    };
                }
            }
            "keepn" => self.pap_mut().keep_with_next = true,
            // Quill's own words for a flag its style turns on and the
            // paragraph turns off.
            "quillnokeepn" => self.pap_mut().keep_with_next = false,
            "quillnokeep" => self.pap_mut().keep_together = false,
            "quillnopagebb" => self.pap_mut().page_break_before = false,
            "quillnonoline" => self.pap_mut().suppress_line_numbers = false,
            "quillnocontextualspace" => self.pap_mut().contextual_spacing = false,
            "contextualspace" => self.pap_mut().contextual_spacing = true,
            "keep" => self.pap_mut().keep_together = true,
            "widctlpar" => self.pap_mut().widow_control = true,
            "nowidctlpar" => self.pap_mut().widow_control = false,
            "pagebb" => self.pap_mut().page_break_before = true,
            "noline" => self.pap_mut().suppress_line_numbers = true,
            "tqc" => self.st.tab_align = TabAlign::Center,
            "tqr" => self.st.tab_align = TabAlign::Right,
            "tqdec" => self.st.tab_align = TabAlign::Decimal,
            "tldot" | "tlmdot" => self.st.tab_leader = TabLeader::Dots,
            "tlhyph" => self.st.tab_leader = TabLeader::Dashes,
            "tlul" | "tlth" => self.st.tab_leader = TabLeader::Underline,
            "tx" | "tb" => {
                let align = if w == "tb" {
                    TabAlign::Bar
                } else {
                    self.st.tab_align
                };
                let leader = self.st.tab_leader;
                self.pap_mut().set_tab(TabStop {
                    pos: v,
                    align,
                    leader,
                    ..Default::default()
                });
                self.st.tab_align = TabAlign::Left;
                self.st.tab_leader = TabLeader::None;
            }
            _ => return false,
        }
        true
    }

    /// A paragraph's frame: its width, where it is placed and from what,
    /// and drop caps.
    fn frame_word(&mut self, w: &str, p: Option<i32>) -> bool {
        use quill_core::{FrameH, FrameRel, FrameV};
        if !matches!(
            w,
            "absw"
                | "phcol"
                | "phmrg"
                | "phpg"
                | "posx"
                | "posxl"
                | "posxc"
                | "posxr"
                | "posxi"
                | "posxo"
                | "pvmrg"
                | "pvpg"
                | "pvpara"
                | "posy"
                | "posyil"
                | "posyt"
                | "posyc"
                | "posyb"
                | "dxfrtext"
                | "dropcapli"
                | "dropcapt"
                | "quilloverlay"
                | "quillavoidbody"
        ) {
            return false;
        }
        let v = p.unwrap_or(0);
        let f = self.pap_mut().frame.get_or_insert_with(Default::default);
        match w {
            "absw" => f.width = (v > 0).then_some(v),
            "phcol" => f.h_rel = FrameRel::Column,
            "phmrg" => f.h_rel = FrameRel::Margin,
            "phpg" => f.h_rel = FrameRel::Page,
            "posx" => f.h = FrameH::At(v),
            "posxl" => f.h = FrameH::Left,
            "posxc" => f.h = FrameH::Center,
            "posxr" => f.h = FrameH::Right,
            "posxi" => f.h = FrameH::Inside,
            "posxo" => f.h = FrameH::Outside,
            "pvmrg" => f.v_rel = FrameRel::Margin,
            "pvpara" => f.v_rel = FrameRel::Column,
            "pvpg" => f.v_rel = FrameRel::Page,
            "posy" => f.v = FrameV::At(v),
            "posyil" => f.v = FrameV::InLine,
            "posyt" => f.v = FrameV::Top,
            "posyc" => f.v = FrameV::Center,
            "posyb" => f.v = FrameV::Bottom,
            "dxfrtext" => f.from_text = v.max(0),
            "dropcapli" => f.drop_lines = v.clamp(1, 10) as u8,
            "dropcapt" => f.in_margin = v == 2,
            // Quill's own words, which RTF has none for.
            "quilloverlay" => f.overlay = true,
            _ => f.avoid_body = true,
        }
        true
    }

    /// Paragraph borders and shading. The border's color is read with the
    /// row's, in `row_word`.
    fn border_word(&mut self, w: &str, p: Option<i32>) -> bool {
        let v = p.unwrap_or(0);
        match w {
            "brdrt" => self.st.border = Some(0),
            "brdrb" => self.st.border = Some(1),
            "brdrl" => self.st.border = Some(2),
            "brdrr" => self.st.border = Some(3),
            "brdrbtw" => self.st.border = Some(4),
            "box" => self.st.border = Some(5),
            "brdrsh" => self.pap_mut().borders.shadow = true,
            _ if matches!(
                w,
                "brdrs"
                    | "brdrth"
                    | "brdrdb"
                    | "brdrdot"
                    | "brdrhair"
                    | "brdrdash"
                    | "brdrw"
                    | "brsp"
            ) || super::super::thin_thick_style(w).is_some() =>
            {
                let style = match w {
                    "brdrs" => Some(BorderStyle::Single),
                    "brdrth" => Some(BorderStyle::Thick),
                    "brdrdb" => Some(BorderStyle::Double),
                    "brdrdot" => Some(BorderStyle::Dotted),
                    "brdrdash" => Some(BorderStyle::Dashed),
                    "brdrhair" => Some(BorderStyle::Hairline),
                    _ => super::super::thin_thick_style(w),
                };
                let side = self.st.border;
                let b = &mut self.pap_mut().borders;
                let lines: Vec<&mut BorderLine> = match side {
                    Some(0) => vec![&mut b.top],
                    Some(1) => vec![&mut b.bottom],
                    Some(2) => vec![&mut b.left],
                    Some(3) => vec![&mut b.right],
                    Some(4) => vec![&mut b.between],
                    Some(5) => vec![&mut b.top, &mut b.bottom, &mut b.left, &mut b.right],
                    _ => vec![],
                };
                for l in lines {
                    if let Some(s) = style {
                        l.style = s;
                    }
                    if w == "brsp" {
                        l.space = v;
                    }
                    if w == "brdrw" && l.style != BorderStyle::None {
                        l.set_width((f64::from(v) * 0.4).round() as i32);
                    }
                }
            }
            // In hundredths of a percent: black over the fill color.
            "shading" => {
                self.st.shd_tenths = (v / 10).clamp(0, 1000) as u16;
                let (tenths, base) = (self.st.shd_tenths, self.st.shd_base);
                self.pap_mut().shading_color = quill_core::props::shading_fill(tenths, base);
            }
            _ => return false,
        }
        true
    }
}
