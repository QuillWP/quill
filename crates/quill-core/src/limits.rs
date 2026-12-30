//! The range of every measurement a document holds, kept to what Word
//! itself allows. A file or a paste can say anything, such as a margin of
//! two billion twips or margins wider than the page. Without these limits,
//! sums overflow and layout gets sizes nothing could show. Every reader
//! calls `Document::keep_in_bounds` on what it reads.

use crate::APP_NAME;
use crate::document::{DocumentProps, SectionProps};
use crate::para::Paragraph;
use crate::props::{
    Borders, CharProps, Frame, FrameH, FrameV, LineSpacing, ParaProps, RowHeight, RowProps, Twips,
};
use crate::{Document, Story};

/// 22 inches: Word's largest page, and its largest indent or spacing.
pub const MAX_LENGTH: Twips = 31_680;
/// 15 inches: the furthest a table can be indented, either way.
pub const MAX_TABLE_INDENT: Twips = 21_600;
/// The smallest page side.
pub const MIN_PAGE: Twips = 1440;
/// Margins always leave this much between them for text: half an inch.
pub const MIN_TEXT: Twips = 720;
/// Font sizes in half-points: 1 to 1638 points, as in Word.
pub const MIN_SIZE: u16 = 2;
pub const MAX_SIZE: u16 = 3276;
/// Word's most columns in a section.
pub const MAX_COLUMNS: u16 = 45;
/// Tables inside tables go this deep; anything deeper is flattened to it.
pub const MAX_TABLE_LEVEL: u8 = 5;
/// The longest font or style name kept, in characters: Word allows 255
/// for a style and far fewer for a font. A damaged file can have pages
/// of data where a name should be, and every run would repeat it.
pub const MAX_NAME: usize = 255;

/// The longest picture description (alt text) or caption kept, in
/// characters. Screen readers read a description whole, and a damaged file
/// can hold pages where a short line belongs.
pub const MAX_PICTURE_TEXT: usize = 1_000;

/// `text` cut to `MAX_PICTURE_TEXT` characters.
pub fn clip_picture_text(text: &mut String) {
    if let Some((at, _)) = text.char_indices().nth(MAX_PICTURE_TEXT) {
        text.truncate(at);
    }
}

/// `name` cut to `MAX_NAME` characters.
pub fn clip_name(name: &mut String) {
    if let Some((at, _)) = name.char_indices().nth(MAX_NAME) {
        name.truncate(at);
    }
}

/// The largest document Quill opens or saves, counting every story (main
/// text, notes, annotations, headers and footers): about 10,000 pages of
/// paragraphs, Word's own limit of 32 MB of text, and this many changes
/// of character formatting. Every format's reader takes anything this
/// size that Quill writes, so a document Quill opens can always be saved and
/// opened again.
pub const MAX_PARAGRAPHS: usize = 250_000;
pub const MAX_CHARACTERS: usize = 32 << 20;
pub const MAX_RUNS: usize = 1_000_000;
/// The most table cells across every row. Each cell ends in a paragraph of
/// its own, so a document within `MAX_PARAGRAPHS` never has more; a row's
/// settings can list cells without their paragraphs, though, and each
/// costs far more memory than the bytes that name it in a file.
pub const MAX_CELLS: usize = MAX_PARAGRAPHS;

/// The most picture files (each picture's own data, and its preview when it
/// has one) a document may use. Every one is an entry in a .qwp or .docx
/// archive, and the archive reader accepts 16,384 entries in all, which
/// leaves room for the document's other parts. Without this a document
/// could be built that saves but cannot be opened again.
pub const MAX_PICTURES: usize = 4_000;

/// The most encoded picture data a document may retain, originals and
/// previews together. Pictures can be compressed far more tightly in a ZIP
/// package than in memory; bounding their total keeps a small document from
/// expanding into hundreds of separate large allocations. This is also the
/// limit the Markdown reader has historically used for linked pictures.
pub const MAX_PICTURE_DATA_BYTES: usize = 256 << 20;

/// The most pixels Quill decodes for one picture, whether importing it or
/// drawing a PNG or JPEG it already holds.
pub const MAX_DECODED_PICTURE_PIXELS: u64 = 32_000_000;
/// The most sources a document's list holds, and the most citations in the
/// text. Each source and each citation is an entry in the saved file, and a
/// source's fields are cut to `MAX_SOURCE_FIELD` characters and its author
/// and editor lists to `MAX_SOURCE_NAMES` names, so a file made at these
/// limits stays far smaller than the text limit allows. Every format's
/// reader and the add and insert commands keep to them.
pub const MAX_SOURCES: usize = 20_000;
pub const MAX_CITATIONS: usize = 250_000;
/// The most sources one citation names.
pub const MAX_CITATION_ENTRIES: usize = 50;
pub const MAX_SOURCE_FIELD: usize = 4_096;
pub const MAX_SOURCE_NAMES: usize = 100;

/// The most bytes of settings from Word (`crate::word_settings`) a document's
/// text and tables may have. A set is held once however much text has it,
/// but a .docx writes it out each time.
pub const MAX_WORD_SETTINGS_BYTES: usize = 128 << 20;

/// The most header and footer stories a document may have: six for the
/// first section, and six for each later section with its own. A .docx
/// file writes each as a part, and each part that may show a picture
/// with a list of its own, so with `MAX_PICTURES` these stay well inside
/// the archive reader's 16,384 entries.
pub const MAX_HEADERS: usize = 4_800;

/// How big a document is: its paragraphs, characters and runs of
/// character formatting, across every story.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Size {
    pub paragraphs: usize,
    pub characters: usize,
    pub runs: usize,
    /// Cells in the settings of every row.
    pub cells: usize,
    /// Distinct picture files in use. A picture shown at two sizes uses
    /// one file, and pictures with the same bytes in two separate copies
    /// count twice, so this is never fewer than the files a save writes.
    pub pictures: usize,
    /// Bytes in those distinct picture files, including previews.
    pub picture_bytes: usize,
    /// Header and footer stories: those of the first section and of each
    /// section with its own.
    pub headers: usize,
    /// Bytes of the settings from Word that text and tables have and their
    /// styles do not, counted each time.
    pub word_settings: usize,
}

impl Size {
    /// Why a document this size is too large for Quill, or None if it isn't.
    pub fn too_large(&self) -> Option<String> {
        let over = |n: usize, max: usize, what: &str| {
            (n > max).then(|| format!("it has {n} {what}, and {APP_NAME}'s limit is {max}"))
        };
        over(self.paragraphs, MAX_PARAGRAPHS, "paragraphs")
            .or_else(|| over(self.characters, MAX_CHARACTERS, "characters"))
            .or_else(|| over(self.runs, MAX_RUNS, "changes of formatting"))
            .or_else(|| over(self.cells, MAX_CELLS, "table cells"))
            .or_else(|| over(self.pictures, MAX_PICTURES, "pictures"))
            .or_else(|| {
                over(
                    self.picture_bytes,
                    MAX_PICTURE_DATA_BYTES,
                    "bytes of picture data",
                )
            })
            .or_else(|| over(self.headers, MAX_HEADERS, "headers and footers"))
            .or_else(|| {
                over(
                    self.word_settings,
                    MAX_WORD_SETTINGS_BYTES,
                    "bytes of settings from Word",
                )
            })
    }

    /// The size of plain text, counted without building any paragraphs.
    /// A line ends at a newline, a return, or a return and newline
    /// together, the way the text is split into paragraphs; a classic Mac
    /// file uses returns alone.
    pub fn of_text(text: &str) -> Size {
        let bytes = text.as_bytes();
        let ends = bytes
            .iter()
            .enumerate()
            .filter(|&(i, &b)| b == b'\n' || (b == b'\r' && bytes.get(i + 1) != Some(&b'\n')))
            .count();
        Size {
            paragraphs: ends + 1,
            characters: text.chars().count(),
            runs: 1,
            cells: 0,
            pictures: 0,
            picture_bytes: 0,
            headers: 0,
            word_settings: 0,
        }
    }
}

fn length(v: Twips) -> Twips {
    v.clamp(-MAX_LENGTH, MAX_LENGTH)
}

fn distance(v: Twips) -> Twips {
    v.clamp(0, MAX_LENGTH)
}

/// Shrink `parts` in proportion so that they add up to no more than
/// `room`.
fn fit(parts: &mut [&mut Twips], room: Twips) {
    let total: i64 = parts.iter().map(|p| i64::from(**p)).sum();
    if total <= i64::from(room) || total == 0 {
        return;
    }
    for p in parts.iter_mut() {
        **p = (i64::from(**p) * i64::from(room.max(0)) / total) as Twips;
    }
}

impl DocumentProps {
    /// Page sizes and margins within range, with room left for text.
    pub fn keep_in_bounds(&mut self) {
        self.page_width = self.page_width.clamp(MIN_PAGE, MAX_LENGTH);
        self.page_height = self.page_height.clamp(MIN_PAGE, MAX_LENGTH);
        for m in [
            &mut self.margin_left,
            &mut self.margin_right,
            &mut self.margin_top,
            &mut self.margin_bottom,
            &mut self.gutter,
        ] {
            *m = distance(*m);
        }
        fit(
            &mut [
                &mut self.margin_left,
                &mut self.margin_right,
                &mut self.gutter,
            ],
            self.page_width - MIN_TEXT,
        );
        fit(
            &mut [&mut self.margin_top, &mut self.margin_bottom],
            self.page_height - MIN_TEXT,
        );
        self.default_tab = self.default_tab.clamp(36, MAX_LENGTH);
        self.word_mode = self
            .word_mode
            .clamp(Self::OLDEST_WORD_MODE, Self::NEWEST_WORD_MODE);
        if self.zotero_data.len() > crate::zotero::MAX_DATA_BYTES {
            self.zotero_data.clear();
        }
    }
}

impl SectionProps {
    pub fn keep_in_bounds(&mut self) {
        self.columns = self.columns.clamp(1, MAX_COLUMNS);
        if let Some(m) = &mut self.margins {
            m.left = length(m.left);
            m.right = length(m.right);
            m.top = length(m.top);
            m.bottom = length(m.bottom);
            m.gutter = distance(m.gutter);
        }
        self.line_count_by = self.line_count_by.max(1);
        self.page_number_start = self.page_number_start.clamp(1, 99_999);
        for d in [
            &mut self.column_spacing,
            &mut self.header_from_top,
            &mut self.footer_from_bottom,
            &mut self.page_number_from_top,
            &mut self.page_number_from_right,
        ] {
            *d = distance(*d);
        }
        if let Some(d) = &mut self.line_from_text {
            *d = distance(*d);
        }
        // The section's own headers and footers, whether its settings sit on
        // a section break or are the document's last.
        if let Some(headers) = &mut self.headers {
            std::sync::Arc::make_mut(headers)
                .iter_mut()
                .for_each(Story::keep_in_bounds);
        }
    }
}

impl CharProps {
    pub fn keep_in_bounds(&mut self) {
        self.direct_format &= crate::character_styles::CharacterFormat::ALL;
        if self.character_style == 0 {
            self.direct_format = 0;
        }
        self.size = self.size.clamp(MIN_SIZE, MAX_SIZE);
        self.position = length(self.position);
        self.spacing = length(self.spacing);
        // A format change's earlier format comes back on Reject, so it
        // gets the same treatment.
        if let Some(r) = crate::revision::get(self.rev)
            && let Some((_, old)) = &r.formatted
        {
            let mut fixed = *old;
            fixed.direct_format &= crate::character_styles::CharacterFormat::ALL;
            if fixed.character_style == 0 {
                fixed.direct_format = 0;
            }
            fixed.size = fixed.size.clamp(MIN_SIZE, MAX_SIZE);
            fixed.position = length(fixed.position);
            fixed.spacing = length(fixed.spacing);
            if fixed != *old {
                self.rev = crate::revision::update(self.rev, |r| {
                    if let Some(f) = &mut r.formatted {
                        f.1 = fixed;
                    }
                });
            }
        }
    }
}

fn borders(b: &mut Borders) {
    for side in [
        &mut b.top,
        &mut b.bottom,
        &mut b.left,
        &mut b.right,
        &mut b.between,
    ] {
        side.space = distance(side.space);
    }
}

fn frame(f: &mut Frame) {
    if let FrameH::At(x) = &mut f.h {
        *x = length(*x);
    }
    if let FrameV::At(y) = &mut f.v {
        *y = length(*y);
    }
    if let Some(w) = &mut f.width {
        *w = (*w).clamp(1, MAX_LENGTH);
    }
    f.from_text = distance(f.from_text);
}

impl ParaProps {
    pub fn keep_in_bounds(&mut self) {
        self.left = length(self.left);
        self.right = length(self.right);
        self.first = length(self.first);
        self.before = distance(self.before);
        self.after = distance(self.after);
        // Automatic spacing ends once the value is changed.
        self.before_is_auto = self.auto_before();
        self.after_is_auto = self.auto_after();
        match &mut self.line {
            LineSpacing::AtLeast(t) | LineSpacing::Exactly(t) => *t = distance(*t),
            LineSpacing::Auto | LineSpacing::Multiple(_) => {}
        }
        for t in &mut self.tabs {
            t.pos = distance(t.pos);
        }
        self.tabs.sort_by_key(|t| t.pos);
        self.tabs.dedup_by_key(|t| t.pos);
        if let Some(c) = &mut self.shading_color {
            c.0 &= 0xFF_FFFF;
        }
        borders(&mut self.borders);
        if let Some(f) = &mut self.frame {
            frame(f);
        }
        self.nest = self.nest.min(MAX_TABLE_LEVEL - 1);
    }
}

impl RowProps {
    pub fn keep_in_bounds(&mut self) {
        self.gap = distance(self.gap);
        self.indent = length(self.indent);
        match &mut self.height {
            RowHeight::AtLeast(t) | RowHeight::Exactly(t) => *t = distance(*t),
            RowHeight::Auto => {}
        }
        let s = &mut self.spacing;
        for t in [
            &mut s.pad_top,
            &mut s.pad_bottom,
            &mut s.before,
            &mut s.after,
        ] {
            *t = distance(*t);
        }
        for c in &mut self.cells {
            c.width = distance(c.width);
            for side in [
                &mut c.pad.left,
                &mut c.pad.top,
                &mut c.pad.right,
                &mut c.pad.bottom,
            ]
            .into_iter()
            .flatten()
            {
                *side = distance(*side);
            }
            if let Some(color) = &mut c.shading_color {
                color.0 &= 0xFF_FFFF;
            }
            borders(&mut c.borders);
        }
        self.cell_spacing = self.cell_spacing.clamp(0, crate::props::MAX_CELL_SPACING);
        borders(&mut self.outline);
        if let Some(float) = &mut self.float {
            if let FrameH::At(x) = &mut float.h {
                *x = length(*x);
            }
            if let FrameV::At(y) = &mut float.v {
                *y = length(*y);
            }
            let from = &mut float.from_text;
            for t in [
                &mut from.left,
                &mut from.top,
                &mut from.right,
                &mut from.bottom,
            ] {
                *t = distance(*t);
            }
        }
        if let Some(alt) = &mut self.alt
            && (alt.title.chars().count() > MAX_NAME
                || alt.description.chars().count() > MAX_PICTURE_TEXT)
        {
            let alt = std::sync::Arc::make_mut(alt);
            if let Some((at, _)) = alt.title.char_indices().nth(MAX_NAME) {
                alt.title.truncate(at);
            }
            clip_picture_text(&mut alt.description);
        }
    }
}

impl Paragraph {
    pub fn keep_in_bounds(&mut self) {
        self.pap.keep_in_bounds();
        self.mark_chp.keep_in_bounds();
        let len = self.len();
        self.format_range(0, len, &mut CharProps::keep_in_bounds);
        if let Some(row) = &mut self.row {
            row.keep_in_bounds();
        }
        if let Some(s) = &mut self.section {
            s.keep_in_bounds();
        }
    }
}

impl Story {
    pub fn keep_in_bounds(&mut self) {
        self.paras.iter_mut().for_each(Paragraph::keep_in_bounds);
        crate::table::repair(&mut self.paras);
    }
}

/// What a .docx holds again for each further use of a kept object, since only
/// its pictures can be shared.
#[derive(Default)]
struct KeptCopies {
    used: std::collections::HashSet<u32>,
    files: usize,
    bytes: usize,
}

impl KeptCopies {
    /// Count `uses` more of object `id`.
    fn add(&mut self, id: u32, kept: &crate::Kept, uses: usize) {
        let again = uses.saturating_sub(usize::from(self.used.insert(id)));
        let own = kept.files.iter().filter(|f| !f.is_shared());
        let bytes = own.clone().map(|f| f.data.len()).sum::<usize>() + kept.xml.len();
        self.files = self
            .files
            .saturating_add((own.count() + 1).saturating_mul(again));
        self.bytes = self.bytes.saturating_add(bytes.saturating_mul(again));
    }
}

/// Adds up the settings from Word a .docx writes for text and tables.
#[derive(Default)]
struct WordSettingsSize {
    /// The bytes of each set over each other one, once worked out.
    known: std::collections::HashMap<(u32, u32), usize>,
    bytes: usize,
}

impl WordSettingsSize {
    /// Count what the set `word` has and `base` does not.
    fn add(&mut self, word: u32, base: u32) {
        if word == 0 || word == base {
            return;
        }
        let bytes = *self.known.entry((word, base)).or_insert_with(|| {
            let base = crate::word_settings::get(base);
            let own = crate::word_settings::get(word);
            let differ = own.iter().filter(|(name, v)| base.get(*name) != Some(v));
            differ.map(|(name, v)| name.len() + v.len()).sum()
        });
        self.bytes = self.bytes.saturating_add(bytes);
    }

    fn paragraph(&mut self, p: &crate::Paragraph, style: &crate::Style) {
        self.add(p.pap.word, style.pap.word);
        self.add(p.mark_chp.word, style.chp.word);
        for r in &p.runs {
            self.add(r.chp.word, style.chp.word);
        }
        if let Some(row) = &p.row {
            self.add(row.word, 0);
            self.add(row.table_word, 0);
            row.cells.iter().for_each(|c| self.add(c.word, 0));
        }
    }
}

impl Document {
    pub fn size(&self) -> Size {
        let section_headers = self
            .main
            .paras
            .iter()
            .filter_map(|p| p.section.as_ref()?.headers.as_ref())
            .chain(self.section.headers.as_ref())
            .flat_map(|h| h.iter());
        let mut size = Size {
            headers: self.headers.len() + section_headers.clone().count(),
            ..Size::default()
        };
        let stories = [&self.main, &self.notes, &self.annotations]
            .into_iter()
            .chain(&self.headers)
            .chain(section_headers);
        let mut files = std::collections::HashSet::new();
        let mut copies = KeptCopies::default();
        let mut settings = WordSettingsSize::default();
        for p in stories.flat_map(|s| &s.paras) {
            size.paragraphs += 1;
            settings.paragraph(p, self.styles.get(p.pap.style));
            size.characters += p.text.chars().count();
            size.runs += p.runs.len();
            size.cells += p.row.as_ref().map_or(0, |r| r.cells.len());
            for r in p.runs.iter().filter(|r| r.chp.object != 0) {
                if let Some(pic) = self.picture(r.chp.object) {
                    for bytes in pic.stored_bytes() {
                        if files.insert(bytes.as_ptr() as usize) {
                            size.picture_bytes = size.picture_bytes.saturating_add(bytes.len());
                        }
                    }
                    if let Some(kept) = &pic.kept {
                        let uses = r.len / crate::para::chars::OBJECT.len_utf8();
                        copies.add(r.chp.object, kept, uses);
                    }
                }
            }
        }
        size.pictures = files.len().saturating_add(copies.files);
        size.picture_bytes = size.picture_bytes.saturating_add(copies.bytes);
        size.word_settings = settings.bytes;
        size
    }

    /// Sources and citations within the limits: every tag used once and
    /// not empty, the list and the table not past their largest.
    pub fn keep_sources_in_bounds(&mut self) {
        let mut seen = std::collections::HashSet::new();
        self.sources.retain_mut(|s| {
            s.keep_in_bounds();
            !s.tag.trim().is_empty() && seen.insert(s.tag.clone())
        });
        self.sources.truncate(MAX_SOURCES);
        if self.citations.len() > MAX_CITATIONS {
            let mut ids: Vec<u32> = self.citations.keys().copied().collect();
            ids.sort_unstable();
            for id in ids.into_iter().skip(MAX_CITATIONS) {
                self.citations.remove(&id);
            }
        }
        for c in self.citations.values_mut() {
            c.entries.truncate(MAX_CITATION_ENTRIES);
            for e in &mut c.entries {
                for f in [&mut e.tag, &mut e.prefix, &mut e.suffix, &mut e.pages] {
                    if let Some((at, _)) = f.char_indices().nth(MAX_SOURCE_FIELD) {
                        f.truncate(at);
                    }
                }
            }
        }
    }

    /// Bring every measurement in the document within range: the page,
    /// sections, styles, and each paragraph and run of every story.
    pub fn keep_in_bounds(&mut self) {
        self.props.keep_in_bounds();
        self.keep_sources_in_bounds();
        self.section.keep_in_bounds();
        self.fonts.iter_mut().for_each(clip_name);
        for s in &mut self.styles.characters {
            clip_name(&mut s.name);
            s.format = s.format.tidied();
        }
        self.styles.ensure_normal_character();
        let characters = self.styles.characters.len();
        for k in 0..self.styles.styles.len() {
            let s = &mut self.styles.styles[k];
            clip_name(&mut s.name);
            s.pap.keep_in_bounds();
            // A paragraph style's formatting has no character style of its
            // own (that is `character`), so no overrides of one either.
            for c in [&mut s.chp, &mut s.own_chp] {
                c.character_style = 0;
                c.keep_in_bounds();
            }
            // A link to a style that is not there goes; a link that is
            // decides what the style looks like.
            if s.character as usize > characters {
                s.character = 0;
            }
            if s.character == 0 {
                s.own_chp = s.chp;
            } else {
                let (own, character) = (s.own_chp, s.character);
                self.styles.styles[k].chp = self.styles.linked_chp(own, character);
            }
        }
        for story in [&mut self.main, &mut self.notes, &mut self.annotations] {
            story.keep_in_bounds();
        }
        self.headers.iter_mut().for_each(Story::keep_in_bounds);
        for object in &mut self.objects {
            if let crate::Object::Picture(picture) = object {
                picture.keep_in_bounds();
            }
        }
    }
}

/// List definitions and lists a document may hold. Word writes a list for
/// each place a list restarts, so long documents can have thousands.
pub const MAX_LIST_DEFINITIONS: usize = 32_768;
pub const MAX_LISTS: usize = 32_768;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_counts_paragraphs_the_way_it_splits_them() {
        for text in ["one", "a\nb\nc", "a\rb\rc", "a\r\nb\r\nc", "a\r\rb\n\nc\r"] {
            let doc = crate::text::from_plain_text(text);
            assert_eq!(
                Size::of_text(text).paragraphs,
                doc.main.paras.len(),
                "{text:?}"
            );
        }
    }

    #[test]
    fn total_picture_data_has_one_document_limit() {
        let at_limit = Size {
            picture_bytes: MAX_PICTURE_DATA_BYTES,
            ..Default::default()
        };
        assert!(at_limit.too_large().is_none());
        let over = Size {
            picture_bytes: MAX_PICTURE_DATA_BYTES + 1,
            ..Default::default()
        };
        assert!(
            over.too_large()
                .is_some_and(|why| why.contains("picture data"))
        );
    }

    #[test]
    fn document_size_counts_shared_picture_files_once() {
        let mut png = vec![0; 24];
        png[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        png[16..20].copy_from_slice(&2u32.to_be_bytes());
        png[20..24].copy_from_slice(&3u32.to_be_bytes());
        let mut picture = crate::Picture::from_bytes(png.clone()).unwrap();
        let preview: std::sync::Arc<[u8]> = vec![7; 11].into();
        picture.preview = Some(preview);
        let mut doc = Document::new();
        let chp = doc.main.paras[0].chp_at(0);
        doc.insert_picture(
            crate::StoryId::Main,
            crate::Position::new(0, 0),
            picture.clone(),
            chp,
        );
        doc.insert_picture(
            crate::StoryId::Main,
            crate::Position::new(0, 0),
            picture,
            chp,
        );
        assert_eq!(doc.size().pictures, 2);
        assert_eq!(doc.size().picture_bytes, png.len() + 11);
    }

    #[test]
    fn settings_from_word_count_where_the_style_does_not_have_them() {
        use crate::word_settings::{Settings, intern};
        let word = intern(Settings::from([("kern".into(), "x".repeat(96))]));
        let mut doc = Document::new();
        doc.main.paras[0] = crate::Paragraph::with_text(
            "text",
            CharProps {
                word,
                ..Default::default()
            },
            Default::default(),
        );
        assert_eq!(doc.size().word_settings, 200);
        doc.styles.styles[0].chp.word = word;
        assert_eq!(doc.size().word_settings, 0);
        let much = Size {
            word_settings: MAX_WORD_SETTINGS_BYTES + 1,
            ..Size::default()
        };
        assert!(much.too_large().unwrap().contains("settings from Word"));
    }

    #[test]
    fn font_and_style_names_are_cut_to_a_sensible_length() {
        let mut doc = Document::new();
        doc.fonts[0] = "é".repeat(10_000);
        doc.styles.styles[0].name = "x".repeat(300);
        doc.keep_in_bounds();
        assert_eq!(doc.fonts[0].chars().count(), MAX_NAME);
        assert!(doc.fonts[0].chars().all(|c| c == 'é'));
        assert_eq!(doc.styles.styles[0].name.len(), MAX_NAME);
    }

    #[test]
    fn picture_measurements_come_from_the_file_and_stay_in_range() {
        let mut png = vec![0; 24];
        png[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        png[16..20].copy_from_slice(&2u32.to_be_bytes());
        png[20..24].copy_from_slice(&3u32.to_be_bytes());
        let mut doc = Document::new();
        doc.objects.push(crate::Object::Picture(crate::Picture {
            data: png.into(),
            preview: None,
            preview_pixels: Some((u32::MAX, u32::MAX)),
            format: crate::ImageFormat::Jpeg,
            pixels: (u32::MAX, u32::MAX),
            natural: (i32::MIN, i32::MAX),
            size: (0, i32::MAX),
            crop: crate::Crop {
                left: i32::MIN,
                top: i32::MAX,
                right: i32::MIN,
                bottom: i32::MAX,
            },
            description: String::new(),
            caption: String::new(),
            link: String::new(),
            decorative: false,
            kept: None,
        }));

        doc.keep_in_bounds();

        let crate::Object::Picture(picture) = &doc.objects[0] else {
            unreachable!()
        };
        assert_eq!(picture.format, crate::ImageFormat::Png);
        assert_eq!(picture.pixels, (2, 3));
        assert_eq!(picture.natural, (40, 60));
        assert_eq!(picture.size, (1, MAX_LENGTH));
        assert_eq!(picture.preview_pixels, None);
        assert_eq!(picture.crop.left, -crate::picture::CROP_WHOLE);
        assert!(picture.crop.top + picture.crop.bottom < crate::picture::CROP_WHOLE);
        assert!(picture.shown_natural().0.is_finite());
    }

    /// Found by fuzzing: the last section's own headers were never brought
    /// into range, so an override on unstyled text there survived opening
    /// and was dropped only by the next .qwp save.
    #[test]
    fn the_last_sections_own_headers_are_kept_in_range_and_counted() {
        let mut doc = Document::new();
        let mut header = crate::text::from_plain_text("Header").main;
        header.paras[0].format_range(0, 6, &mut |c| c.direct_format = 1 << 3);
        doc.section.headers = Some(std::sync::Arc::new(vec![header; 6]));
        let before = doc.size().paragraphs;
        doc.keep_in_bounds();
        let headers = doc.section.headers.as_ref().unwrap();
        assert_eq!(headers[0].paras[0].chp_of_char(0).direct_format, 0);
        assert_eq!(before, 1 + 6 + doc.headers.len() + 2);
    }

    /// A format change's earlier format follows the same rule as the text:
    /// overrides mean nothing without a character style.
    #[test]
    fn a_format_changes_earlier_format_drops_overrides_without_a_style() {
        let old = CharProps {
            direct_format: 4,
            ..Default::default()
        };
        let rev = crate::revision::intern(crate::revision::Revision {
            formatted: Some((Default::default(), old)),
            ..Default::default()
        });
        let mut c = CharProps {
            rev,
            ..Default::default()
        };
        c.keep_in_bounds();
        let old = crate::revision::get(c.rev)
            .unwrap()
            .formatted
            .as_ref()
            .unwrap()
            .1;
        assert_eq!(old.direct_format, 0);
    }

    #[test]
    fn margins_wider_than_the_page_shrink_to_leave_room_for_text() {
        let mut p = DocumentProps {
            page_width: 15840,
            margin_left: 8640,
            margin_right: 8640,
            ..Default::default()
        };
        p.keep_in_bounds();
        assert_eq!(p.margin_left, p.margin_right);
        assert!(p.text_width() >= MIN_TEXT);
        // A sensible page is left alone.
        let mut ok = DocumentProps::default();
        let before = ok.clone();
        ok.keep_in_bounds();
        assert_eq!(ok, before);
    }

    #[test]
    fn absurd_numbers_come_back_within_range() {
        let mut doc = Document::new();
        let p = &mut doc.main.paras[0];
        p.pap.first = i32::MIN;
        p.pap.left = i32::MAX;
        p.pap.line = LineSpacing::Exactly(-5);
        p.mark_chp.size = 0;
        p.insert(
            0,
            "x",
            CharProps {
                size: u16::MAX,
                position: i32::MAX,
                ..Default::default()
            },
        );
        doc.props.page_width = i32::MAX;
        doc.props.default_tab = 0;
        doc.props.word_mode = 0;
        doc.section.columns = 0;
        doc.section.line_count_by = 0;
        doc.keep_in_bounds();
        let p = &doc.main.paras[0];
        assert_eq!((p.pap.first, p.pap.left), (-MAX_LENGTH, MAX_LENGTH));
        assert_eq!(p.pap.line, LineSpacing::Exactly(0));
        assert_eq!(p.mark_chp.size, MIN_SIZE);
        let chp = p.chp_of_char(0);
        assert_eq!((chp.size, chp.position), (MAX_SIZE, MAX_LENGTH));
        assert_eq!(doc.props.page_width, MAX_LENGTH);
        assert_eq!(doc.props.default_tab, 36);
        assert_eq!(doc.props.word_mode, 11);
        assert_eq!((doc.section.columns, doc.section.line_count_by), (1, 1));
    }

    #[test]
    fn a_table_indent_past_the_dialog_limit_is_still_kept_by_files() {
        let mut row = RowProps::even(2, 2000);
        row.indent = 28_800;
        row.keep_in_bounds();
        assert_eq!(row.indent, 28_800, "20 in, past the dialog's 15 in");
        row.indent = -40_000;
        row.keep_in_bounds();
        assert_eq!(row.indent, -MAX_LENGTH, "past the file limit of 22 in");
    }
}
