//! Reading Rich Text Format: what the original and its successors write,
//! including `\mac` files in the Mac Roman character set.

use crate::docx::read::empty_level;
use crate::report::{self as notes, ImportReport};
use crate::xml::{Element, Node};
use quill_core::character_styles::CharacterFormat;
use quill_core::limits::MAX_TABLE_LEVEL;
use quill_core::para::{Mark, Paragraph, chars};
use quill_core::props::{
    Align, BorderLine, BorderStyle, Borders, CellProps, CharProps, ParaProps, Rgb, RowHeight,
    RowProps, StyleId, TabAlign, TabLeader, TableFloat,
};
use quill_core::{Document, SectionProps, Story};
use std::collections::HashMap;
use std::sync::Arc;

mod words;

/// \\fcharset2: a symbol font such as Wingdings. Not a code page;
/// its bytes are kept as they are.
const SYMBOL_CHARSET: u16 = 2;
const MAX_GROUP_DEPTH: usize = 256;
const MAX_CONTROL_WORD: usize = 64;
const MAX_PARAMETER_ABS: i32 = 10_000_000;
// Room for the largest document Quill holds (quill_core::limits); a little
// over it, so such a file gets the size message rather than this one.
const MAX_STORED_TEXT: usize = quill_core::limits::MAX_CHARACTERS * 4 + (16 << 20);
const MAX_PICTURE_BYTES: usize = 128 << 20;
const MAX_PARAGRAPHS: usize = quill_core::limits::MAX_PARAGRAPHS + 10_000;
const MAX_TABLE_ENTRIES: usize = 65_536;
const MAX_PICTURES: usize = 4_096;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Dest {
    Text,
    Header(usize),
    Skip,
    FontTable,
    /// `\\falt`: the font to show a font of the table in where it is missing.
    FontAlternate,
    ColorTable,
    StyleSheet,
    Info(InfoField),
    Ignore,
    /// A `\pict` group: hex digits of a picture.
    Pict,
    /// Quill's `\quillpicdesc` and `\quillpiccap`: a picture's description
    /// and caption, as text inside its `\pict` group.
    PicDesc,
    PicCaption,
    /// Quill's `\quilltbltitle` and `\quilltbldesc`: a table's alternative
    /// text, in its first row's definition.
    TableTitle,
    TableDesc,
    /// An annotation's writer: initials and name.
    AtnId,
    AtnAuthor,
    AtnDate,
    /// `\\atndate`: Word's packed date of the annotation being read.
    AtnDttm,
    /// `\\atnparent`: Word's reply link, a count of annotations back.
    AtnReplyTo,
    RowData,
    /// Quill's `\\quillpad`: a row's cell padding and the room round its table.
    PadData,
    /// A field's instruction, such as "PAGE".
    FieldInst,
    /// A `\\mmath` equation: OMML spelled as control words.
    Math,
    /// `\\revtbl`: the authors of tracked changes, by number.
    RevTbl,
    /// `\\oldcprops`: a format change's earlier format.
    OldProps,
    /// A comment's tag: where its text starts (`\\atrfstart`) and ends
    /// (`\\atrfend`), the tag of the annotation itself (`\\atnref`), and
    /// the one it replies to (Quill's `\\quillatnparent`).
    AtrfStart,
    AtrfEnd,
    AtnRef,
    AtnParent,
    /// `\\listtable` and its lists, their levels and a level's text.
    ListTable,
    List,
    ListLevel,
    LevelText,
    /// `\\listoverridetable`: the lists paragraphs name with `\\ls`, and
    /// the levels each starts again (`\\lfolevel`).
    ListOverrideTable,
    ListOverride,
    LfoLevel,
}

/// The tracked change the text being read belongs to, from `\\revised`,
/// `\\deleted`, `\\crauth` and the rest: authors as numbers in the
/// revision table, dates in RTF's packed form.
#[derive(Clone, Copy, Default)]
struct RevWords {
    revised: bool,
    revauth: i32,
    revdttm: i32,
    deleted: bool,
    revauthdel: i32,
    revdttmdel: i32,
    crauth: i32,
    crdate: i32,
    /// The format before a format change, from `\\oldcprops`.
    old: Option<CharProps>,
}

/// A picture being read from a `\pict` group.
#[derive(Default)]
struct Pict {
    bytes: Vec<u8>,
    half: Option<u8>,
    format: Option<quill_core::ImageFormat>,
    goal: (i32, i32),
    scale: (i32, i32),
    /// Inside a group Quill skips, such as `\\nonshppict`: a fallback copy.
    fallback: bool,
    /// A bitmap without its file header (`\\dibitmap`).
    dib: bool,
    /// Left, top, right, bottom in twips.
    crop: [i32; 4],
    /// Quill's exact values accompany RTF's rounded interoperability values.
    exact_crop: [Option<i32>; 4],
    exact_size: [Option<i32>; 2],
    description: String,
    caption: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum InfoField {
    None,
    Title,
    Subject,
    Author,
    Keywords,
    Version,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Charset {
    Ansi,
    Mac,
}

/// Group state saved and restored with braces.
#[derive(Clone)]
struct State {
    dest: Dest,
    /// Inside `\nesttableprops`: how deep the table being defined is.
    std_level: u8,
    chp: CharProps,
    /// The RTF number of the font in use, for its character set.
    font: i32,
    /// Characters of fallback text to skip after `\u`.
    uc: usize,
    /// A tab stop being built: leader and alignment come before `\tx`.
    tab_align: TabAlign,
    tab_leader: TabLeader,
    /// `\shading` of the paragraph, in tenths of a percent, and the
    /// `\cbpat` color it goes over. Together they make its flat fill.
    shd_tenths: u16,
    shd_base: Option<Rgb>,
    /// The colors of `\highlight` and `\chcbpat`. The first covers the other.
    behind_text: [Option<Rgb>; 2],
    /// Which border `\brdr...` words apply to.
    border: Option<u8>,
    /// The tracked change the text is part of.
    rev: RevWords,
    /// A list paragraph's number or bullet (`\listtext`).
    list_text: bool,
}

struct Reader {
    doc: Document,
    /// The settings of the section being read.
    sec: SectionProps,
    stack: Vec<State>,
    st: State,
    pap: ParaProps,
    para: Paragraph,
    paras: Vec<Paragraph>,
    charset: Charset,
    fonts: HashMap<i32, u16>,
    font_name: String,
    font_alternate: String,
    font_num: i32,
    /// Each font's code page, from its \\fcharset, or SYMBOL_CHARSET.
    font_pages: HashMap<i32, u16>,
    /// The document's code page, from \\ansicpg (Windows Latin unless
    /// it says otherwise).
    codepage: u16,
    colors: Vec<Rgb>,
    color: (u8, u8, u8),
    /// Style being defined in the style sheet.
    style_num: i32,
    style_character: bool,
    character_mask: u16,
    character_ids: HashMap<i32, u16>,
    /// Names of the character styles defined so far.
    character_names: quill_core::character_styles::CharacterNames,
    character_raw: HashMap<i32, (Option<i32>, quill_core::character_styles::CharacterFormat)>,
    style_based: Option<i32>,
    style_next: Option<i32>,
    style_name: String,
    style_pap: ParaProps,
    /// RTF style number -> our style id.
    styles: HashMap<i32, StyleId>,
    pending_style: Vec<(StyleId, Option<i32>, Option<i32>)>,
    skip: usize,
    default_font: i32,
    pict: Pict,
    /// A `\\footnote` group being read, and the text it interrupted.
    note: Option<NoteRead>,
    /// A `\\chftn` in the text, waiting for its `\\footnote` group.
    pending_ref: Option<u32>,
    /// The notes read so far, by id.
    notes: HashMap<u32, Vec<Paragraph>>,
    next_note: u32,
    /// Annotations: the writer named before the next `\chatn`, the mark
    /// waiting for its `\annotation` group, and those read so far.
    atn_initials: String,
    atn_author: String,
    atn_date: String,
    /// The revision table's authors, and the one being read.
    rev_authors: Vec<String>,
    rev_author: String,
    /// A `\\oldcprops` group's format, for the group around it.
    old_props: Option<CharProps>,
    /// The comment tag being read, and what the tags mean: provisional
    /// numbers for ranges (see `crate::comments`), the comments whose text
    /// is being read (last is innermost), annotations by tag, and replies'
    /// parents' tags.
    tag: String,
    range_tags: HashMap<String, u32>,
    open_comments: Vec<u32>,
    atn_tags: HashMap<String, u32>,
    atn_parent: Option<String>,
    atn_done: bool,
    parents: Vec<(u32, String)>,
    /// The annotations in the order their marks were read, for Word's
    /// `\\atnparent`, which counts back from the reply.
    atn_order: Vec<u32>,
    /// Tracked changes' authors and dates seen, to bound the revision
    /// table (see `stamp`).
    stamps: std::collections::HashSet<quill_core::revision::Stamp>,
    pending_atn: Option<u32>,
    annotations: HashMap<u32, Vec<Paragraph>>,
    row_data: String,
    pad_data: String,
    /// The alternative text group being read.
    alt_data: String,
    /// Quill's own exact row records, by table depth less one: a nested
    /// table's comes while its outer row's is still waiting.
    pending_rows: Vec<Option<RowProps>>,
    /// The row definition in RTF's own words (`\trowd` to the last
    /// `\cellx`), for rows another program wrote.
    std_rows: Vec<StdRow>,
    /// A header/footer destination being read, and the body text it
    /// interrupted.
    header: Option<HeaderRead>,
    /// The last set of headers and footers, used for variants a section omits.
    previous_headers: Option<Arc<Vec<Story>>>,
    /// Work and allocations derived from the input are bounded even when
    /// `read` is called directly rather than through the file-size gate.
    stored_text: usize,
    paragraphs: usize,
    pictures: usize,
    error: Option<&'static str>,
    report: ImportReport,
    /// Group holding the field instruction until its result or closing brace.
    field_depth: Option<usize>,
    /// The instruction of the field being read.
    field_instr: String,
    /// The field being read is locked (\\fldlock): Word doesn't update it.
    field_locked: bool,
    /// The first half of a character beyond U+FFFF, which RTF writes as
    /// two \\u codes, waiting for its second half.
    high_surrogate: Option<u32>,
    /// The equation being read, as OMML elements: each with the group
    /// depth that opened it. The first is the `\\mmath` group.
    math: Vec<(usize, Element)>,
    /// A group just opened in an equation; its first control word names
    /// the element it is.
    math_group: bool,
    /// The first section's page size, to notice sections with another.
    page_size: (Option<i32>, Option<i32>),
    lists: RtfLists,
}

/// Lists as RTF defines them, read into Quill's (`quill_core::numbering`).
/// `\\listtable` holds the definitions, by `\\listid`; each entry of
/// `\\listoverridetable` is a list on one of them, which paragraphs name
/// with `\\ls`. Each group is finished at the depth it opened at.
#[derive(Default)]
struct RtfLists {
    /// `\\listid` -> index into the document's definitions.
    definitions: HashMap<i32, u32>,
    /// `\\ls` -> the document's list id.
    lists: HashMap<i32, u32>,
    def: Option<quill_core::numbering::ListDefinition>,
    def_id: i32,
    def_depth: usize,
    level: Option<quill_core::numbering::ListLevel>,
    level_index: usize,
    level_depth: usize,
    /// Which character words the level used, for its number's format.
    level_mask: u16,
    level_text: String,
    text_depth: usize,
    /// `\\jclisttab`: the `\\tx` after it is the level's tab.
    list_tab: bool,
    override_list: i32,
    override_ls: i32,
    override_depth: usize,
    overrides: Vec<quill_core::numbering::LevelOverride>,
    lfo: Option<quill_core::numbering::LevelOverride>,
    lfo_index: u8,
    lfo_depth: usize,
    /// `\\listoverridestartat`: the `\\levelstartat` after it is a new start.
    lfo_start: bool,
    /// Where the paragraph's `\\listtext` began and ended: the number Word
    /// writes as text for programs without lists, taken out again when
    /// the paragraph is in a list Quill keeps.
    text_start: usize,
    text_end: Option<(usize, usize)>,
}

/// What a `\\footnote` group put aside while its note is read.
struct NoteRead {
    id: u32,
    depth: usize,
    /// No `\\chftn` came before it: the note has a mark of its own.
    custom: bool,
    /// An annotation rather than a footnote.
    annotation: bool,
    para: Paragraph,
    paras: Vec<Paragraph>,
    pap: ParaProps,
    /// The `\\listtext` range of the paragraph the group interrupted.
    list_text: Option<(usize, usize)>,
}

struct HeaderRead {
    index: usize,
    depth: usize,
    para: Paragraph,
    paras: Vec<Paragraph>,
    pap: ParaProps,
    /// The `\\listtext` range of the paragraph the group interrupted.
    list_text: Option<(usize, usize)>,
}

pub fn read(data: &[u8]) -> Result<Document, String> {
    read_into(data, &mut ImportReport::default())
}

fn read_into(data: &[u8], report: &mut ImportReport) -> Result<Document, String> {
    if !data.starts_with(b"{\\rtf") {
        return Err("not an RTF file".into());
    }
    let doc = Document::for_import();
    let normal = doc.styles.get(0).clone();
    let character_names = quill_core::character_styles::CharacterNames::of(&doc.styles);
    let mut r = Reader {
        sec: SectionProps::default(),
        note: None,
        pending_ref: None,
        notes: HashMap::new(),
        next_note: 0,
        atn_initials: String::new(),
        atn_author: String::new(),
        atn_date: String::new(),
        rev_authors: Vec::new(),
        rev_author: String::new(),
        old_props: None,
        tag: String::new(),
        range_tags: HashMap::new(),
        open_comments: Vec::new(),
        atn_tags: HashMap::new(),
        atn_parent: None,
        atn_done: false,
        parents: Vec::new(),
        atn_order: Vec::new(),
        stamps: Default::default(),
        pending_atn: None,
        annotations: HashMap::new(),
        row_data: String::new(),
        pad_data: String::new(),
        alt_data: String::new(),
        pending_rows: vec![None; MAX_TABLE_LEVEL as usize],
        std_rows: (0..MAX_TABLE_LEVEL).map(|_| StdRow::default()).collect(),
        header: None,
        previous_headers: None,
        stored_text: 0,
        paragraphs: 0,
        pictures: 0,
        error: None,
        report: ImportReport::default(),
        field_depth: None,
        field_instr: String::new(),
        field_locked: false,
        high_surrogate: None,
        math: Vec::new(),
        math_group: false,
        page_size: (None, None),
        lists: RtfLists::default(),
        st: State {
            std_level: 0,
            dest: Dest::Text,
            font: 0,
            chp: CharProps {
                font: 0,
                size: 24,
                ..Default::default()
            },
            uc: 1,
            tab_align: TabAlign::Left,
            tab_leader: TabLeader::None,
            shd_tenths: 0,
            shd_base: None,
            behind_text: [None; 2],
            border: None,
            rev: RevWords::default(),
            list_text: false,
        },
        stack: Vec::new(),
        pap: ParaProps::default(),
        para: Paragraph::new(normal.pap.clone(), normal.chp),
        paras: Vec::new(),
        charset: Charset::Ansi,
        fonts: HashMap::new(),
        font_name: String::new(),
        font_alternate: String::new(),
        font_num: 0,
        font_pages: HashMap::new(),
        codepage: 1252,
        colors: Vec::new(),
        color: (0, 0, 0),
        style_num: 0,
        style_character: false,
        character_mask: 0,
        character_ids: HashMap::new(),
        character_names,
        character_raw: HashMap::new(),
        style_based: None,
        style_next: None,
        style_name: String::new(),
        style_pap: ParaProps::default(),
        styles: HashMap::new(),
        pending_style: Vec::new(),
        skip: 0,
        default_font: 0,
        pict: Pict::default(),
        doc,
    };
    if data.len() as u64 > crate::MAX_FILE_BYTES {
        return Err("The RTF file is too large.".into());
    }
    r.run(data);
    r.finish(report)
}

/// Like `read`, with what could not be kept exactly.
pub fn read_reported(data: &[u8]) -> Result<(Document, ImportReport), String> {
    let mut report = ImportReport::default();
    let doc = read_into(data, &mut report)?;
    Ok((doc, report))
}

/// A control word's numeric parameter. Word writes revision, list and
/// template ids as full 32-bit numbers, so ids keep theirs; everything else
/// is a measurement or count, kept within a range that cannot overflow.
fn parameter(word: &str, digits: &[u8]) -> Option<i32> {
    let text = std::str::from_utf8(digits).ok()?;
    let (negative, number) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    if number.is_empty() {
        return None;
    }
    // Saturate rather than fail on a number too long for any integer.
    let magnitude = number
        .bytes()
        .try_fold(0i64, |n, b| {
            n.checked_mul(10)?.checked_add((b - b'0') as i64)
        })
        .unwrap_or(i64::MAX);
    let value = if negative { -magnitude } else { magnitude };
    // Tracked changes' packed dates use all 32 bits; writers differ on
    // whether they are signed.
    if matches!(word, "revdttm" | "revdttmdel" | "crdate") {
        return Some(if (0..=u32::MAX as i64).contains(&value) {
            value as u32 as i32
        } else {
            value.clamp(i32::MIN as i64, i32::MAX as i64) as i32
        });
    }
    let id = word.ends_with("id")
        || word.contains("rsid")
        || matches!(
            word,
            "vern" | "version" | "edmins" | "nofpages" | "nofwords" | "nofchars" | "nofcharsws"
        );
    let limit = if id {
        i32::MAX as i64
    } else {
        MAX_PARAMETER_ABS as i64
    };
    Some(value.clamp(-limit, limit) as i32)
}

/// The RTF parser's position in the data and its pending group state.
struct Run<'r, 'd> {
    r: &'r mut Reader,
    d: &'d [u8],
    i: usize,
    /// Whether the next group is a `{\*...}` destination we may skip.
    starred: bool,
    group_start: bool,
    root_closed: bool,
    /// Stop reading: a backslash cut off at the end of the data.
    stop: bool,
}

impl Run<'_, '_> {
    /// Read one byte's worth of the file.
    fn step(&mut self) {
        let c = self.d[self.i];
        match c {
            b'{' => self.open_group(),
            b'}' => self.close_byte(),
            b'\\' => self.backslash(),
            b'\r' | b'\n' => self.i += 1,
            _ => self.plain_text(),
        }
    }

    /// Open a group: save the state, and begin a style if in the sheet.
    fn open_group(&mut self) {
        if self.r.stack.len() >= MAX_GROUP_DEPTH {
            self.r.error = Some("The RTF file is nested too deeply.");
            return;
        }
        self.r.stack.push(self.r.st.clone());
        self.r.math_group = self.r.st.dest == Dest::Math;
        self.group_start = true;
        self.starred = false;
        if self.r.st.dest == Dest::StyleSheet {
            self.r.begin_style();
        }
        self.i += 1;
    }

    /// Close a group; an unmatched brace is an error.
    fn close_byte(&mut self) {
        if self.r.stack.is_empty() {
            self.r.error = Some("The RTF file has an unmatched closing brace.");
            return;
        }
        self.r.close_group();
        self.i += 1;
        self.root_closed = self.r.stack.is_empty();
    }

    /// A backslash: a control word with its parameter, or a control symbol.
    fn backslash(&mut self) {
        self.i += 1;
        // A file cut off after a backslash keeps what came before.
        let Some(&n) = self.d.get(self.i) else {
            self.stop = true;
            return;
        };
        if n.is_ascii_alphabetic() {
            self.control_word();
        } else {
            self.control_symbol(n);
        }
    }

    /// A control word with its optional numeric parameter (`\word123`).
    fn control_word(&mut self) {
        let d = self.d;
        let start = self.i;
        while self.i < d.len() && d[self.i].is_ascii_alphabetic() {
            self.i += 1;
        }
        if self.i - start > MAX_CONTROL_WORD {
            self.r.error = Some("The RTF file has an overlong control word.");
            return;
        }
        let word = std::str::from_utf8(&d[start..self.i]).unwrap_or("");
        let mut param: Option<i32> = None;
        let ns = self.i;
        if self.i < d.len() && (d[self.i] == b'-' || d[self.i].is_ascii_digit()) {
            self.i += 1;
            while self.i < d.len() && d[self.i].is_ascii_digit() {
                self.i += 1;
            }
            param = parameter(word, &d[ns..self.i]);
            if word == "bin" && param.is_none_or(|v| v.unsigned_abs() > MAX_PICTURE_BYTES as u32) {
                self.r.error = Some("The RTF file has an invalid numeric parameter.");
                return;
            }
        }
        if self.i < d.len() && d[self.i] == b' ' {
            self.i += 1;
        }
        if self.starred
            && self.group_start
            && !known_destination(word)
            && self.r.st.dest != Dest::Math
        {
            self.r.st.dest = Dest::Skip;
        }
        self.group_start = false;
        if word == "bin" {
            let Some(n) = param.and_then(|n| usize::try_from(n).ok()) else {
                self.r.error = Some("The RTF file has an invalid binary length.");
                return;
            };
            let Some(end) = self.i.checked_add(n).filter(|&end| end <= d.len()) else {
                self.r.error = Some("The RTF file has truncated binary data.");
                return;
            };
            if self.r.st.dest == Dest::Pict {
                if self.r.pict.bytes.len().saturating_add(n) > MAX_PICTURE_BYTES {
                    self.r.error = Some("An RTF picture is too large.");
                    return;
                }
                self.r.pict.bytes.extend_from_slice(&d[self.i..end]);
            }
            self.i = end;
            return;
        }
        self.r.word(word, param);
    }

    /// A control symbol after the backslash: a hex escape, a nonbreaking
    /// space, hyphen or tab, a paragraph, or an escaped brace.
    fn control_symbol(&mut self, n: u8) {
        let d = self.d;
        self.i += 1;
        match n {
            b'*' => {
                self.starred = true;
                return;
            }
            b'\'' => {
                let Some(hex) = d
                    .get(self.i..self.i.saturating_add(2))
                    .and_then(|h| std::str::from_utf8(h).ok())
                else {
                    self.r.error = Some("The RTF file has a truncated hex escape.");
                    return;
                };
                self.i += 2;
                let Some(b) = u8::from_str_radix(hex, 16).ok() else {
                    self.r.error = Some("The RTF file has an invalid hex escape.");
                    return;
                };
                let ch = self.r.decode(b);
                self.r.ch(ch);
            }
            b'~' => self.r.ch(chars::NONBREAKING_SPACE),
            b'-' => self.r.ch(chars::OPTIONAL_HYPHEN),
            b'_' => self.r.ch(chars::NONBREAKING_HYPHEN),
            b'\n' | b'\r' => self.r.word("par", None),
            b'\\' | b'{' | b'}' => self.r.ch(n as char),
            b'\t' => self.r.ch(chars::TAB),
            _ => {}
        }
        self.group_start = false;
    }

    /// Plain text up to the next special byte.
    fn plain_text(&mut self) {
        let d = self.d;
        let start = self.i;
        while self.i < d.len() && !matches!(d[self.i], b'{' | b'}' | b'\\' | b'\r' | b'\n') {
            self.i += 1;
        }
        self.group_start = false;
        let bytes = &d[start..self.i];
        for &b in bytes {
            let ch = if b < 0x80 {
                b as char
            } else {
                self.r.decode(b)
            };
            self.r.ch(ch);
        }
    }
}

impl Reader {
    fn run(&mut self, d: &[u8]) {
        let mut run = Run {
            r: self,
            d,
            i: 0,
            starred: false,
            group_start: false,
            root_closed: false,
            stop: false,
        };
        // Word ignores whatever follows the outer group (often padding
        // or a stray second document).
        while run.i < d.len() && run.r.error.is_none() && !run.stop && !run.root_closed {
            run.step();
        }
        // A file that ends before its groups close keeps what it has, as
        // in Word.
        while self.error.is_none() && !self.stack.is_empty() {
            self.close_group();
        }
    }

    /// End the innermost group, finishing a note or header it closes.
    fn close_group(&mut self) {
        // A PAGE or NUMPAGES field can omit its cached result altogether.
        if self.field_depth == Some(self.stack.len()) {
            self.field_depth = None;
            let instr = std::mem::take(&mut self.field_instr);
            if let Some(c @ (chars::FIELD_PAGE | chars::FIELD_PAGES)) =
                crate::docx::read::known_field(&instr).filter(|_| !self.field_locked)
            {
                let at = self.para.len();
                self.para.insert(at, &c.to_string(), self.text_chp());
            }
        }
        self.end_group();
        self.end_math_group();
        // An annotation's text ends without a \\par, as Word writes it: its
        // last paragraph ends here, in the format the annotation gave it,
        // before the group's closing brings back the text's around it.
        if self
            .note
            .as_ref()
            .is_some_and(|n| n.annotation && self.stack.len() <= n.depth)
            && !self.para.is_empty()
        {
            self.end_paragraph(Mark::Paragraph);
        }
        self.st = self.stack.pop().expect("the stack was checked");
        self.math_group = false;
        // A format change's old format belongs to the group around it.
        if let Some(old) = self.old_props.take() {
            self.st.rev.old = Some(old);
            self.update_rev();
        }
        if self
            .note
            .as_ref()
            .is_some_and(|n| self.stack.len() < n.depth)
        {
            self.finish_note();
        }
        if self
            .header
            .as_ref()
            .is_some_and(|h| self.stack.len() < h.depth)
        {
            self.finish_header();
        }
    }

    /// Close the equation element the ending group opened, and write the
    /// equation when it is the `\\mmath` group.
    fn end_math_group(&mut self) {
        let depth = self.stack.len();
        if self.math.last().is_none_or(|(d, _)| *d != depth) {
            return;
        }
        let Some((_, mut e)) = self.math.pop() else {
            return;
        };
        let has_elements = e.elements().next().is_some();
        let text: String = e
            .children
            .iter()
            .filter_map(|n| match n {
                Node::Text(t) => Some(t.as_str()),
                Node::Element(_) => None,
            })
            .collect();
        if e.name == "r" {
            // A run's text, as m:t holds it.
            e.children.retain(|n| matches!(n, Node::Element(_)));
            e.children.push(Node::Element(Element {
                name: "t".into(),
                attrs: Vec::new(),
                children: vec![Node::Text(text)],
                ..Default::default()
            }));
        } else if !has_elements && !text.is_empty() {
            // A property such as {\\mbegChr [}: its value.
            e.attrs.push(("val".into(), text.trim().to_string()));
            e.children.clear();
        }
        match self.math.last_mut() {
            Some((_, parent)) => parent.children.push(Node::Element(e)),
            None => {
                self.report.note(notes::EQUATIONS);
                let chp = self.stack.last().map_or(self.st.chp, |s| s.chp);
                crate::math::omml(&e, &mut self.para, chp);
            }
        }
    }

    /// A control word inside an equation: at the start of a group it names
    /// an OMML element (\\msSup is m:sSup); \\msty0 is upright text.
    fn math_word(&mut self, w: &str, v: i32) {
        let opens = std::mem::take(&mut self.math_group);
        let Some(name) = w.strip_prefix('m').filter(|n| !n.is_empty()) else {
            return;
        };
        if opens {
            if self.math.len() >= 256 {
                self.error = Some("The RTF equation is nested too deeply.");
                return;
            }
            let e = Element {
                name: name.to_string(),
                ..Element::default()
            };
            self.math.push((self.stack.len(), e));
        } else if name == "sty"
            && v == 0
            && let Some((_, run)) = self.math.last_mut()
        {
            run.children.push(Node::Element(Element {
                name: "rPr".into(),
                attrs: Vec::new(),
                children: vec![Node::Element(Element {
                    name: "sty".into(),
                    attrs: vec![("val".into(), "p".into())],
                    children: Vec::new(),
                    ..Default::default()
                })],
                ..Default::default()
            }));
        }
    }

    fn decode(&self, b: u8) -> char {
        if b < 0x80 {
            return b as char;
        }
        // A symbol font's bytes are its own codes, kept as they are so the
        // font draws them: \'95 in Wingdings is not a bullet.
        if self.font_pages.get(&self.st.font) == Some(&SYMBOL_CHARSET) {
            return b as char;
        }
        match self.charset {
            _ if let Some(c) = self
                .font_pages
                .get(&self.st.font)
                .or(Some(&self.codepage).filter(|&&cp| cp != 1252))
                .and_then(|&cp| super::codepages::decode(cp, b)) =>
            {
                c
            }
            Charset::Mac => MAC_ROMAN[(b - 0x80) as usize],
            Charset::Ansi => match b {
                0x80..=0x9F => CP1252[(b - 0x80) as usize],
                _ => b as char,
            },
        }
    }

    fn ch(&mut self, c: char) {
        if self.error.is_some() {
            return;
        }
        if self.skip > 0 {
            self.skip -= 1;
            return;
        }
        // Symbol and Wingdings bullets: a middle dot or a private-use code.
        let c = if self.st.list_text && (c == '\u{B7}' || ('\u{E000}'..='\u{F8FF}').contains(&c)) {
            '•'
        } else {
            c
        };
        if matches!(
            self.st.dest,
            Dest::Text
                | Dest::Header(_)
                | Dest::FontTable
                | Dest::FontAlternate
                | Dest::StyleSheet
                | Dest::Info(_)
                | Dest::AtnId
                | Dest::AtnAuthor
                | Dest::AtnDate
                | Dest::AtnDttm
                | Dest::AtnReplyTo
                | Dest::RowData
                | Dest::PadData
                | Dest::TableTitle
                | Dest::TableDesc
                | Dest::Math
                | Dest::RevTbl
                | Dest::LevelText
        ) {
            self.stored_text = self.stored_text.saturating_add(c.len_utf8());
            if self.stored_text > MAX_STORED_TEXT {
                self.error = Some("The RTF file expands to too much text.");
                return;
            }
        }
        match self.st.dest {
            Dest::LevelText => {
                // A count, the text, and a semicolon: room for the longest
                // text Quill keeps.
                if self.lists.level_text.chars().count()
                    <= quill_core::numbering::MAX_LEVEL_TEXT + 1
                {
                    self.lists.level_text.push(c);
                }
            }
            Dest::Text | Dest::Header(_) => {
                let at = self.para.len();
                let mut buf = [0u8; 4];
                let chp = self.text_chp();
                self.para.insert(at, c.encode_utf8(&mut buf), chp);
            }
            Dest::FontTable => {
                // Older files list several fonts in one group, each ended
                // by a semicolon.
                if c == ';' {
                    self.register_font();
                } else {
                    self.font_name.push(c);
                }
            }
            Dest::FontAlternate => self.font_alternate.push(c),
            Dest::StyleSheet => {
                if c != ';' {
                    self.style_name.push(c);
                }
            }
            Dest::ColorTable => {
                if c == ';' {
                    if self.colors.len() >= MAX_TABLE_ENTRIES {
                        self.error = Some("The RTF color table has too many entries.");
                        return;
                    }
                    let (r, g, b) = self.color;
                    self.colors
                        .push(Rgb(((r as u32) << 16) | ((g as u32) << 8) | b as u32));
                    self.color = (0, 0, 0);
                }
            }
            Dest::FieldInst => {
                if self.field_instr.len() < 256 {
                    self.field_instr.push(c);
                }
            }
            Dest::Math => {
                self.math_group = false;
                if let Some((_, e)) = self.math.last_mut() {
                    match e.children.last_mut() {
                        Some(Node::Text(t)) => t.push(c),
                        _ => e.children.push(Node::Text(c.to_string())),
                    }
                }
            }
            Dest::PicDesc => self.pict.description.push(c),
            Dest::PicCaption => self.pict.caption.push(c),
            Dest::AtnId => self.atn_initials.push(c),
            Dest::AtnAuthor => self.atn_author.push(c),
            Dest::AtnDate => self.atn_date.push(c),
            Dest::AtnDttm | Dest::AtnReplyTo => self.tag.push(c),
            Dest::AtrfStart | Dest::AtrfEnd | Dest::AtnRef | Dest::AtnParent => {
                if self.tag.len() < 64 {
                    self.tag.push(c);
                }
            }
            Dest::RevTbl => self.ch_revtbl(c),
            Dest::RowData => self.row_data.push(c),
            Dest::PadData => self.pad_data.push(c),
            Dest::TableTitle | Dest::TableDesc => self.alt_data.push(c),
            Dest::Info(f) => self.ch_info(f, c),
            Dest::Pict => self.ch_pict(c),
            Dest::Skip
            | Dest::Ignore
            | Dest::OldProps
            | Dest::ListTable
            | Dest::List
            | Dest::ListLevel
            | Dest::ListOverrideTable
            | Dest::ListOverride
            | Dest::LfoLevel => {}
        }
    }

    /// A character in the revision table: a `;` ends the author's name.
    fn ch_revtbl(&mut self, c: char) {
        if c != ';' {
            self.rev_author.push(c);
            return;
        }
        if self.rev_authors.len() >= MAX_TABLE_ENTRIES {
            self.error = Some("The RTF revision table has too many entries.");
            return;
        }
        // Names are kept exactly, spaces and all, as Word keeps them.
        let name = std::mem::take(&mut self.rev_author);
        self.rev_authors.push(name);
    }

    /// A character of one of the document's information fields.
    fn ch_info(&mut self, field: InfoField, c: char) {
        let s = &mut self.doc.summary;
        let target = match field {
            InfoField::Title => &mut s.title,
            InfoField::Subject => &mut s.subject,
            InfoField::Author => &mut s.author,
            InfoField::Keywords => &mut s.keywords,
            InfoField::Version => &mut s.version,
            InfoField::None => return,
        };
        target.push(c);
    }

    /// A hex digit (or ignored white space) of a `\pict` group.
    fn ch_pict(&mut self, c: char) {
        if let Some(d) = c.to_digit(16) {
            match self.pict.half.take() {
                Some(h) => {
                    if self.pict.bytes.len() >= MAX_PICTURE_BYTES {
                        self.error = Some("An RTF picture is too large.");
                        return;
                    }
                    self.pict.bytes.push(h << 4 | d as u8);
                }
                None => self.pict.half = Some(d as u8),
            }
        } else if !c.is_ascii_whitespace() {
            self.error = Some("An RTF picture contains invalid hexadecimal data.");
        }
    }

    /// The end of a `\pict` group: put the picture in the text.
    fn finish_pict(&mut self) {
        let p = std::mem::take(&mut self.pict);
        if p.half.is_some() {
            self.error = Some("An RTF picture has an incomplete hexadecimal byte.");
            return;
        }
        let had_bytes = !p.bytes.is_empty();
        let picture = if p.dib {
            crate::images::from_dib(&p.bytes)
        } else if p.format.is_some() {
            crate::images::picture(p.bytes)
        } else {
            None
        };
        let Some(mut pic) = picture else {
            if !p.fallback && had_bytes {
                self.report.note(notes::PICTURES);
            }
            return;
        };
        let (gw, gh) = if p.goal.0 > 0 && p.goal.1 > 0 {
            p.goal
        } else {
            pic.natural
        };
        pic.natural = (gw, gh);
        let whole = quill_core::picture::CROP_WHOLE as i64;
        let frac = |v: i32, g: i32| (v as i64 * whole / g.max(1) as i64) as i32;
        pic.crop = quill_core::Crop {
            left: p.exact_crop[0].unwrap_or_else(|| frac(p.crop[0], gw)),
            top: p.exact_crop[1].unwrap_or_else(|| frac(p.crop[1], gh)),
            right: p.exact_crop[2].unwrap_or_else(|| frac(p.crop[2], gw)),
            bottom: p.exact_crop[3].unwrap_or_else(|| frac(p.crop[3], gh)),
        };
        let (sx, sy) = (
            if p.scale.0 > 0 { p.scale.0 } else { 100 },
            if p.scale.1 > 0 { p.scale.1 } else { 100 },
        );
        let (w, h) = pic.shown_natural();
        pic.size = (
            (w * sx as f32 / 100.0).round() as i32,
            (h * sy as f32 / 100.0).round() as i32,
        );
        if let [Some(w), Some(h)] = p.exact_size {
            pic.size = (w, h);
        }
        // \line in them (see the writer) is a newline.
        pic.description = p.description.replace(chars::LINE_BREAK, "\n");
        pic.caption = p.caption.replace(chars::LINE_BREAK, "\n");
        quill_core::limits::clip_picture_text(&mut pic.description);
        quill_core::limits::clip_picture_text(&mut pic.caption);
        let id = self.doc.add_object(quill_core::Object::Picture(pic));
        self.pictures += 1;
        if self.pictures > MAX_PICTURES {
            self.error = Some("The RTF file contains too many pictures.");
            return;
        }
        let chp = CharProps {
            object: id,
            ..self.text_chp()
        };
        let at = self.para.len();
        self.para.insert(at, &chars::OBJECT.to_string(), chp);
    }

    /// The end of a `\\footnote` group: keep its paragraphs as the note
    /// and go back to the text.
    fn finish_note(&mut self) {
        let Some(n) = self.note.take() else {
            return;
        };
        if !self.para.is_empty() || self.paras.is_empty() {
            self.end_paragraph(Mark::Paragraph);
        }
        let mut paras = std::mem::replace(&mut self.paras, n.paras);
        self.para = n.para;
        self.pap = n.pap;
        self.lists.text_end = n.list_text;
        if n.annotation {
            // Word starts the annotation's text with its \\chatn again;
            // LibreOffice does not, so the mark goes there here.
            if let Some(first) = paras.first_mut()
                && !first.text.starts_with(chars::ANNOTATION)
            {
                let chp = CharProps {
                    object: n.id,
                    ..first.chp_at(0)
                };
                first.insert(0, &chars::ANNOTATION.to_string(), chp);
            }
            self.annotations.insert(n.id, paras);
            return;
        }
        if n.custom {
            // The mark is the note's first word, and the text ends with it.
            // A mark written straight before the note's text, as in ".See
            // page 4", is the longest start of the note that ends the text.
            let first = &mut paras[0];
            let word = first.text.split(' ').next().unwrap_or("");
            let mark: String = if self.para.text.ends_with(word) {
                word.to_string()
            } else {
                first
                    .text
                    .char_indices()
                    .map(|(i, c)| &first.text[..i + c.len_utf8()])
                    .take(10)
                    .filter(|m| self.para.text.ends_with(m))
                    .last()
                    .unwrap_or("")
                    .to_string()
            };
            if !mark.is_empty() && self.para.text.ends_with(&mark) {
                let end = self.para.len();
                let chp = self.para.chp_of_char(end - mark.len());
                self.para.remove(end - mark.len(), end);
                let at = self.para.len();
                self.para.insert(
                    at,
                    &chars::FOOTNOTE.to_string(),
                    CharProps {
                        object: n.id,
                        ..chp
                    },
                );
                let fchp = first.chp_of_char(0);
                first.remove(0, mark.len());
                first.insert(
                    0,
                    &chars::FOOTNOTE.to_string(),
                    CharProps {
                        object: n.id,
                        ..fchp
                    },
                );
                self.doc.note_marks.insert(n.id, mark);
            }
        }
        self.notes.insert(n.id, paras);
    }

    fn finish_header(&mut self) {
        let Some(h) = self.header.take() else {
            return;
        };
        if !self.para.is_empty() || self.paras.is_empty() {
            self.end_paragraph(Mark::Paragraph);
        }
        let story = quill_core::Story {
            paras: std::mem::replace(&mut self.paras, h.paras),
        };
        self.para = h.para;
        self.pap = h.pap;
        self.lists.text_end = h.list_text;
        let headers = self.sec.headers.get_or_insert_with(|| {
            self.previous_headers
                .clone()
                .unwrap_or_else(|| Arc::new(self.doc.headers.clone()))
        });
        if let Some(slot) = Arc::make_mut(headers).get_mut(h.index) {
            *slot = story;
        }
    }

    fn end_group(&mut self) {
        self.end_list_group();
        // The end of a paragraph's `\\listtext`.
        if self.st.list_text
            && !self.stack.last().is_some_and(|s| s.list_text)
            && matches!(self.st.dest, Dest::Text | Dest::Header(_))
        {
            self.lists.text_end = Some((self.lists.text_start, self.para.len()));
        }
        match self.st.dest {
            Dest::Pict => self.finish_pict(),
            Dest::FontTable => self.register_font(),
            Dest::StyleSheet if !self.style_name.is_empty() => {
                if self.styles.len() >= MAX_TABLE_ENTRIES {
                    self.error = Some("The RTF style sheet has too many entries.");
                    return;
                }
                let name = self.style_name.trim().to_string();
                self.style_name.clear();
                if self.style_character {
                    let format = quill_core::character_styles::CharacterFormat::new(
                        self.st.chp,
                        self.character_mask,
                    );
                    if let Some(id) = self
                        .character_names
                        .add(&mut self.doc.styles, &name, format)
                    {
                        self.character_ids.insert(self.style_num, id);
                        self.character_raw
                            .insert(self.style_num, (self.style_based, format));
                    }
                    return;
                }
                let mut pap = self.style_pap.clone();
                // A style sheet opened after body text starts from that
                // text's format, character style and its overrides included.
                let chp = CharProps {
                    character_style: 0,
                    direct_format: 0,
                    ..self.st.chp
                };
                let id = match self.doc.styles.find(&name) {
                    Some(id) => id,
                    None => self.doc.styles.add(&name, 0, pap.clone(), chp),
                };
                pap.style = id;
                pap.in_table = false;
                let s = &mut self.doc.styles.styles[id as usize];
                s.pap = pap;
                s.chp = chp;
                self.styles.insert(self.style_num, id);
                self.pending_style
                    .push((id, self.style_based, self.style_next));
            }
            Dest::RowData => {
                let level = self.table_level();
                self.pending_rows[level] = parse_row_data(self.row_data.trim());
                self.row_data.clear();
            }
            Dest::PadData => {
                let level = self.table_level();
                if let Some(row) = &mut self.pending_rows[level] {
                    apply_pad_data(row, self.pad_data.trim());
                }
                self.pad_data.clear();
            }
            part @ (Dest::TableTitle | Dest::TableDesc) => {
                self.finish_alt(part == Dest::TableTitle)
            }
            Dest::OldProps => {
                self.old_props = Some(CharProps {
                    rev: 0,
                    ..self.st.chp
                })
            }
            Dest::AtrfStart | Dest::AtrfEnd if self.note.is_none() && self.header.is_none() => {
                let tag = std::mem::take(&mut self.tag).trim().to_string();
                let next = crate::comments::PROVISIONAL + self.range_tags.len() as u32;
                let id = *self.range_tags.entry(tag).or_insert(next);
                self.open_comments.retain(|&c| c != id);
                if self.st.dest == Dest::AtrfStart {
                    self.open_comments.push(id);
                }
            }
            Dest::AtnRef => {
                let tag = std::mem::take(&mut self.tag).trim().to_string();
                if let Some(n) = self.note.as_ref().filter(|n| n.annotation) {
                    self.atn_tags.insert(tag, n.id);
                }
            }
            Dest::AtnParent => {
                self.atn_parent = Some(std::mem::take(&mut self.tag).trim().to_string());
            }
            // Word writes these inside the annotation, after its mark.
            // Quill's own date and reply link, when there, are kept.
            Dest::AtnDttm => {
                let tag = std::mem::take(&mut self.tag);
                if let Some(n) = self.note.as_ref().filter(|n| n.annotation)
                    && let Ok(v) = tag.trim().parse::<i64>()
                    && let Some(info) = self.doc.annotation_info.get_mut(&n.id)
                    && info.date.is_empty()
                {
                    // All 32 bits, signed or not, as for \revdttm.
                    info.date = undttm(v as u32 as i32);
                }
            }
            Dest::AtnReplyTo => {
                let tag = std::mem::take(&mut self.tag);
                if let Some(n) = self.note.as_ref().filter(|n| n.annotation)
                    && let Ok(back) = tag.trim().parse::<i64>()
                    && back < 0
                    && let Some(at) = self.atn_order.iter().position(|&a| a == n.id)
                    && let Some(&parent) = usize::try_from(back.unsigned_abs())
                        .ok()
                        .and_then(|k| at.checked_sub(k))
                        .and_then(|i| self.atn_order.get(i))
                    && let Some(info) = self.doc.annotation_info.get_mut(&n.id)
                    && info.parent.is_none()
                {
                    info.parent = Some(parent);
                }
            }
            _ => {}
        }
    }

    /// The format of text read now: the group's, inside the main text with
    /// the comment whose text it is.
    fn text_chp(&self) -> CharProps {
        let comment = match (&self.note, &self.header) {
            (None, None) => self.open_comments.last().copied().unwrap_or(0),
            _ => 0,
        };
        CharProps {
            comment,
            ..self.st.chp
        }
    }

    /// Who made a tracked change and when, from a revision table number and
    /// a packed date. After a few thousand different ones the rest share
    /// one unnamed stamp, so a hostile file can't fill the revision table.
    fn stamp(&mut self, author: i32, date: i32) -> quill_core::revision::Stamp {
        const MAX_STAMPS: usize = 10_000;
        let name = usize::try_from(author)
            .ok()
            .and_then(|i| self.rev_authors.get(i))
            .filter(|a| !a.is_empty())
            .map_or("Unknown", |a| a.as_str());
        let by = quill_core::revision::Stamp::new(name, &undttm(date));
        if self.stamps.contains(&by) {
            return by;
        }
        if self.stamps.len() >= MAX_STAMPS {
            return quill_core::revision::Stamp::new("Unknown", "");
        }
        self.stamps.insert(by.clone());
        by
    }

    /// Give the text being read the tracked change its words describe.
    fn update_rev(&mut self) {
        use quill_core::revision::Revision;
        let w = self.st.rev;
        let inserted = w.revised.then(|| self.stamp(w.revauth, w.revdttm));
        let deleted = w.deleted.then(|| self.stamp(w.revauthdel, w.revdttmdel));
        let formatted = w.old.map(|old| (self.stamp(w.crauth, w.crdate), old));
        self.st.chp.rev = quill_core::revision::intern(Revision {
            inserted,
            deleted,
            formatted,
        });
    }

    fn register_font(&mut self) {
        let name = self.font_name.trim().to_string();
        self.font_name.clear();
        let alternate = std::mem::take(&mut self.font_alternate);
        let alternate = alternate.trim();
        if !name.is_empty() {
            if self.fonts.len() >= MAX_TABLE_ENTRIES {
                self.error = Some("The RTF font table has too many entries.");
                return;
            }
            self.doc.set_font_alternate(&name, alternate);
            let id = self.doc.font_id(&name);
            self.fonts.insert(self.font_num, id);
        }
    }

    fn begin_style(&mut self) {
        self.style_num = 0;
        self.style_character = false;
        self.character_mask = 0;
        self.style_based = None;
        self.style_next = None;
        self.style_name.clear();
        self.style_pap = ParaProps::default();
        self.st.chp = CharProps {
            font: self.font(self.default_font),
            size: 24,
            ..Default::default()
        };
    }

    fn font(&self, n: i32) -> u16 {
        self.fonts.get(&n).copied().unwrap_or(0)
    }

    /// The paragraph format being built: the document's, or the style's
    /// while reading the style sheet.
    fn pap_mut(&mut self) -> &mut ParaProps {
        if self.st.dest == Dest::StyleSheet {
            &mut self.style_pap
        } else {
            &mut self.pap
        }
    }

    /// Which row definition words apply to: 0 for the outer table, 1 inside
    /// a `\nesttableprops` group for a table in a cell, and so on.
    fn table_level(&self) -> usize {
        (self.st.std_level.max(1) - 1) as usize
    }

    /// A table's title or description has been read: put it on the row
    /// being defined.
    fn finish_alt(&mut self, title: bool) {
        let value = std::mem::take(&mut self.alt_data).replace(chars::LINE_BREAK, "\n");
        let level = self.table_level();
        if let Some(row) = &mut self.pending_rows[level] {
            let mut alt = row.alt.as_deref().cloned().unwrap_or_default();
            if title {
                alt.title = value;
            } else {
                alt.description = value;
            }
            row.alt = quill_core::props::TableAlt::new(alt.title, alt.description);
        }
    }

    /// `\row` (level 0) or `\nestrow`: the empty paragraph that ends a row,
    /// carrying the row's settings. Quill's own exact record wins over the
    /// standard words.
    fn end_row(&mut self, level: usize) {
        let level = level.min(self.pending_rows.len() - 1);
        self.para = Paragraph::new(ParaProps::default(), self.st.chp);
        if level > 0 && self.pap.level() < level as u8 + 1 {
            self.pap_mut().set_level(level as u8 + 1);
        }
        self.end_paragraph(Mark::RowEnd);
        let standard = self.std_rows[level].finish();
        // Quill's record says nothing of header rows, rows kept whole,
        // where a table floats or cell spacing; the standard words do.
        let header = standard.as_ref().is_some_and(|r| r.repeat_header);
        let keep_whole = standard.as_ref().is_some_and(|r| r.keep_whole);
        let float = standard.as_ref().and_then(|r| r.float);
        let cell_spacing = standard.as_ref().map_or(0, |r| r.cell_spacing);
        let outline = standard.as_ref().map(|r| r.outline).unwrap_or_default();
        let mut own = self.pending_rows[level].take().map(|row| RowProps {
            repeat_header: header,
            keep_whole,
            float,
            cell_spacing,
            outline,
            ..row
        });
        // Nor of the cells whose last line the row leaves out.
        if let (Some(own), Some(standard)) = (&mut own, &standard)
            && own.cells.len() == standard.cells.len()
        {
            for (cell, std) in own.cells.iter_mut().zip(&standard.cells) {
                cell.hide_mark = std.hide_mark;
            }
        }
        if let (Some(row), Some(p)) = (own.or(standard), self.paras.last_mut()) {
            p.row = Some(Box::new(row));
        }
    }

    fn end_paragraph(&mut self, mark: Mark) {
        if self.paragraphs >= MAX_PARAGRAPHS {
            self.error = Some("The RTF file contains too many paragraphs.");
            return;
        }
        self.paragraphs += 1;
        let mut pap = self.pap.clone();
        if mark == Mark::CellEnd || mark == Mark::RowEnd {
            pap.in_table = true;
        }
        let mut p = std::mem::replace(
            &mut self.para,
            Paragraph::new(ParaProps::default(), self.st.chp),
        );
        p.pap = pap;
        // The paragraph's list, by its `\\ls`: with a list Quill keeps, the
        // number written as text goes; without one the number stays text.
        let list_text = self.lists.text_end.take();
        // A `\\listtext` still open goes on in the next paragraph, from its
        // start: an offset into this one means nothing there.
        self.lists.text_start = 0;
        let list = p.pap.list.and_then(|r| {
            let &list = self.lists.lists.get(&(r.list as i32))?;
            Some(quill_core::numbering::ListRef { list, ..r })
        });
        p.pap.list = list;
        match list_text {
            Some((start, end))
                if list.is_some()
                    && start <= end
                    && p.text.is_char_boundary(start)
                    && p.text.is_char_boundary(end) =>
            {
                p.remove(start, end);
            }
            Some(_) => self.report.note(notes::NUMBERING),
            None => {}
        }
        if let Some(frame) = p.pap.frame.as_mut().filter(|f| f.drop_lines > 0) {
            // Word positions a drop cap at the paragraph's first line even
            // when its RTF frame controls say page-centered. Quill uses
            // ordinary frame coordinates, so anchor it at the text column.
            frame.h = quill_core::FrameH::Left;
            frame.h_rel = quill_core::FrameRel::Column;
        }
        p.mark = mark;
        p.mark_chp = self.st.chp;
        self.paras.push(p);
    }

    /// A control word inside a list level: its numbering, indent or tab,
    /// or a character word that goes on to set the number's format. Returns
    /// false for the character words.
    fn list_level_word(&mut self, w: &str, v: i32, on: bool, depth: usize) -> bool {
        use quill_core::numbering::{LevelAlign, LevelSuffix};
        let l = &mut self.lists;
        let Some(level) = l.level.as_mut() else {
            return true;
        };
        match w {
            "leveltext" => {
                l.level_text.clear();
                l.text_depth = depth;
                self.st.dest = Dest::LevelText;
            }
            "levelnumbers" => self.st.dest = Dest::Skip,
            "levelnfc" | "levelnfcn" => level.format = number_format(v).into(),
            "leveljc" | "leveljcn" => {
                level.align = match v {
                    1 => LevelAlign::Center,
                    2 => LevelAlign::End,
                    _ => LevelAlign::Start,
                }
            }
            "levelfollow" => {
                level.suffix = match v {
                    1 => LevelSuffix::Space,
                    2 => LevelSuffix::Nothing,
                    _ => LevelSuffix::Tab,
                }
            }
            "levelstartat" => level.start = v.max(0),
            "levelnorestart" => level.restart = on.then_some(0),
            "levellegal" => level.legal = on,
            "fi" => level.hanging = -v,
            "li" | "lin" => level.left = v,
            "jclisttab" => l.list_tab = true,
            "tx" if l.list_tab => {
                level.tab = Some(v);
                l.list_tab = false;
            }
            // The number's own format.
            _ if rtf_character_mask(w) != 0 => {
                l.level_mask |= rtf_character_mask(w);
                return false;
            }
            _ => {}
        }
        true
    }

    /// A control word inside the list tables. Returns whether it was
    /// taken; a level's character words go on to set its number's format.
    fn list_word(&mut self, w: &str, p: Option<i32>) -> bool {
        use quill_core::numbering::{LevelOverride, ListKind};
        let v = p.unwrap_or(0);
        let on = p.is_none_or(|v| v != 0);
        let depth = self.stack.len();
        let l = &mut self.lists;
        match self.st.dest {
            Dest::ListTable => {
                if w == "list" {
                    l.def = Some(quill_core::numbering::ListDefinition {
                        kind: ListKind::Multilevel,
                        levels: (0..quill_core::numbering::LEVELS)
                            .map(|_| empty_level())
                            .collect(),
                        ..quill_core::numbering::ListDefinition::standard(false)
                    });
                    l.def_id = 0;
                    l.level_index = 0;
                    l.def_depth = depth;
                    self.st.dest = Dest::List;
                }
            }
            Dest::List => match w {
                "listlevel" => {
                    l.level = Some(empty_level());
                    l.level_mask = 0;
                    l.list_tab = false;
                    l.level_depth = depth;
                    self.st.dest = Dest::ListLevel;
                }
                "listname" => self.st.dest = Dest::Skip,
                "listid" => l.def_id = v,
                "listtemplateid" => {
                    if let Some(d) = &mut l.def {
                        d.template = v as u32;
                    }
                }
                "listhybrid" | "listsimple" => {
                    if let Some(d) = &mut l.def {
                        d.kind = match (w, on) {
                            ("listhybrid", _) => ListKind::HybridMultilevel,
                            (_, true) => ListKind::SingleLevel,
                            _ => d.kind,
                        };
                    }
                }
                _ => {}
            },
            Dest::ListLevel => return self.list_level_word(w, v, on, depth),
            // Its characters come through `ch`, \\u ones included.
            Dest::LevelText => return matches!(w, "leveltemplateid"),
            Dest::ListOverrideTable => {
                if w == "listoverride" {
                    l.override_list = 0;
                    l.override_ls = 0;
                    l.overrides.clear();
                    l.lfo_index = 0;
                    l.override_depth = depth;
                    self.st.dest = Dest::ListOverride;
                }
            }
            Dest::ListOverride => match w {
                "listid" => l.override_list = v,
                "ls" => l.override_ls = v,
                "lfolevel" => {
                    l.lfo = Some(LevelOverride {
                        level: l.lfo_index.min(8),
                        start: None,
                        definition: None,
                    });
                    l.lfo_start = false;
                    l.lfo_depth = depth;
                    self.st.dest = Dest::LfoLevel;
                }
                _ => {}
            },
            Dest::LfoLevel => match w {
                "listoverridestartat" => l.lfo_start = true,
                "levelstartat" if l.lfo_start => {
                    if let Some(o) = &mut l.lfo {
                        o.start = Some(v.max(0));
                    }
                }
                // A level whose whole format the list changes: not kept,
                // so it numbers as its definition does.
                "listlevel" => {
                    self.report.note(notes::NUMBERING);
                    self.st.dest = Dest::Skip;
                }
                _ => {}
            },
            _ => return false,
        }
        true
    }

    /// Finish the list-table group that is ending, at the depth it opened.
    fn end_list_group(&mut self) {
        use quill_core::limits::{MAX_LIST_DEFINITIONS, MAX_LISTS};
        let depth = self.stack.len();
        let numbering = &mut self.doc.styles.numbering;
        let l = &mut self.lists;
        match self.st.dest {
            Dest::LevelText if depth == l.text_depth => {
                if let Some(level) = &mut l.level {
                    level.text = level_text(&l.level_text);
                }
            }
            Dest::ListLevel if depth == l.level_depth => {
                if let Some(mut level) = l.level.take() {
                    level.chp = quill_core::character_styles::CharacterFormat::new(
                        self.st.chp,
                        l.level_mask,
                    );
                    if let Some(slot) = l.def.as_mut().and_then(|d| d.levels.get_mut(l.level_index))
                    {
                        *slot = level;
                    }
                    l.level_index += 1;
                }
            }
            Dest::List if depth == l.def_depth => {
                if let Some(mut d) = l.def.take()
                    && numbering.definitions.len() < MAX_LIST_DEFINITIONS
                {
                    d.nsid = l.def_id as u32;
                    l.definitions
                        .insert(l.def_id, numbering.definitions.len() as u32);
                    numbering.definitions.push(d);
                }
            }
            Dest::LfoLevel if depth == l.lfo_depth => {
                // A list overrides each of its levels once at most. More
                // than that would save and then not open again.
                if let Some(o) = l.lfo.take()
                    && o.start.is_some()
                    && l.overrides.len() < quill_core::numbering::LEVELS
                {
                    l.overrides.push(o);
                }
                l.lfo_index = l.lfo_index.saturating_add(1);
            }
            Dest::ListOverride if depth == l.override_depth => {
                if let Some(&definition) = l.definitions.get(&l.override_list)
                    && l.override_ls > 0
                    && numbering.lists.len() < MAX_LISTS
                {
                    numbering.lists.push(quill_core::numbering::ListInstance {
                        definition,
                        overrides: std::mem::take(&mut l.overrides),
                    });
                    l.lists.insert(l.override_ls, numbering.lists.len() as u32);
                }
            }
            _ => {}
        }
    }

    fn resolve_character(&self, number: i32) -> quill_core::character_styles::CharacterFormat {
        use quill_core::character_styles::CharacterFormat;
        let mut layers = Vec::new();
        let mut next = Some(number);
        while let Some(n) = next {
            if layers.len() >= 20 {
                break;
            }
            let Some((base, format)) = self.character_raw.get(&n) else {
                break;
            };
            layers.push(*format);
            next = *base;
        }
        let mut out = CharacterFormat::default();
        for layer in layers.into_iter().rev() {
            CharacterFormat::copy_fields(&mut out.props, layer.props, layer.mask);
            out.mask |= layer.mask;
        }
        CharacterFormat::new(out.props, out.mask)
    }

    /// Settle what reading left open and hand over the document, with the
    /// notes for the person (`report`), including any added here.
    fn finish(mut self, report: &mut ImportReport) -> Result<Document, String> {
        if let Some(error) = self.error {
            return Err(error.into());
        }
        self.finish_note();
        self.finish_header();
        if let Some(error) = self.error {
            return Err(error.into());
        }
        if !self.para.is_empty() {
            self.end_paragraph(Mark::Paragraph);
        }
        // Styles that number their paragraphs, read before the lists were.
        for style in &mut self.doc.styles.styles {
            style.pap.list = style.pap.list.and_then(|r| {
                let &list = self.lists.lists.get(&(r.list as i32))?;
                Some(quill_core::numbering::ListRef { list, ..r })
            });
        }
        if !self.paras.iter().any(|p| p.mark == Mark::SectionBreak)
            && let Some(headers) = self.sec.headers.take()
        {
            self.doc.headers = (*headers).clone();
        }
        self.doc.section = self.sec.clone();
        for (&number, &id) in &self.character_ids {
            self.doc.styles.characters[id as usize - 1].format = self.resolve_character(number);
        }
        for (id, based, next) in std::mem::take(&mut self.pending_style) {
            let based = based.and_then(|b| self.styles.get(&b).copied());
            let next = next.and_then(|n| self.styles.get(&n).copied());
            let s = &mut self.doc.styles.styles[id as usize];
            if id != 0 {
                s.based_on = based.or(Some(0));
            }
            if let Some(n) = next {
                s.next = n;
            }
        }
        self.doc.styles.break_based_on_loops();
        if self.paras.is_empty() {
            let n = self.doc.styles.get(0);
            self.paras.push(Paragraph::new(n.pap.clone(), n.chp));
        }
        if self.paras.last().is_some_and(|p| p.pap.in_table) {
            let chp = self.paras.last().unwrap().mark_chp;
            self.paras.push(Paragraph::new(ParaProps::default(), chp));
        }
        self.doc.main.paras = self.paras;
        // Notes and comments the file leaves out are empty ones in its own
        // styles, not a new document's.
        self.doc.notes = quill_core::document::blank_notes(&self.doc.styles);
        self.doc.annotations = quill_core::document::blank_annotations(&self.doc.styles);
        // A `\chftn` whose note was never read still gets one, empty, so
        // the text never refers to a note that is not there.
        let ids = quill_core::notes::note_ids(&self.doc.main.paras);
        if !self.notes.is_empty() || !ids.is_empty() {
            let mut story = Vec::new();
            for id in ids {
                story.extend(self.notes.remove(&id).unwrap_or_default());
            }
            if !story.is_empty() {
                self.doc.set_notes(quill_core::Story { paras: story });
            }
            self.doc.reconcile_notes();
            self.doc.forget_history();
        }
        // Replies, then the text each comment is about.
        for (id, tag) in std::mem::take(&mut self.parents) {
            let parent = self.atn_tags.get(&tag).copied().filter(|&p| p != id);
            if let Some(info) = self.doc.annotation_info.get_mut(&id) {
                info.parent = parent;
            }
        }
        let real: HashMap<u32, u32> = self
            .range_tags
            .iter()
            .filter_map(|(tag, &prov)| Some((prov, *self.atn_tags.get(tag)?)))
            .collect();
        crate::comments::settle(&mut self.doc, &real);
        // As for notes: a `\chatn` without its annotation gets an empty one.
        let ids = quill_core::notes::annotation_ids(&self.doc.main.paras);
        if !self.annotations.is_empty() || !ids.is_empty() {
            let mut story = Vec::new();
            for id in ids {
                story.extend(self.annotations.remove(&id).unwrap_or_default());
            }
            if !story.is_empty() {
                crate::comments::finish_annotations(&mut story, &mut self.report);
                self.doc.set_annotations(quill_core::Story { paras: story });
            }
            self.doc.reconcile(quill_core::notes::NoteKind::Annotation);
        }
        self.doc.styles.ensure_normal_character();
        self.doc.move_picture_links();
        self.doc.forget_history();
        *report = std::mem::take(&mut self.report);
        Ok(self.doc)
    }
}

/// Destinations that may appear after `\*` and that we understand.
/// RTF's packed date (see `write::dttm`) as Word writes dates in .docx:
/// "2026-10-23T14:05:00Z". "" for 0 or nonsense.
fn undttm(v: i32) -> String {
    let v = v as u32;
    let (mi, h, d, mo, y) = (
        v & 0x3F,
        (v >> 6) & 0x1F,
        (v >> 11) & 0x1F,
        (v >> 16) & 0xF,
        ((v >> 20) & 0x1FF) + 1900,
    );
    if v == 0 || !(1..=12).contains(&mo) || d == 0 || h > 23 || mi > 59 {
        return String::new();
    }
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:00Z")
}

/// A level's number format (`\\levelnfc`) as Word's .docx names it.
fn number_format(nfc: i32) -> &'static str {
    match nfc {
        1 => "upperRoman",
        2 => "lowerRoman",
        3 => "upperLetter",
        4 => "lowerLetter",
        5 => "ordinal",
        6 => "cardinalText",
        7 => "ordinalText",
        22 => "decimalZero",
        23 => "bullet",
        255 => "none",
        _ => "decimal",
    }
}

/// A level's text from `\\leveltext`: a count, then the text, in which
/// the characters 0 to 8 stand for the numbers of levels one to nine
/// (`%1` to `%9` in Quill, as in .docx).
fn level_text(raw: &str) -> String {
    let mut chars = raw.chars();
    let count = chars.next().map_or(0, |c| c as usize);
    chars
        .take(count.min(quill_core::numbering::MAX_LEVEL_TEXT))
        .map(|c| match c {
            '\0'..='\u{8}' => format!("%{}", c as u32 + 1),
            c => c.to_string(),
        })
        .collect()
}

fn rtf_character_mask(word: &str) -> u16 {
    match word {
        "f" => CharacterFormat::FONT,
        "fs" => CharacterFormat::SIZE,
        "b" => CharacterFormat::BOLD,
        "i" => CharacterFormat::ITALIC,
        "ul" | "ulnone" | "ulw" | "uldb" | "uld" => CharacterFormat::UNDERLINE,
        "strike" | "striked" => CharacterFormat::STRIKE,
        // Quill has no field for these two, but knows the words.
        "outl" => 1 << 6,
        "shad" => 1 << 7,
        "scaps" => CharacterFormat::SMALL_CAPS,
        "caps" => CharacterFormat::ALL_CAPS,
        "v" => CharacterFormat::HIDDEN,
        "cf" => CharacterFormat::COLOR,
        "up" | "dn" => CharacterFormat::POSITION,
        "super" | "sub" | "nosupersub" => CharacterFormat::SCRIPT,
        "expnd" | "expndtw" => CharacterFormat::SPACING,
        "highlight" | "chcbpat" => CharacterFormat::HIGHLIGHT,
        _ => 0,
    }
}

fn known_destination(word: &str) -> bool {
    matches!(
        word,
        "cs" | "falt"
            | "listtable"
            | "listoverridetable"
            | "footnote"
            | "atrfstart"
            | "atrfend"
            | "atnref"
            | "quillatnparent"
            | "quillpicdesc"
            | "quillpiccap"
            | "quillatndone"
            | "revtbl"
            | "oldcprops"
            | "fldinst"
            | "shppict"
            | "annotation"
            | "atnid"
            | "atnauthor"
            | "quillatndate"
            | "atndate"
            | "atnparent"
            | "quillversion"
            | "quillrow"
            | "quillpad"
            | "quilltbltitle"
            | "quilltbldesc"
            | "nesttableprops"
            | "nonesttables"
            | "header"
            | "headerr"
            | "footer"
            | "footerr"
            | "headerf"
            | "footerf"
            | "headerl"
            | "footerl"
    )
}

fn parse_border_style(n: i32) -> Option<BorderStyle> {
    Some(match n {
        0 => BorderStyle::None,
        1 => BorderStyle::Dotted,
        2 => BorderStyle::Hairline,
        3 => BorderStyle::Single,
        4 => BorderStyle::Thick,
        5 => BorderStyle::Double,
        6 => BorderStyle::Dashed,
        n => return crate::native::thin_thick_from_code(u64::try_from(n).ok()?),
    })
}

/// Padding from `\trpadd...` or `\clpad...`: left, right, top and bottom,
/// each with its unit word (3 is twips; anything else means no padding).
#[derive(Default)]
struct Padding {
    sides: [Option<i32>; 4],
    units: [i32; 4],
}

impl Padding {
    fn side(&self, side: usize) -> Option<i32> {
        (self.units[side] == 3)
            .then_some(self.sides[side])
            .flatten()
    }
}

/// A row as the standard RTF words define it: settings for the row, then
/// each cell's settings followed by its right edge in `\cellx`.
#[derive(Default)]
struct StdRow {
    gap: i32,
    padding: Padding,
    cell_padding: Padding,
    widest_padding: Option<i32>,
    left: i32,
    height: RowHeight,
    align: Align,
    /// `\\trhdr`: the row repeats at the top of each page.
    header: bool,
    /// `\\trkeep`: the row stays on one page.
    keep_whole: bool,
    /// The `\\tpos...` words of a floating table.
    float: Option<TableFloat>,
    cells: Vec<CellProps>,
    /// The cell being defined, and the border its `\brdr...` words are for
    /// (0 top, 1 bottom, 2 left, 3 right).
    cell: CellProps,
    /// The cell's `\clshdng`, in tenths of a percent.
    shd_tenths: u16,
    border: Option<u8>,
    /// The right edge of the last cell defined.
    edge: i32,
    /// `\\trbrdr...`: the table's outside lines, which the row keeps when
    /// its cells have spacing. `border` 4 to 7 picks one, as 0 to 3 picks
    /// the cell's.
    outline: Borders,
    /// `\\trspd...`: the cell spacing on each side, and its units (3 is
    /// twips; 0 leaves it out).
    spacing: [i32; 4],
    spacing_units: [i32; 4],
}

impl StdRow {
    fn start() -> StdRow {
        StdRow::default()
    }

    /// Take a word that places a floating table. False if it is not one.
    fn float_word(&mut self, w: &str, v: i32) -> bool {
        use quill_core::{FrameH, FrameRel, FrameV};
        if !matches!(
            w,
            "tphcol"
                | "tphmrg"
                | "tphpg"
                | "tposx"
                | "tposnegx"
                | "tposxl"
                | "tposxc"
                | "tposxr"
                | "tposxi"
                | "tposxo"
                | "tpvpara"
                | "tpvmrg"
                | "tpvpg"
                | "tposy"
                | "tposnegy"
                | "tposyil"
                | "tposyt"
                | "tposyc"
                | "tposyb"
                | "tdfrmtxtLeft"
                | "tdfrmtxtTop"
                | "tdfrmtxtRight"
                | "tdfrmtxtBottom"
        ) {
            return false;
        }
        // What a table's position is when the words leave it out.
        let f = self.float.get_or_insert(TableFloat {
            v_rel: FrameRel::Margin,
            from_text: Default::default(),
            ..Default::default()
        });
        match w {
            "tphcol" => f.h_rel = FrameRel::Column,
            "tphmrg" => f.h_rel = FrameRel::Margin,
            "tphpg" => f.h_rel = FrameRel::Page,
            "tposx" | "tposnegx" => f.h = FrameH::At(v),
            "tposxl" => f.h = FrameH::Left,
            "tposxc" => f.h = FrameH::Center,
            "tposxr" => f.h = FrameH::Right,
            "tposxi" => f.h = FrameH::Inside,
            "tposxo" => f.h = FrameH::Outside,
            "tpvpara" => f.v_rel = FrameRel::Column,
            "tpvmrg" => f.v_rel = FrameRel::Margin,
            "tpvpg" => f.v_rel = FrameRel::Page,
            "tposy" | "tposnegy" => f.v = FrameV::At(v),
            "tposyil" => f.v = FrameV::InLine,
            "tposyt" => f.v = FrameV::Top,
            "tposyc" => f.v = FrameV::Center,
            "tposyb" => f.v = FrameV::Bottom,
            "tdfrmtxtLeft" => f.from_text.left = v.max(0),
            "tdfrmtxtTop" => f.from_text.top = v.max(0),
            "tdfrmtxtRight" => f.from_text.right = v.max(0),
            _ => f.from_text.bottom = v.max(0),
        }
        true
    }

    /// Take a word of the definition. False if it is not one.
    fn word(&mut self, w: &str, v: i32) -> bool {
        if self.float_word(w, v) {
            return true;
        }
        let style = match w {
            "brdrs" => Some(BorderStyle::Single),
            "brdrth" => Some(BorderStyle::Thick),
            "brdrdb" => Some(BorderStyle::Double),
            "brdrdot" => Some(BorderStyle::Dotted),
            "brdrdash" => Some(BorderStyle::Dashed),
            "brdrhair" => Some(BorderStyle::Hairline),
            "brdrnil" | "brdrnone" => Some(BorderStyle::None),
            _ => super::thin_thick_style(w),
        };
        if let Some(style) = style
            && let Some(line) = self.line()
        {
            line.style = style;
            return true;
        }
        if w == "brdrw"
            && let Some(line) = self.line()
        {
            line.set_width((f64::from(v) * 0.4).round() as i32);
            return true;
        }
        match w {
            // RTF stores the half-gap; the model stores both sides.
            "trgaph" => self.gap = v.clamp(0, 1000) * 2,
            "trpaddl" => self.padding.sides[0] = Some(v.clamp(0, 1000)),
            "trpaddr" => self.padding.sides[1] = Some(v.clamp(0, 1000)),
            "trpaddfl" => self.padding.units[0] = v,
            "trpaddfr" => self.padding.units[1] = v,
            "trpaddt" => self.padding.sides[2] = Some(v.clamp(0, 1000)),
            "trpaddb" => self.padding.sides[3] = Some(v.clamp(0, 1000)),
            "trpaddft" => self.padding.units[2] = v,
            "trpaddfb" => self.padding.units[3] = v,
            // Word has a cell's left and top the other way round from
            // their names: `\clpadt` is the left and `\clpadl` the top.
            "clpadt" => self.cell_padding.sides[0] = Some(v.clamp(0, 1000)),
            "clpadr" => self.cell_padding.sides[1] = Some(v.clamp(0, 1000)),
            "clpadl" => self.cell_padding.sides[2] = Some(v.clamp(0, 1000)),
            "clpadb" => self.cell_padding.sides[3] = Some(v.clamp(0, 1000)),
            "clpadft" => self.cell_padding.units[0] = v,
            "clpadfr" => self.cell_padding.units[1] = v,
            "clpadfl" => self.cell_padding.units[2] = v,
            "clpadfb" => self.cell_padding.units[3] = v,
            "trleft" => {
                self.left = v;
                self.edge = v;
            }
            "trrh" => {
                self.height = match v {
                    0 => RowHeight::Auto,
                    v if v < 0 => RowHeight::Exactly(-v),
                    v => RowHeight::AtLeast(v),
                }
            }
            "trhdr" => self.header = true,
            "trkeep" => self.keep_whole = true,
            "trql" => self.align = Align::Left,
            "trqc" => self.align = Align::Center,
            "trqr" => self.align = Align::Right,
            "clvertalt" => self.cell.valign = quill_core::props::VAlign::Top,
            "clvertalc" => self.cell.valign = quill_core::props::VAlign::Center,
            "clvertalb" => self.cell.valign = quill_core::props::VAlign::Bottom,
            "clvmgf" => self.cell.vmerge = quill_core::props::VMerge::Restart,
            "clvmrg" => self.cell.vmerge = quill_core::props::VMerge::Continue,
            "clhidemark" => self.cell.hide_mark = true,
            "trbrdrt" => self.border = Some(4),
            "trbrdrb" => self.border = Some(5),
            "trbrdrl" => self.border = Some(6),
            "trbrdrr" => self.border = Some(7),
            // The lines between cells are each cell's own.
            "trbrdrh" | "trbrdrv" => self.border = None,
            "trspdl" => self.spacing[0] = v,
            "trspdt" => self.spacing[1] = v,
            "trspdr" => self.spacing[2] = v,
            "trspdb" => self.spacing[3] = v,
            "trspdfl" => self.spacing_units[0] = v,
            "trspdft" => self.spacing_units[1] = v,
            "trspdfr" => self.spacing_units[2] = v,
            "trspdfb" => self.spacing_units[3] = v,
            "clbrdrt" => self.border = Some(0),
            "clbrdrb" => self.border = Some(1),
            "clbrdrl" => self.border = Some(2),
            "clbrdrr" => self.border = Some(3),
            // In hundredths of a percent; folded into the color at `\cellx`.
            "clshdng" => self.shd_tenths = (v / 10).clamp(0, 1000) as u16,
            "cellx" => {
                if self.cells.len() < MAX_TABLE_ENTRIES {
                    // The model has one symmetric inset for the whole row.
                    // Keep enough room for either side; a cell's own
                    // padding is kept with the cell.
                    let inset = (0..2)
                        .map(|side| self.padding.side(side).unwrap_or(self.gap / 2))
                        .max()
                        .unwrap_or(0);
                    self.widest_padding = Some(self.widest_padding.unwrap_or(0).max(inset));
                    let mut cell = std::mem::take(&mut self.cell);
                    cell.shading_color =
                        quill_core::props::shading_fill(self.shd_tenths, cell.shading_color);
                    self.shd_tenths = 0;
                    cell.pad = quill_core::CellPad {
                        left: self.cell_padding.side(0),
                        right: self.cell_padding.side(1),
                        top: self.cell_padding.side(2),
                        bottom: self.cell_padding.side(3),
                    };
                    cell.width = (v - self.edge).max(quill_core::props::MIN_CELL_TEXT);
                    self.cells.push(cell);
                }
                self.edge = v;
                self.border = None;
                self.cell_padding = Padding::default();
            }
            _ => return false,
        }
        true
    }

    /// The line being defined: one of the cell's, or of the table's
    /// outline.
    fn line(&mut self) -> Option<&mut BorderLine> {
        let edge = self.border?;
        let b = if edge < 4 {
            &mut self.cell.borders
        } else {
            &mut self.outline
        };
        Some(match edge % 4 {
            0 => &mut b.top,
            1 => &mut b.bottom,
            2 => &mut b.left,
            _ => &mut b.right,
        })
    }

    /// The color of the line being defined.
    fn set_color(&mut self, color: Rgb) {
        if let Some(line) = self.line() {
            line.color = color;
        }
    }

    /// The row's cell spacing in twips, from the sides given in twips.
    fn cell_spacing(&self) -> i32 {
        (0..4)
            .filter(|&i| self.spacing_units[i] == 3)
            .map(|i| self.spacing[i])
            .max()
            .unwrap_or(0)
            .clamp(0, quill_core::props::MAX_CELL_SPACING)
    }

    /// The row, once its cells have been read. None without any.
    fn finish(&mut self) -> Option<RowProps> {
        let done = std::mem::replace(self, StdRow::start());
        if done.cells.is_empty() {
            return None;
        }
        let gap = done.widest_padding.map_or(done.gap, |inset| inset * 2);
        let cell_spacing = done.cell_spacing();
        Some(RowProps {
            repeat_header: done.header,
            keep_whole: done.keep_whole,
            alt: None,
            float: done.float,
            cell_spacing,
            // Without spacing the cells along the edge carry the outline.
            outline: if cell_spacing > 0 {
                done.outline
            } else {
                Borders::default()
            },
            cells: done.cells,
            gap,
            indent: done.left + gap / 2,
            height: done.height,
            align: done.align,
            // The row's own top and bottom padding. A Quill file's
            // `\quillpad` replaces this with the exact values.
            spacing: quill_core::props::TableSpacing {
                pad_top: done.padding.side(2).unwrap_or(0),
                pad_bottom: done.padding.side(3).unwrap_or(0),
                ..Default::default()
            },
            word: 0,
            table_word: 0,
        })
    }
}

/// A row's padding and spacing, from what Quill writes after `\\quillrow`:
/// the padding above and below, the room above and below the table, then
/// for each cell its own left, top, right and bottom ("-" for the table's).
/// A damaged value leaves the row as it was.
fn apply_pad_data(row: &mut RowProps, data: &str) {
    let mut parts = data.split('|');
    let head: Vec<i32> = parts
        .next()
        .unwrap_or("")
        .split(',')
        .filter_map(|v| v.parse().ok())
        .collect();
    if let [top, bottom, before, after] = head[..] {
        row.spacing = quill_core::props::TableSpacing {
            pad_top: top.max(0),
            pad_bottom: bottom.max(0),
            before: before.max(0),
            after: after.max(0),
        };
    }
    for (cell, part) in row.cells.iter_mut().zip(parts) {
        let sides: Vec<Option<i32>> = part
            .split(',')
            .map(|v| v.parse::<i32>().ok().map(|t| t.max(0)))
            .collect();
        if let [left, top, right, bottom] = sides[..] {
            cell.pad = quill_core::CellPad {
                left,
                top,
                right,
                bottom,
            };
        }
    }
}

fn parse_row_data(data: &str) -> Option<RowProps> {
    let mut parts = data.split('|');
    let head: Vec<i32> = parts
        .next()?
        .split(',')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    if head.len() != 5 {
        return None;
    }
    let height = match head[2] {
        0 => RowHeight::Auto,
        1 => RowHeight::AtLeast(head[3].max(0)),
        2 => RowHeight::Exactly(head[3].max(0)),
        _ => return None,
    };
    let align = match head[4] {
        0 => Align::Left,
        1 => Align::Center,
        2 => Align::Right,
        _ => return None,
    };
    let mut cells = Vec::new();
    for part in parts {
        if cells.len() >= MAX_TABLE_ENTRIES {
            return None;
        }
        // An optional colon suffix holds the solid fill; a semicolon
        // before it holds the five lines' colors. Older rows omit both.
        let (part, widths) = part.split_once('!').unwrap_or((part, ""));
        let widths: Vec<u8> = widths.split(',').filter_map(|w| w.parse().ok()).collect();
        let (part, fill) = part.split_once(':').unwrap_or((part, ""));
        let shading_color = fill.parse::<u32>().ok().map(|c| Rgb(c & 0xFF_FFFF));
        let (part, colors) = part.split_once(';').unwrap_or((part, ""));
        let colors: Vec<u32> = colors.split(',').filter_map(|c| c.parse().ok()).collect();
        let v: Vec<i32> = part
            .split(',')
            .map(str::parse)
            .collect::<Result<_, _>>()
            .ok()?;
        // A 13th number, written only when not Top, is the vertical
        // alignment; a 14th, the vertical merge.
        if !(12..=14).contains(&v.len()) || v[0] < 0 {
            return None;
        }
        let mut borders = quill_core::props::Borders {
            shadow: v[1] != 0,
            ..Default::default()
        };
        for (line, pair) in [
            (&mut borders.top, &v[2..4]),
            (&mut borders.bottom, &v[4..6]),
            (&mut borders.left, &v[6..8]),
            (&mut borders.right, &v[8..10]),
            (&mut borders.between, &v[10..12]),
        ] {
            line.style = parse_border_style(pair[0])?;
            line.space = pair[1];
        }
        for (line, color) in [
            &mut borders.top,
            &mut borders.bottom,
            &mut borders.left,
            &mut borders.right,
            &mut borders.between,
        ]
        .into_iter()
        .zip(colors)
        {
            line.color = Rgb(color & 0xFF_FFFF);
        }
        for (line, width) in [
            &mut borders.top,
            &mut borders.bottom,
            &mut borders.left,
            &mut borders.right,
            &mut borders.between,
        ]
        .into_iter()
        .zip(widths)
        {
            line.width = width.min(quill_core::props::BorderLine::MAX_WIDTH);
        }
        cells.push(CellProps {
            pad: Default::default(),
            hide_mark: false,
            width: v[0],
            diagonal_down: Default::default(),
            diagonal_up: Default::default(),
            shading_color,
            borders,
            valign: match v.get(12) {
                Some(1) => quill_core::props::VAlign::Center,
                Some(2) => quill_core::props::VAlign::Bottom,
                _ => quill_core::props::VAlign::Top,
            },
            vmerge: match v.get(13) {
                Some(1) => quill_core::props::VMerge::Restart,
                Some(2) => quill_core::props::VMerge::Continue,
                _ => quill_core::props::VMerge::None,
            },
            word: 0,
        });
    }
    if cells.is_empty() {
        return None;
    }
    Some(RowProps {
        repeat_header: false,
        cells,
        gap: head[0].max(0),
        indent: head[1],
        height,
        align,
        spacing: Default::default(),
        keep_whole: false,
        alt: None,
        float: None,
        cell_spacing: 0,
        outline: Default::default(),
        word: 0,
        table_word: 0,
    })
}

/// Bytes 0x80-0xFF in the Mac Roman character set.
pub(crate) const MAC_ROMAN: [char; 128] = [
    'Ä', 'Å', 'Ç', 'É', 'Ñ', 'Ö', 'Ü', 'á', 'à', 'â', 'ä', 'ã', 'å', 'ç', 'é', 'è', 'ê', 'ë', 'í',
    'ì', 'î', 'ï', 'ñ', 'ó', 'ò', 'ô', 'ö', 'õ', 'ú', 'ù', 'û', 'ü', '†', '°', '¢', '£', '§', '•',
    '¶', 'ß', '®', '©', '™', '´', '¨', '≠', 'Æ', 'Ø', '∞', '±', '≤', '≥', '¥', 'µ', '∂', '∑', '∏',
    'π', '∫', 'ª', 'º', 'Ω', 'æ', 'ø', '¿', '¡', '¬', '√', 'ƒ', '≈', '∆', '«', '»', '…', '\u{A0}',
    'À', 'Ã', 'Õ', 'Œ', 'œ', '\u{2013}', '\u{2014}', '“', '”', '‘', '’', '÷', '◊', 'ÿ', 'Ÿ', '⁄',
    '€', '‹', '›', 'ﬁ', 'ﬂ', '‡', '·', '‚', '„', '‰', 'Â', 'Ê', 'Á', 'Ë', 'È', 'Í', 'Î', 'Ï', 'Ì',
    'Ó', 'Ô', '\u{F8FF}', 'Ò', 'Ú', 'Û', 'Ù', 'ı', 'ˆ', '˜', '¯', '˘', '˙', '˚', '¸', '˝', '˛',
    'ˇ',
];

/// Bytes 0x80-0x9F in Windows-1252, which differ from Latin-1.
pub(crate) const CP1252: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž', '\u{8F}',
    '\u{90}', '‘', '’', '“', '”', '•', '\u{2013}', '\u{2014}', '˜', '™', 'š', '›', 'œ', '\u{9D}',
    'ž', 'Ÿ',
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::numbered_paragraphs;

    #[test]
    fn many_character_styles_read_quickly() {
        // Found by fuzzing: an .odt file with 8,400 character styles took 45
        // seconds, because each new name was checked against every style
        // before it. Every reader that defines character styles did that.
        let mut rtf = String::from("{\\rtf1{\\stylesheet");
        for n in 0..60_000 {
            rtf.push_str(&format!("{{\\*\\cs{n} Style {n};}}"));
        }
        // The same name again in other case is a duplicate, not a new style.
        rtf.push_str("{\\*\\cs60000 STYLE 7;}}x}");
        let started = std::time::Instant::now();
        let doc = read(rtf.as_bytes()).unwrap();
        assert_eq!(doc.styles.characters.len(), 60_001);
        assert_eq!(doc.styles.find_character("style 59999"), Some(60_000));
        // Over a minute before, in a debug build; about a second now.
        assert!(started.elapsed() < std::time::Duration::from_secs(20));
    }

    #[test]
    fn a_late_style_sheet_does_not_take_the_text_character_style() {
        // Found by fuzzing: body text in a character style with bold of its
        // own, then a style sheet. The paragraph style made there took the
        // character style and its overrides. Pasted into another document,
        // that number meant nothing, and a .qwp save could not keep them.
        let rtf = b"{\\rtf{\\stylesheet{\\cs63 Strong;}}\\cs63\\b x{\\stylesheet{}Late}\\pard y}";
        let mut doc = read(rtf).unwrap();
        doc.keep_in_bounds();
        let late = doc.styles.find("Late").unwrap();
        let chp = doc.styles.get(late).chp;
        assert_eq!((chp.character_style, chp.direct_format), (0, 0));
    }

    #[test]
    fn refuses_broken_escapes_and_binary_data() {
        for bad in [
            b"}{\\rtf1 x}".as_slice(),
            b"{\\rtf1 \\'a}".as_slice(),
            b"{\\rtf1 \\'zz}".as_slice(),
            b"{\\rtf1 \\bin4 ab}".as_slice(),
            b"{\\rtf1 \\bin-4 ab}".as_slice(),
        ] {
            assert!(read(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn tolerates_what_word_tolerates() {
        // Cut off, trailing data, a stray brace and oversized numbers all
        // keep the text, as Word does.
        for (rtf, text) in [
            (b"{\\rtf1 unclosed".as_slice(), "unclosed"),
            (b"{\\rtf1 x}}".as_slice(), "x"),
            (b"{\\rtf1 trailing}junk".as_slice(), "trailing"),
            (b"{\\rtf1 cut\\".as_slice(), "cut"),
            (b"{\\rtf1 \\fs999999999999999999999 x}".as_slice(), "x"),
            (
                b"{\\rtf1{\\*\\rsidtbl \\rsid12810266}\\pard\\insrsid13321744 y\\par}".as_slice(),
                "y",
            ),
        ] {
            let doc = read(rtf).unwrap_or_else(|e| panic!("{rtf:?}: {e}"));
            assert_eq!(doc.main.paras[0].text, text, "{rtf:?}");
        }
    }

    #[test]
    fn page_date_and_time_fields_become_quills_and_others_keep_their_text() {
        let (doc, report) = read_reported(
            br"{\rtf1 {\field{\*\fldinst { PAGE \\* MERGEFORMAT }}{\fldrslt 7}} {\field{\*\fldinst AUTHOR}{\fldrslt Ada}} \chdate {\field{\*\fldinst MACROBUTTON NoMacro [Name]}{\fldrslt }}\par}",
        )
        .unwrap();
        assert_eq!(doc.main.paras[0].text, "\u{E000} Ada \u{E001}[Name]");
        assert_eq!(report.notes(), [notes::FIELDS]);
    }

    #[test]
    fn page_fields_without_cached_results_stay_live_through_rtf() {
        let doc = read(
            br"{\rtf1{\footer Footer {\field{\*\fldinst PAGE}} of {\field{\*\fldinst NUMPAGES}}\par}Body {\field{\*\fldinst { PAGE \\* MERGEFORMAT }}}{\field\fldlock{\*\fldinst PAGE}} {\field{\*\fldinst PAGE}{\fldrslt 27}}\par}",
        )
        .unwrap();
        let page = chars::FIELD_PAGE;
        let pages = chars::FIELD_PAGES;
        assert_eq!(doc.main.paras[0].text, format!("Body {page} {page}"));
        let footer = |doc: &Document| {
            doc.headers[quill_core::StoryId::Footer.header_index()].paras[0]
                .text
                .clone()
        };
        assert_eq!(footer(&doc), format!("Footer {page} of {pages}"));
        let reopened = read(&crate::rtf::write(&doc)).unwrap();
        assert_eq!(reopened.main.paras[0].text, doc.main.paras[0].text);
        assert_eq!(footer(&reopened), footer(&doc));
    }

    #[test]
    fn page_fields_in_header_variants_inherit_from_the_previous_section() {
        use quill_core::StoryId::{EvenFooter, EvenHeader, FirstFooter, Footer, Header};

        let doc = read(
            br"{\rtf1\facingp\sectd\titlepg
{\headerr Odd header \chpgn\par}{\footerl Even footer \chpgn\par}
{\footerf First footer \chpgn\par}{\footerr Odd footer \chpgn\par}
Section one\sect\sectd\titlepg
{\headerl New even header \chpgn\par}{\footerf New first footer \chpgn\par}
Section two\sect\sectd\titlepg
Section three\sect
{\headerr New odd header \chpgn\par}{\footerr \par}
Section four\par}",
        )
        .unwrap();
        let rtf = read(&crate::rtf::write(&doc)).unwrap();
        let docx = crate::docx::read(&crate::docx::write(&doc, 1_760_000_000)).unwrap();
        for saved in [&doc, &rtf, &docx] {
            assert!(saved.props.even_odd_headers);
            assert!(!saved.has_own_headers(2));
            let page = chars::FIELD_PAGE;
            for (section, id, text) in [
                (0, FirstFooter, format!("First footer {page}")),
                (1, FirstFooter, format!("New first footer {page}")),
                (2, FirstFooter, format!("New first footer {page}")),
                (3, FirstFooter, format!("New first footer {page}")),
                (3, Header, format!("New odd header {page}")),
                (3, EvenHeader, format!("New even header {page}")),
                (3, EvenFooter, format!("Even footer {page}")),
                (3, Footer, String::new()),
            ] {
                assert_eq!(saved.header_story(section, id).paras[0].text, text);
            }
        }
    }

    #[test]
    fn bytes_follow_their_font_s_character_set_and_the_document_s_code_page() {
        let doc = read(
            br"{\rtf1\ansi\ansicpg1251\deff0{\fonttbl{\f0 Arial;}{\f1\fcharset161 Arial Greek;}}\'c0 {\f1 \'f0}\par}",
        )
        .unwrap();
        assert_eq!(doc.main.paras[0].text, "\u{410} \u{3C0}");
    }

    #[test]
    fn a_style_based_on_itself_keeps_its_font_through_docx() {
        let doc = read(
            br"{\rtf1\ansi\deff0{\fonttbl{\f0 Arial;}{\f1 Symbol;}}{\stylesheet{\s0 Normal;}{\s5\sbasedon5\f1 Loop;}}\pard\s5\f1 abc\par}",
        )
        .unwrap();
        let id = doc.main.paras[0].pap.style;
        assert_eq!(doc.styles.get(id).based_on, Some(0));
        let back = crate::docx::read(&crate::docx::write(&doc, 0)).unwrap();
        let st = back.styles.get(back.main.paras[0].pap.style);
        assert_eq!(
            (st.name.as_str(), back.font_name(st.chp.font)),
            ("Loop", "Symbol")
        );
    }

    #[test]
    fn a_symbol_font_s_bytes_stay_its_own_codes() {
        let doc = read(
            br"{\rtf1\ansi\deff0{\fonttbl{\f0 Arial;}{\f1\fcharset2 Wingdings;}}\'95{\f1 \'95J}\par}",
        )
        .unwrap();
        // Windows Latin makes \'95 a bullet, but in Wingdings it is code 95.
        assert_eq!(doc.main.paras[0].text, "\u{2022}\u{95}J");
        let chp = doc.main.paras[0].chp_of_char('\u{2022}'.len_utf8());
        assert_eq!(doc.font_name(chp.font), "Wingdings");
    }

    #[test]
    fn a_font_table_names_stand_ins() {
        // As Word writes them, beside a font without one.
        let doc = read(br"{\rtf1\ansi{\fonttbl{\f0\fnil{\*\panose 02}My Mono{\*\falt Courier New};}{\f1 Arial;}{\f2 Caf\'e9{\*\falt \u26126?};}}{\f0 x}{\f1 y}\par}").unwrap();
        let name = |at| doc.font_name(doc.main.paras[0].chp_of_char(at).font);
        assert_eq!((name(0), name(1)), ("My Mono", "Arial"));
        assert_eq!(
            doc.font_alternates.into_iter().collect::<Vec<_>>(),
            [
                ("caf\u{e9}".to_string(), "\u{660e}".to_string()),
                ("my mono".to_string(), "Courier New".to_string())
            ]
        );
    }

    #[test]
    fn font_names_with_semicolons_controls_and_other_scripts_survive_saving() {
        let mut doc = quill_core::text::from_plain_text("x");
        let font = doc.font_id("Times New Roman;Serif");
        doc.main.paras[0].runs[0].chp.font = font;
        let back = read(&crate::rtf::write(&doc)).unwrap();
        let chp = back.main.paras[0].chp_of_char(0);
        assert_eq!(back.font_name(chp.font), "Times New Roman;Serif");
        let mut doc = quill_core::text::from_plain_text("x");
        doc.main.paras[0].runs[0].chp.font = doc.font_id("Wingdi\nngs");
        let back = read(&crate::rtf::write(&doc)).unwrap();
        let chp = back.main.paras[0].chp_of_char(0);
        assert_eq!(back.font_name(chp.font), "Wingdi\nngs");
        let mut doc = quill_core::text::from_plain_text("x");
        doc.main.paras[0].runs[0].chp.font = doc.font_id("ＭＳ 明朝");
        let back = read(&crate::rtf::write(&doc)).unwrap();
        let chp = back.main.paras[0].chp_of_char(0);
        assert_eq!(back.font_name(chp.font), "ＭＳ 明朝");
        // Older files still list several fonts in one group.
        let old = read(br"{\rtf1{\fonttbl{\f0 Arial;\f1 Courier;}}{\f1 y}\par}").unwrap();
        let chp = old.main.paras[0].chp_of_char(0);
        assert_eq!(old.font_name(chp.font), "Courier");
    }

    #[test]
    fn rows_from_other_programs_keep_cell_widths_alignment_borders_and_shading() {
        use quill_core::props::VAlign;
        let rtf = br"{\rtf1 \trowd\trgaph108\trleft-108\clvertalc\clbrdrt\brdrs\clbrdrb\brdrth\clshdng5000\cellx3000\clvertalb\cellx7000 \pard\intbl a\cell b\cell\row \pard end\par}";
        let doc = read(rtf).unwrap();
        let row = quill_core::table::row_at(&doc.main.paras, 0).unwrap();
        let p = quill_core::table::row_props(&doc.main.paras, &row, 9000);
        assert_eq!(p.cells.len(), 2);
        assert_eq!((p.cells[0].width, p.cells[1].width), (3108, 4000));
        assert_eq!(p.gap, 216);
        assert_eq!(p.indent, 0);
        assert_eq!(p.cells[0].valign, VAlign::Center);
        assert_eq!(p.cells[1].valign, VAlign::Bottom);
        assert_eq!(p.cells[0].borders.top.style, BorderStyle::Single);
        assert_eq!(p.cells[0].borders.bottom.style, BorderStyle::Thick);
        assert_eq!(p.cells[0].borders.left.style, BorderStyle::None);
        assert_eq!(p.cells[0].shading_color, Some(Rgb(0x808080)));
        assert_eq!(p.cells[1].shading_color, None);
        // The paragraph after the row did not take the cell borders.
        let last = doc.main.paras.last().unwrap();
        assert!(last.pap.borders.is_none());
    }

    #[test]
    fn rows_from_other_programs_keep_top_and_bottom_padding() {
        let rtf = br"{\rtf1 \trowd\trgaph108\trpaddt72\trpaddft3\trpaddb144\trpaddfb3\cellx3000 \pard\intbl a\cell\row \trowd\trpaddt72\trpaddft0\cellx3000 \pard\intbl b\cell\row}";
        let doc = read(rtf).unwrap();
        let rows = quill_core::table::table_rows(&doc.main.paras, 0);
        let props = |i: usize| quill_core::table::row_props(&doc.main.paras, &rows[i], 9000);
        let first = props(0).spacing;
        assert_eq!((first.pad_top, first.pad_bottom), (72, 144));
        // A unit of 0 means the padding is not set.
        assert_eq!(props(1).spacing.pad_top, 0);
    }

    #[test]
    fn a_cell_s_own_padding_reads_as_word_means_it() {
        // Word reads these as left 720, top 1440, bottom 288 and right 144.
        let rtf = br"{\rtf1 \trowd\trgaph108\clpadt720\clpadft3\clpadl1000\clpadfl3\clpadb288\clpadfb3\clpadr144\clpadfr3\cellx4000\cellx8000 \pard\intbl a\cell b\cell\row}";
        let doc = read(rtf).unwrap();
        let rows = quill_core::table::table_rows(&doc.main.paras, 0);
        let row = quill_core::table::row_props(&doc.main.paras, &rows[0], 9000);
        assert_eq!(
            row.cells[0].pad,
            quill_core::CellPad {
                left: Some(720),
                top: Some(1000),
                bottom: Some(288),
                right: Some(144),
            }
        );
        // The next cell has the table's, and the row is not inset for the
        // first cell's.
        assert_eq!(row.cells[1].pad, quill_core::CellPad::default());
        assert_eq!(row.gap, 216);
    }

    #[test]
    fn tables_in_headers_and_notes_keep_their_rows() {
        use quill_core::{Position, StoryId};
        let mut doc = quill_core::text::from_plain_text("Body");
        doc.insert_table(StoryId::Header, Position::new(0, 0), 2, 3, 1500);
        let rows = |d: &Document| -> Vec<quill_core::RowProps> {
            d.story(StoryId::Header)
                .paras
                .iter()
                .filter_map(|p| p.row.as_deref().cloned())
                .collect()
        };
        assert_eq!(rows(&doc).len(), 2);
        let back = read(&crate::rtf::write(&doc)).unwrap();
        assert_eq!(rows(&back), rows(&doc));
    }

    #[test]
    fn colors_in_headers_and_semicolons_in_style_names_survive_saving() {
        use quill_core::{CharProps, Position, StoryId};
        let mut doc = quill_core::text::from_plain_text("Body");
        let red = CharProps {
            color: Rgb(0xC00000),
            ..Default::default()
        };
        doc.insert_text(StoryId::Header, Position::new(0, 0), "Gray", red);
        let mut style = doc.styles.styles[0].clone();
        style.name = "Closing;signatures".into();
        style.builtin = false;
        style.pap.style = doc.styles.styles.len() as u16;
        doc.styles.styles.push(style);
        let back = read(&crate::rtf::write(&doc)).unwrap();
        let header = &back.story(StoryId::Header).paras[0];
        assert_eq!(header.chp_of_char(0).color, Rgb(0xC00000));
        assert!(back.styles.find("Closing;signatures").is_some());
    }

    #[test]
    fn emoji_and_other_characters_beyond_u_ffff_survive_saving() {
        let doc = quill_core::text::from_plain_text("Launch \u{1F680} and \u{20BB7}");
        let back = read(&crate::rtf::write(&doc)).unwrap();
        assert_eq!(back.main.paras[0].text, "Launch \u{1F680} and \u{20BB7}");
    }

    #[test]
    fn a_starred_footnote_as_libreoffice_writes_it_is_read() {
        let doc =
            read(br"{\rtf1 See{\super\chftn{\*\footnote\chftn\pard\plain Note text.}} here\par}")
                .unwrap();
        assert_eq!(
            doc.main.paras[0].text,
            format!("See{} here", chars::FOOTNOTE)
        );
        assert!(doc.notes.paras[0].text.ends_with("Note text."));
    }

    #[test]
    fn a_note_mark_whose_note_never_comes_gets_an_empty_note() {
        let doc = read(br"{\rtf1 See\chftn  here\chatn\par}").unwrap();
        let id = |c: char| {
            let p = &doc.main.paras[0];
            p.chp_of_char(p.text.find(c).unwrap()).object
        };
        assert!(doc.note_ranges().contains_key(&id(chars::FOOTNOTE)));
        assert!(doc.annotation_ranges().contains_key(&id(chars::ANNOTATION)));
    }

    #[test]
    fn a_custom_footnote_mark_can_run_straight_into_the_note() {
        let doc = read(br"{\rtf1 Text.{\footnote .See page 4.}\par}").unwrap();
        let p = &doc.main.paras[0];
        assert_eq!(p.text, format!("Text{}", chars::FOOTNOTE));
        let id = p.chp_of_char(4).object;
        assert_eq!(doc.note_marks.get(&id).map(String::as_str), Some("."));
        assert!(doc.notes.paras[0].text.ends_with("See page 4."));
    }

    #[test]
    fn frames_keep_what_they_are_placed_from() {
        use quill_core::FrameRel;
        let doc = read(br"{\rtf1\pard\pvpara\posy100 a\par\pard\pvpg\posy100 b\par}").unwrap();
        let rel = |d: &Document, i: usize| d.main.paras[i].pap.frame.unwrap().v_rel;
        assert_eq!(rel(&doc, 0), FrameRel::Column);
        assert_eq!(rel(&doc, 1), FrameRel::Page);
        let back = read(&crate::rtf::write(&doc)).unwrap();
        assert_eq!(rel(&back, 0), FrameRel::Column);
        assert_eq!(rel(&back, 1), FrameRel::Page);
    }

    #[test]
    fn locked_fields_keep_their_text_and_quill_s_fields_save_as_rtf_s_own() {
        let doc = read(
            br#"{\rtf1{\field\fldlock{\*\fldinst DATE}{\fldrslt 1/2/03}} {\field{\*\fldinst DATE}{\fldrslt 1/2/03}} {\field{\*\fldinst DATE \\@ "d MMMM"}{\fldrslt 2 January}}\par}"#,
        )
        .unwrap();
        let date = chars::FIELD_DATE;
        assert_eq!(doc.main.paras[0].text, format!("1/2/03 {date} 2 January"));
        let mut doc = Document::new();
        let chp = doc.main.paras[0].chp_of_char(0);
        doc.main.paras[0].insert(
            0,
            &format!("{}{}{}", chars::FIELD_PAGE, date, chars::FIELD_TIME),
            chp,
        );
        let rtf = String::from_utf8(crate::rtf::write(&doc)).unwrap();
        assert!(rtf.contains(r"\chpgn \chdate \chtime "), "{rtf}");
        assert_eq!(
            read(rtf.as_bytes()).unwrap().main.paras[0].text,
            doc.main.paras[0].text
        );
    }

    #[test]
    fn equations_are_read_as_linear_text() {
        let (doc, report) = read_reported(
            br"{\rtf1 Area {\mmath{\*\moMathPara{\*\moMath{\mr\msty2 A=\u960\'3f}{\msSup{\msSupPr{\mctrlPr\f0 }}{\me{\mr r}}{\msup{\mr\msty0 2}}}{\md{\mdPr{\mbegChr [}{\mendChr ]}}{\me{\mf{\mnum{\mr a+b}}{\mden{\mr 2}}}}}}}} done\par}",
        )
        .unwrap();
        let p = &doc.main.paras[0];
        assert_eq!(p.text, "Area A = \u{3C0}r2[(a+b)/2] done");
        let two = p.text.find("r2").unwrap() + 1;
        assert_eq!(p.chp_of_char(two).script, quill_core::Script::Super);
        assert_eq!(report.notes(), [notes::EQUATIONS]);
    }

    #[test]
    fn list_numbers_stay_as_text_and_deleted_text_stays_a_tracked_change() {
        let (doc, report) = read_reported(
            br"{\rtf1{\*\revtbl{Unknown;}{Ada Lovelace;}}{\listtext 1.\tab}First {\deleted\revauthdel1\revdttmdel1803117824 gone }kept\par{\listtext \'b7\tab}Dot\par}",
        )
        .unwrap();
        let p = &doc.main.paras[0];
        assert_eq!(p.text, "1.\tFirst gone kept");
        let gone = quill_core::revision::get(p.chp_of_char(9).rev).unwrap();
        let by = gone.deleted.as_ref().unwrap();
        assert_eq!(by.author, "Ada Lovelace");
        assert_eq!(by.date, crate::rtf::read::undttm(1803117824));
        assert!(by.date.starts_with("20"), "{}", by.date);
        assert_eq!(doc.main.paras[1].text, "•\tDot");
        assert_eq!(report.notes(), [notes::NUMBERING]);
    }

    const LIST_TABLE: &str = r"{\*\listtable{\list\listtemplateid-1\listhybrid{\listlevel\levelnfc0\levelnfcn0\leveljc0\leveljcn0\levelfollow0\levelstartat1{\leveltext\'02\'00.;}{\levelnumbers\'01;}\fi-360\li720\lin720 }{\listlevel\levelnfc4\levelnfcn4\leveljc0\leveljcn0\levelfollow0\levelstartat1{\leveltext\'04\'00.\'01);}{\levelnumbers\'01\'03;}\fi-360\li1440\lin1440 }{\listname ;}\listid7}{\list\listtemplateid-1\listsimple1{\listlevel\levelnfc23\levelnfcn23\leveljc0\leveljcn0\levelfollow1\levelstartat1{\leveltext\'01\u8226 ?;}{\levelnumbers;}\f1 \fi-360\li720\lin720 }{\listname ;}\listid9}}{\*\listoverridetable{\listoverride\listid7\listoverridecount0\ls1}{\listoverride\listid7\listoverridecount1{\lfolevel\listoverridestartat\levelstartat5}\ls2}{\listoverride\listid9\listoverridecount0\ls3}}";

    #[test]
    fn word_s_lists_are_lists_and_its_numbers_as_text_go() {
        // Word writes each number as text before the paragraph's own
        // \pard; a list Quill keeps takes it out again.
        let rtf = format!(
            r"{{\rtf1{{\fonttbl{{\f0 Times;}}{{\f1\fcharset2 Symbol;}}}}{LIST_TABLE}{{\listtext\pard\plain 1.\tab}}\pard\fi-360\li720\ls1\ilvl0 One\par{{\listtext\pard\plain 1.a)\tab}}\pard\ls1\ilvl1 Inner\par{{\listtext\pard\plain 2.\tab}}\pard\ls1 Two\par{{\listtext\pard\plain 5.\tab}}\pard\ls2 Restarted\par{{\listtext\pard\plain \'b7 }}\pard\ls3 Dot\par\pard Plain\par}}"
        );
        let (doc, report) = read_reported(rtf.as_bytes()).unwrap();
        assert_eq!(
            numbered_paragraphs(&doc),
            [
                "1.|One",
                "1.a)|Inner",
                "2.|Two",
                "5.|Restarted",
                "\u{2022}|Dot",
                "Plain"
            ]
        );
        assert!(report.notes().is_empty(), "{:?}", report.notes());
        let p = &doc.main.paras;
        assert_eq!(
            (p[1].pap.left, p[1].pap.first),
            (0, 0),
            "no indent of its own"
        );
        let levels = doc.styles.numbering.levels(3).unwrap();
        assert_eq!(levels[0].suffix, quill_core::numbering::LevelSuffix::Space);
        assert_eq!(levels[1].format, "none", "a simple list has one level");
        assert_eq!(
            doc.styles.numbering.definitions[1].kind,
            quill_core::numbering::ListKind::SingleLevel
        );
    }

    #[test]
    fn a_list_with_too_many_overrides_still_saves_and_reopens() {
        let level = r"{\lfolevel\listoverridestartat\levelstartat5}".repeat(12);
        let table = LIST_TABLE.replace(r"{\lfolevel\listoverridestartat\levelstartat5}", &level);
        let rtf = format!(r"{{\rtf1{table}\pard\ls2 One\par}}");
        let doc = read(rtf.as_bytes()).unwrap();
        assert_eq!(numbered_paragraphs(&doc), ["5.|One"]);
        crate::native::read(&crate::native::write(&doc, 0)).unwrap();
    }

    #[test]
    fn libreoffice_s_number_text_after_the_paragraph_s_list_keeps_the_list() {
        // LibreOffice writes \listtext after the paragraph's \ls, with a
        // \pard inside it.
        let rtf = format!(
            r"{{\rtf1{LIST_TABLE}\pard\plain \s0\li720\lin720{{\listtext\pard\plain  1.\tab}}\ilvl0\ls1 \fi-360\li720\lin720 One\par}}"
        );
        let doc = read(rtf.as_bytes()).unwrap();
        assert_eq!(numbered_paragraphs(&doc), ["1.|One"]);
    }

    #[test]
    fn a_note_inside_a_list_paragraph_does_not_take_its_number() {
        // The note's own paragraphs end before the list paragraph does.
        let rtf = format!(
            r"{{\rtf1{LIST_TABLE}{{\listtext\pard\plain 1.\tab}}\pard\ls1 One\chftn{{\footnote\pard\plain\chftn Note.\par}} more\par}}"
        );
        let doc = read(rtf.as_bytes()).unwrap();
        assert_eq!(
            numbered_paragraphs(&doc),
            ["1.|One\u{e003} more"],
            "{:?}",
            doc.main.paras[0].text
        );
    }

    #[test]
    fn a_list_number_open_across_a_paragraph_end_is_not_cut_in_the_next() {
        // Found by fuzzing: the number began in the first paragraph, and its
        // offset there fell inside the "\u{2122}" of the next, which panicked.
        // The group never closes, so all of the list paragraph is its number.
        let rtf = b"{\\rtf\\listtext\\p\xff\xff{\\listtext\\par}{0\\ls8\\listtable\n{\\list}\
            \\listoverridetable{\\listoverride\\t\\ls8}}\nra\x99";
        let doc = read(rtf).unwrap();
        let texts: Vec<&str> = doc.main.paras.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, ["\u{ff}\u{ff}", ""]);
        assert!(doc.main.paras[1].pap.list.is_some());
    }

    #[test]
    fn a_list_the_file_lacks_keeps_its_number_as_text() {
        let (doc, report) =
            read_reported(br"{\rtf1{\listtext\pard\plain 3.\tab}\pard\ls4 Three\par}").unwrap();
        assert_eq!(numbered_paragraphs(&doc), ["3.\tThree"]);
        assert!(doc.main.paras[0].pap.list.is_none());
        assert_eq!(report.notes(), [notes::NUMBERING]);
    }

    #[test]
    fn lists_save_as_rtf_lists_and_come_back_the_same() {
        let mut doc = Document::new();
        let normal = doc.styles.get(0).clone();
        doc.main.paras = ["One", "Inner", "Two", "Dot", "Again"]
            .iter()
            .map(|t| Paragraph::with_text(t, normal.chp, normal.pap.clone()))
            .collect();
        let main = quill_core::StoryId::Main;
        doc.toggle_list(main, 0, 2, false);
        doc.change_list_level(main, 1, 1, true);
        doc.toggle_list(main, 3, 3, true);
        doc.toggle_list(main, 4, 4, false);
        doc.restart_numbering(main, 4, Some(7));
        let before = numbered_paragraphs(&doc);
        assert_eq!(
            before,
            ["1.|One", "a.|Inner", "2.|Two", "\u{2022}|Dot", "7.|Again"]
        );
        let rtf = crate::rtf::write(&doc);
        let text = String::from_utf8_lossy(&rtf);
        // Programs without lists see the numbers as text.
        assert!(text.contains(r"{\listtext\pard\plain"), "{text}");
        let (back, report) = read_reported(&rtf).unwrap();
        assert!(report.notes().is_empty(), "{:?}", report.notes());
        assert_eq!(numbered_paragraphs(&back), before);
        let style = |d: &Document, i: usize| d.styles.get(d.main.paras[i].pap.style).name.clone();
        assert_eq!(style(&back, 0), "List Paragraph");
        for i in 0..5 {
            let (a, b) = (&doc.main.paras[i].pap, &back.main.paras[i].pap);
            assert_eq!((a.left, a.first), (b.left, b.first), "paragraph {i}");
        }
        // And again, unchanged.
        let again = read(&crate::rtf::write(&back)).unwrap();
        assert_eq!(numbered_paragraphs(&again), before);
    }

    #[test]
    fn packed_dates_go_both_ways() {
        let d = crate::rtf::write::dttm("2026-10-23T14:05:00Z");
        assert_eq!(undttm(d), "2026-10-23T14:05:00Z");
        assert_eq!(crate::rtf::write::dttm(""), 0);
        assert_eq!(undttm(0), "");
        assert_eq!(undttm(-1), "");
    }

    #[test]
    fn ids_keep_their_full_value_and_measurements_stay_in_range() {
        assert_eq!(parameter("listid", b"697112958"), Some(697112958));
        assert_eq!(parameter("styrsid", b"12810266"), Some(12810266));
        assert_eq!(parameter("fs", b"999999999999"), Some(MAX_PARAMETER_ABS));
        assert_eq!(parameter("li", b"-999999999999"), Some(-MAX_PARAMETER_ABS));
        assert_eq!(parameter("fs", b"-"), None);
    }

    #[test]
    fn refuses_excessive_nesting_and_control_words() {
        let mut deep = b"{\\rtf1 ".to_vec();
        deep.extend(std::iter::repeat_n(b'{', MAX_GROUP_DEPTH));
        deep.extend(std::iter::repeat_n(b'}', MAX_GROUP_DEPTH + 1));
        assert!(read(&deep).is_err());

        let mut word = b"{\\rtf1 \\".to_vec();
        word.extend(std::iter::repeat_n(b'a', MAX_CONTROL_WORD + 1));
        word.push(b'}');
        assert!(read(&word).is_err());
    }

    #[test]
    fn binary_picture_bytes_are_not_parsed_as_rtf_syntax() {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&2u32.to_be_bytes());
        png.extend_from_slice(&3u32.to_be_bytes());
        png.extend_from_slice(&[8, 2, 0, 0, 0]);
        png.extend_from_slice(b"{}\\!"); // ignored CRC bytes, deliberately RTF syntax
        let mut rtf = format!("{{\\rtf1{{\\pict\\pngblip\\bin{} ", png.len()).into_bytes();
        rtf.extend_from_slice(&png);
        rtf.extend_from_slice(b"}}");
        let doc = read(&rtf).unwrap();
        assert_eq!(doc.objects.len(), 1);
        assert_eq!(doc.picture(1).unwrap().data.as_ref(), png);
    }

    #[test]
    fn refuses_odd_or_invalid_picture_hex() {
        assert!(read(br"{\rtf1{\pict\pngblip 0}}").is_err());
        assert!(read(br"{\rtf1{\pict\pngblip xx}}").is_err());
    }

    #[test]
    fn damaged_inputs_return_instead_of_panicking() {
        let seed = br"{\rtf1\ansi{\fonttbl{\f0 Times;}}\deff0 Hello \b world\b0\par}";
        for cut in 0..seed.len() {
            let _ = read(&seed[..cut]);
        }
        for at in 0..seed.len() {
            for byte in [0, b'{', b'}', b'\\', 0xff] {
                let mut damaged = seed.to_vec();
                damaged[at] = byte;
                let _ = read(&damaged);
            }
        }
    }
}
