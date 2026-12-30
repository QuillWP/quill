//! Breaking laid-out paragraphs into pages.
//!
//! Works on the continuous Normal-view layout: each paragraph's lines with
//! their heights. A page holds lines until the next one would overflow the
//! text height, with the original's rules on top: manual page breaks, Page Break
//! Before, Keep Lines Together, Keep with Next, and widow control (no
//! paragraph leaves a single line alone at the bottom or top of a page).

use crate::layout::ParaLayout;
use quill_core::SectionStart;

/// Where a page starts: the paragraph and line, and the y in the
/// continuous layout (the paragraph's top, space before included, when the
/// page starts with a paragraph's first line).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageStart {
    pub para: usize,
    pub line: usize,
    pub y: f32,
    /// The page follows a manual page break.
    pub manual: bool,
}

/// The paragraph settings pagination cares about.
#[derive(Clone, Copy, Debug)]
pub struct Keeps {
    pub page_break_before: bool,
    pub keep_with_next: bool,
    pub keep_together: bool,
    pub blank_section_break: bool,
    /// Don't leave a lone first or last line on a page.
    pub widow_control: bool,
}

impl Default for Keeps {
    fn default() -> Self {
        Keeps {
            page_break_before: false,
            keep_with_next: false,
            keep_together: false,
            blank_section_break: false,
            widow_control: true,
        }
    }
}

/// One thing pagination places: a line of a paragraph, or a whole table
/// row (which never splits across pages).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Unit {
    pub para: usize,
    pub line: usize,
    pub top: f32,
    pub bottom: f32,
    /// The paragraph's first and last lines (both, for a row).
    pub first: bool,
    pub last: bool,
    /// The line ends with a manual page break.
    pub hard_break: bool,
    /// Room at the bottom that a line multiple added. As in Word, it does
    /// not have to fit on the page.
    pub spare: f32,
    /// The line holds only the break, so it takes no room and never needs a
    /// page of its own.
    pub break_only: bool,
    /// That break is a column break.
    pub column_break: bool,
    /// Room the footnotes referenced on this line need on its page.
    pub notes: f32,
    /// The space before a paragraph's first line. It is dropped at the top
    /// of a page, as Word does.
    pub before: f32,
    /// The room above a table row that keeps it clear of a floating table.
    pub gap: Gap,
}

/// Room left above a table row, between the row before it and its top, for
/// what floats on page `page`. On any other page it is not needed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Gap {
    pub height: f32,
    pub page: usize,
}

/// A paragraph's lines as units, the paragraph's top at `top`.
pub fn line_units(para: usize, l: &ParaLayout, top: f32) -> Vec<Unit> {
    let n = l.lines.len();
    l.lines
        .iter()
        .enumerate()
        .map(|(li, line)| Unit {
            para,
            line: li,
            top: if li == 0 { top } else { top + line.top },
            // A line holding only a page break takes no room on its page,
            // so a break at the foot of a page cannot push itself onto the
            // next page and leave one blank.
            bottom: if line.hard_break && line.end - line.start == 1 {
                top + line.top
            } else {
                top + line.top + line.height
            },
            first: li == 0,
            last: li + 1 == n,
            hard_break: line.hard_break,
            spare: line.spare,
            break_only: line.hard_break && line.end - line.start == 1,
            column_break: line.column_break,
            notes: 0.0,
            before: if li == 0 { l.space_before } else { 0.0 },
            gap: Gap::default(),
        })
        .collect()
}

/// Paginate paragraphs laid out at `tops` (continuous y of each paragraph,
/// as many as `layouts`) into pages `height` points tall.
pub fn paginate(
    layouts: &[&ParaLayout],
    tops: &[f32],
    keeps: &[Keeps],
    height: f32,
) -> Vec<PageStart> {
    let units: Vec<Unit> = layouts
        .iter()
        .enumerate()
        .flat_map(|(p, l)| line_units(p, l, tops[p]))
        .collect();
    paginate_units(&units, keeps, height)
}

/// Paginate units in order down the column into pages `height` tall.
pub fn paginate_units(units: &[Unit], keeps: &[Keeps], height: f32) -> Vec<PageStart> {
    let one = [SectionLayout::default()];
    let bands = paginate_sections(units, keeps, &one, &[height], 0.0);
    page_starts(&bands)
}

/// What pagination needs to know about a section: where it starts in the
/// text, how it starts on the page and its columns.
#[derive(Clone, Copy, Debug)]
pub struct SectionLayout {
    pub first_para: usize,
    pub start: SectionStart,
    pub columns: usize,
    pub column_width: f32,
    pub spacing: f32,
}

impl SectionLayout {
    fn same_columns(&self, other: &SectionLayout) -> bool {
        self.columns.max(1) == other.columns.max(1)
            && (self.column_width - other.column_width).abs() < 0.5
            && (self.spacing - other.spacing).abs() < 0.5
    }
}

impl Default for SectionLayout {
    fn default() -> Self {
        SectionLayout {
            first_para: 0,
            start: SectionStart::NewPage,
            columns: 1,
            column_width: 0.0,
            spacing: 0.0,
        }
    }
}

/// Source of the leading rows repeated on a table's continuation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RepeatedHeader {
    pub from: f32,
    pub to: f32,
    pub first_para: usize,
    pub end_para: usize,
}

impl RepeatedHeader {
    pub fn height(self) -> f32 {
        self.to - self.from
    }
}

/// One column's share of the continuous layout: `y..end`, put on page
/// `page` at (`x`, `top`) points from the top left corner of its text
/// area, `w` wide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    pub y: f32,
    pub end: f32,
    pub page: usize,
    pub section: usize,
    pub x: f32,
    pub top: f32,
    pub w: f32,
    pub header: Option<RepeatedHeader>,
    /// The first line's paragraph and line.
    pub para: usize,
    pub line: usize,
    /// The band follows a manual page break.
    pub manual: bool,
    /// Room at the top, left for what floats there. A repeated header goes
    /// at the foot of it, on top of its row.
    pub lead: f32,
    unit: usize,
}

impl Band {
    pub fn column_top(&self) -> f32 {
        if self.lead > 0.0 {
            self.top
        } else {
            self.header_top()
        }
    }

    /// Where the repeated header goes, or the first line without one.
    pub fn header_top(&self) -> f32 {
        self.top + self.lead - self.header.map_or(0.0, RepeatedHeader::height)
    }
}

fn header_for(
    unit: &Unit,
    headers: &[Option<RepeatedHeader>],
    room: f32,
    note_sep: f32,
) -> Option<RepeatedHeader> {
    let header = headers.get(unit.para).copied().flatten()?;
    let notes = if unit.notes > 0.0 {
        unit.notes + note_sep
    } else {
        0.0
    };
    // An oversized header must not force the first body line off the page.
    (header.height() + unit.bottom - unit.top + notes <= room).then_some(header)
}

/// Why a column ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    /// Nothing more fits.
    Full,
    /// A page break, or a paragraph with Page Break Before.
    Page,
    /// A column break: the next column, or the next page after the last.
    Column,
    /// The trailing blank section marker overflowed by itself.
    SectionMarkOverflow,
    /// The units ran out.
    Done,
}

/// Fill a column `height` tall with units from `first`, stopping at
/// `end`, keeping room for the footnotes of the lines it holds (and
/// `note_sep` above them). Returns the first unit of the next column and
/// why it stopped.
/// What else decides where a column ends.
#[derive(Clone, Copy)]
struct ColumnFlags {
    next_section_on_new_page: bool,
    /// The column starts a page, so its first paragraph's space before is
    /// not drawn and takes no room.
    drop_before: bool,
    /// Room above the first unit that the column shows.
    lead: f32,
}

fn column_end(
    units: &[Unit],
    keeps: &[Keeps],
    first: usize,
    end: usize,
    height: f32,
    note_sep: f32,
    flags: ColumnFlags,
) -> (usize, End) {
    let ColumnFlags {
        next_section_on_new_page,
        drop_before,
        lead,
    } = flags;
    let first_of = |i: usize| {
        let p = units[i].para;
        let mut j = i;
        while j > 0 && units[j - 1].para == p {
            j -= 1;
        }
        j
    };
    let top = units[first].top - lead
        + if drop_before {
            units[first].before
        } else {
            0.0
        };
    let mut notes = 0.0;
    for i in first..end {
        let u = &units[i];
        let keep = keeps.get(u.para).copied().unwrap_or_default();
        if u.first && keep.page_break_before && i > first {
            return (i, End::Page);
        }
        notes += u.notes;
        let sep = if notes > 0.0 { note_sep } else { 0.0 };
        if u.bottom - u.spare - top + notes + sep > height && i > first && !u.break_only {
            // Only the marker's own line may be left off the page: a
            // paragraph of one line with no footnotes. A line with text in
            // it, or its notes, must still be placed.
            let marker = keep.blank_section_break && u.first && u.last && u.notes == 0.0;
            if next_section_on_new_page && i + 1 == end && marker && !u.hard_break {
                return (end, End::SectionMarkOverflow);
            }
            let mut b = i;
            let para_first = first_of(i);
            let lines_in_para = units[para_first..]
                .iter()
                .take_while(|x| x.para == u.para)
                .count();
            if keep.keep_together && !u.first {
                b = para_first;
            } else if keep.widow_control && lines_in_para > 1 {
                if u.line == 1 {
                    // Don't leave the first line alone (an orphan).
                    b = para_first;
                } else if u.last && u.line >= 2 {
                    // Take a line along so the last one is not alone.
                    b = i - 1;
                }
            }
            // Paragraphs kept with this one move too.
            if units[b].first {
                while b > 0 {
                    let prev = units[b - 1].para;
                    let pk = keeps.get(prev).copied().unwrap_or_default();
                    if !pk.keep_with_next {
                        break;
                    }
                    let f = first_of(b - 1);
                    if f <= first {
                        break;
                    }
                    b = f;
                }
            }
            if b <= first {
                b = i;
            }
            return (b, End::Full);
        }
        if u.hard_break && i + 1 < units.len() {
            return (
                i + 1,
                if u.column_break {
                    End::Column
                } else {
                    End::Page
                },
            );
        }
    }
    (end, End::Done)
}

/// Lay units out in their sections' columns. `page_heights` gives the
/// available body height of each page; its last value is reused for later
/// pages. A section that starts without a break goes on below what is on
/// the page already, and the columns of the section before it are balanced,
/// as in the original.
pub fn paginate_sections(
    units: &[Unit],
    keeps: &[Keeps],
    sections: &[SectionLayout],
    page_heights: &[f32],
    note_sep: f32,
) -> Vec<Band> {
    paginate_with_headers(units, keeps, sections, page_heights, note_sep, &[])
}

/// Paginate with room for table headers repeated at the start of a band.
/// Each entry is the header to repeat if a band starts in that paragraph.
pub fn paginate_with_headers(
    units: &[Unit],
    keeps: &[Keeps],
    sections: &[SectionLayout],
    page_heights: &[f32],
    note_sep: f32,
    headers: &[Option<RepeatedHeader>],
) -> Vec<Band> {
    paginate_with_section_heights(units, keeps, sections, note_sep, headers, |page, _| {
        page_heights
            .get(page)
            .or_else(|| page_heights.last())
            .copied()
            .unwrap_or(36.0)
    })
}

/// Where a new band starts.
struct BandSlot {
    page: usize,
    section: usize,
    x: f32,
    top: f32,
    w: f32,
    header: Option<RepeatedHeader>,
    lead: f32,
}

/// The moving position of pagination: the page, column and top, the
/// section whose height the page uses, and how the last column ended.
struct Place {
    page: usize,
    col: usize,
    top: f32,
    page_section: usize,
    last: End,
}

/// One section's layout while its bands are placed.
struct SectionRun {
    s: usize,
    end: usize,
    cols: usize,
    stride: f32,
    next_on_new_page: bool,
}

/// The inputs of one pagination, with the helpers that ask about them.
struct Pager<'a> {
    units: &'a [Unit],
    keeps: &'a [Keeps],
    sections: &'a [SectionLayout],
    note_sep: f32,
    headers: &'a [Option<RepeatedHeader>],
}

impl Pager<'_> {
    /// Space before the first paragraph of a page is not drawn, as in
    /// Word, so it takes no room. The document's first page and the first
    /// page of a section keep it.
    fn drops_before(&self, i: usize) -> bool {
        i > 0
            && self.units[i].first
            && !self
                .sections
                .iter()
                .any(|s| s.first_para == self.units[i].para)
    }

    /// The band from unit `i` to unit `end`, in `slot`.
    fn band(&self, i: usize, end: usize, slot: BandSlot) -> Band {
        let units = self.units;
        Band {
            y: units[i].top - slot.lead
                + if slot.top == 0.0 && self.drops_before(i) {
                    units[i].before
                } else {
                    0.0
                },
            end: if end < units.len() {
                units[end].top - units[end].gap.height
            } else {
                units[end - 1].bottom
            },
            page: slot.page,
            section: slot.section,
            x: slot.x,
            top: slot.top,
            w: slot.w,
            header: slot.header,
            para: units[i].para,
            line: units[i].line,
            manual: i > 0 && units[i - 1].hard_break,
            lead: slot.lead,
            unit: i,
        }
    }

    /// Move the cursor to the start of section `s`, balancing the previous
    /// section's columns on a continuous break and choosing the page and
    /// column the new section starts on.
    fn start_section(
        &self,
        bands: &mut Vec<Band>,
        s: usize,
        i: usize,
        pos: &mut Place,
        body_height: &impl Fn(usize, usize) -> f32,
    ) {
        let sec = &self.sections[s];
        let cols = sec.columns.max(1);
        let start = if pos.last == End::Page {
            SectionStart::NewPage
        } else {
            sec.start
        };
        match start {
            SectionStart::NoBreak => {
                let prev = &self.sections[s - 1];
                if prev.columns > 1 {
                    balance(
                        bands,
                        self.units,
                        self.keeps,
                        prev,
                        i,
                        pos.page,
                        body_height(pos.page, pos.page_section),
                        self.note_sep,
                        self.headers,
                    );
                }
                pos.top = bands
                    .iter()
                    .filter(|b| b.page == pos.page)
                    .map(|b| b.top + b.end - b.y)
                    .fold(pos.top, f32::max);
                pos.col = 0;
                if pos.top > 0.0
                    && !self.units[i].break_only
                    && self.units[i].bottom - self.units[i].top
                        > body_height(pos.page, pos.page_section) - pos.top
                {
                    (pos.page, pos.top) = (pos.page + 1, 0.0);
                }
            }
            // The next column is there to go on to only when the section
            // before has the same ones; among others the text would overlap.
            SectionStart::NewColumn
                if pos.col + 1 < cols && sec.same_columns(&self.sections[s - 1]) =>
            {
                pos.col += 1;
            }
            SectionStart::NewColumn | SectionStart::NewPage => {
                (pos.page, pos.col, pos.top) = (pos.page + 1, 0, 0.0)
            }
            SectionStart::EvenPage | SectionStart::OddPage => {
                // Page index 0 is page 1, an odd page.
                let want = usize::from(sec.start == SectionStart::EvenPage);
                pos.page += 1;
                if pos.page % 2 != want {
                    pos.page += 1;
                }
                (pos.col, pos.top) = (0, 0.0);
            }
        }
    }

    /// Place the bands of one section from unit `i` to `run.end`, returning
    /// the first unit after them.
    fn fill_section(
        &self,
        bands: &mut Vec<Band>,
        run: &SectionRun,
        mut i: usize,
        pos: &mut Place,
        body_height: &impl Fn(usize, usize) -> f32,
    ) -> usize {
        let units = self.units;
        loop {
            let room = body_height(pos.page, pos.page_section) - pos.top;
            let header = header_for(&units[i], self.headers, room, self.note_sep);
            // The room for a float on this page, unless the row would then
            // not fit. It takes in the header's.
            let Unit {
                gap, top, bottom, ..
            } = units[i];
            let fits = gap.page == pos.page && gap.height + bottom - top <= room;
            let lead = if fits { gap.height } else { 0.0 };
            let header_height = if lead > 0.0 {
                0.0
            } else {
                header.map_or(0.0, RepeatedHeader::height)
            };
            let (next, why) = column_end(
                units,
                self.keeps,
                i,
                run.end,
                room - header_height,
                self.note_sep,
                ColumnFlags {
                    next_section_on_new_page: run.next_on_new_page,
                    drop_before: pos.top == 0.0 && self.drops_before(i),
                    lead,
                },
            );
            let slot = BandSlot {
                page: pos.page,
                section: run.s,
                x: pos.col as f32 * run.stride,
                top: pos.top + header_height,
                w: self.sections[run.s].column_width,
                header,
                lead,
            };
            let mut placed = self.band(i, next, slot);
            if why == End::SectionMarkOverflow {
                placed.end = units[next - 2].bottom;
            }
            bands.push(placed);
            i = next;
            pos.last = why;
            if i >= run.end {
                break;
            }
            if matches!(why, End::Full | End::Column) && pos.col + 1 < run.cols {
                pos.col += 1;
            } else {
                (pos.page, pos.col, pos.top) = (pos.page + 1, 0, 0.0);
                pos.page_section = run.s;
            }
        }
        i
    }

    fn paginate(&self, page_height: impl Fn(usize, usize) -> f32) -> Vec<Band> {
        let body_height = |p, s| page_height(p, s).max(36.0);
        let units = self.units;
        let mut bands: Vec<Band> = Vec::new();
        if units.is_empty() {
            return vec![Band {
                y: 0.0,
                end: 0.0,
                page: 0,
                section: 0,
                x: 0.0,
                top: 0.0,
                w: 0.0,
                header: None,
                para: 0,
                line: 0,
                manual: false,
                lead: 0.0,
                unit: 0,
            }];
        }
        let mut pos = Place {
            page: 0,
            col: 0,
            top: 0.0,
            page_section: 0,
            last: End::Done,
        };
        let mut i = 0;
        for (s, sec) in self.sections.iter().enumerate() {
            let next_section = self.sections.get(s + 1);
            let next_on_new_page = next_section.is_some_and(|n| {
                matches!(
                    n.start,
                    SectionStart::NewPage | SectionStart::OddPage | SectionStart::EvenPage
                )
            });
            let end = next_section.map_or(units.len(), |n| {
                units.partition_point(|u| u.para < n.first_para)
            });
            if i >= end {
                continue;
            }
            let cols = sec.columns.max(1);
            let stride = sec.column_width + sec.spacing;
            let previous_page = pos.page;
            if !bands.is_empty() {
                self.start_section(&mut bands, s, i, &mut pos, &body_height);
            }
            if bands.is_empty() || pos.page != previous_page {
                pos.page_section = s;
            }
            let run = SectionRun {
                s,
                end,
                cols,
                stride,
                next_on_new_page,
            };
            i = self.fill_section(&mut bands, &run, i, &mut pos, &body_height);
        }
        bands
    }
}

/// The supplied height uses the section that starts the page. A
/// continuous section takes over the page geometry on its next page.
pub fn paginate_with_section_heights(
    units: &[Unit],
    keeps: &[Keeps],
    sections: &[SectionLayout],
    note_sep: f32,
    headers: &[Option<RepeatedHeader>],
    page_height: impl Fn(usize, usize) -> f32,
) -> Vec<Band> {
    Pager {
        units,
        keeps,
        sections,
        note_sep,
        headers,
    }
    .paginate(page_height)
}

/// Even out the columns of `sec` on `page`, the last bands in `bands`, by
/// finding the shortest height that still holds them all.
// Its one caller passes what column_end needs (units, keeps, the end and
// the note separator) and the page with its height. They have different
// types and no value of their own, so they stay separate.
#[allow(clippy::too_many_arguments)]
fn balance(
    bands: &mut Vec<Band>,
    units: &[Unit],
    keeps: &[Keeps],
    sec: &SectionLayout,
    end: usize,
    page: usize,
    height: f32,
    note_sep: f32,
    headers: &[Option<RepeatedHeader>],
) {
    let Some(last) = bands.last().copied() else {
        return;
    };
    let k = bands
        .iter()
        .rposition(|b| b.page != page || b.section != last.section)
        .map_or(0, |k| k + 1);
    let first = bands[k];
    let top = first.column_top();
    let room = height - top;
    let cols = sec.columns.max(1);
    let fill = |h: f32| {
        let mut out = Vec::new();
        let mut j = first.unit;
        for _ in 0..cols {
            let header = header_for(&units[j], headers, room, note_sep);
            let used = header.map_or(0.0, RepeatedHeader::height);
            let (next, why) = column_end(
                units,
                keeps,
                j,
                end,
                h - used,
                note_sep,
                ColumnFlags {
                    next_section_on_new_page: false,
                    drop_before: false,
                    lead: 0.0,
                },
            );
            out.push((j, next, header));
            j = next;
            if j >= end || why == End::Page {
                break;
            }
        }
        (j >= end).then_some(out)
    };
    let total = last.end - first.y;
    let (mut lo, mut hi) = (total / cols as f32, room);
    if fill(lo).is_none() {
        for _ in 0..16 {
            let mid = (lo + hi) / 2.0;
            if fill(mid).is_some() {
                hi = mid;
            } else {
                lo = mid;
            }
        }
    } else {
        hi = lo;
    }
    let Some(cols_out) = fill(hi) else {
        return;
    };
    bands.truncate(k);
    let stride = sec.column_width + sec.spacing;
    for (c, (a, b, header)) in cols_out.into_iter().enumerate() {
        let mut band = first;
        band.y = units[a].top;
        band.end = if b < units.len() {
            units[b].top
        } else {
            units[b - 1].bottom
        };
        band.x = c as f32 * stride;
        band.top = top + header.map_or(0.0, RepeatedHeader::height);
        band.header = header;
        band.lead = 0.0;
        band.para = units[a].para;
        band.line = units[a].line;
        band.manual = a > 0 && units[a - 1].hard_break;
        band.unit = a;
        bands.push(band);
    }
}

/// The first band on each page, as page starts. A page left blank to
/// start a section on an even or odd page starts where the next one does.
pub fn page_starts(bands: &[Band]) -> Vec<PageStart> {
    let pages = bands.last().map_or(1, |b| b.page + 1);
    (0..pages)
        .map(|k| {
            let b = bands
                .iter()
                .find(|b| b.page >= k)
                .copied()
                .unwrap_or(bands[bands.len() - 1]);
            PageStart {
                para: b.para,
                line: b.line,
                y: b.y,
                manual: b.page == k && b.manual,
            }
        })
        .collect()
}

/// The page holding continuous y `y`.
pub fn page_at(pages: &[PageStart], y: f32) -> usize {
    pages.partition_point(|p| p.y <= y).saturating_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Line;

    /// A paragraph of `n` lines, each 10 points tall.
    fn para(n: usize) -> ParaLayout {
        let mut l = ParaLayout::default();
        for k in 0..n {
            l.lines.push(Line {
                first: 0,
                last: 0,
                start: 0,
                end: 0,
                top: 10.0 * k as f32,
                height: 10.0,
                spare: 0.0,
                text: (0.0, 10.0),
                baseline: 8.0,
                end_x: 0.0,
                left: 0.0,
                hard_break: false,
                column_break: false,
                changed: false,
            });
        }
        l.height = 10.0 * n as f32;
        l
    }

    fn run(paras: &[ParaLayout], keeps: &[Keeps], height: f32) -> Vec<(usize, usize)> {
        let mut tops = Vec::new();
        let mut y = 0.0;
        for p in paras {
            tops.push(y);
            y += p.height;
        }
        let refs: Vec<&ParaLayout> = paras.iter().collect();
        paginate(&refs, &tops, keeps, height)
            .iter()
            .map(|p| (p.para, p.line))
            .collect()
    }

    #[test]
    fn breaks_when_a_line_does_not_fit() {
        let paras: Vec<_> = (0..10).map(|_| para(1)).collect();
        assert_eq!(run(&paras, &[], 35.0), [(0, 0), (3, 0), (6, 0), (9, 0)]);
    }

    #[test]
    fn pages_can_have_different_body_heights() {
        let paras: Vec<_> = (0..14).map(|_| para(1)).collect();
        let mut tops = Vec::new();
        let mut y = 0.0;
        for para in &paras {
            tops.push(y);
            y += para.height;
        }
        let units: Vec<_> = paras
            .iter()
            .enumerate()
            .flat_map(|(i, layout)| line_units(i, layout, tops[i]))
            .collect();
        let bands = paginate_sections(&units, &[], &[SectionLayout::default()], &[40.0, 60.0], 0.0);
        assert_eq!(
            bands.iter().map(|band| band.para).collect::<Vec<_>>(),
            [0, 4, 10]
        );
    }

    #[test]
    fn space_before_is_dropped_at_the_top_of_a_page_but_not_on_the_first() {
        // Each paragraph is 30 pt with 10 pt of that space before it.
        let mut paras: Vec<_> = (0..4).map(|_| para(2)).collect();
        for p in &mut paras {
            p.lines.iter_mut().for_each(|l| l.top += 10.0);
            p.height = 30.0;
            p.before = 10.0;
            p.space_before = 10.0;
        }
        let mut tops = Vec::new();
        for i in 0..paras.len() {
            tops.push(30.0 * i as f32);
        }
        let units: Vec<_> = paras
            .iter()
            .enumerate()
            .flat_map(|(i, l)| line_units(i, l, tops[i]))
            .collect();
        let bands = paginate_sections(&units, &[], &[SectionLayout::default()], &[50.0], 0.0);
        assert_eq!(bands[0].y, 0.0);
        let starts: Vec<_> = bands.iter().skip(1).filter(|b| b.line == 0).collect();
        assert!(bands.len() > 2 && !starts.is_empty());
        // A page that starts on a paragraph's first line begins 10 pt into
        // the paragraph, below its space before.
        for b in starts {
            assert_eq!(b.y, tops[b.para] + 10.0);
        }
    }

    #[test]
    fn a_line_of_only_a_page_break_never_needs_room_of_its_own() {
        // Two 20 pt lines fill a 40 pt page; the break line after them
        // takes no room, so it stays on that page and the text after it
        // starts the next one.
        let mut units: Vec<_> = (0..3)
            .flat_map(|i| line_units(i, &para(1), 20.0 * i as f32))
            .collect();
        units[2].break_only = true;
        units[2].hard_break = true;
        let bands = paginate_sections(&units, &[], &[SectionLayout::default()], &[40.0], 0.0);
        assert_eq!(bands.len(), 1);
        assert_eq!(bands[0].page, 0);
    }

    #[test]
    fn the_room_a_line_multiple_adds_may_hang_past_the_page() {
        let mut units: Vec<_> = (0..2)
            .flat_map(|i| line_units(i, &para(1), 40.0 * i as f32))
            .collect();
        let page = |units: &[Unit]| {
            paginate_sections(units, &[], &[SectionLayout::default()], &[45.0], 0.0).len()
        };
        assert_eq!(page(&units), 2);
        units[1].spare = 10.0;
        assert_eq!(page(&units), 1);
    }

    #[test]
    fn widow_control_keeps_two_lines_together() {
        // Five lines on a four-line page: the last two go over.
        assert_eq!(run(&[para(5)], &[], 40.0), [(0, 0), (0, 3)]);
        // A paragraph starting on the last line moves whole.
        let paras = [para(3), para(3)];
        assert_eq!(run(&paras, &[], 40.0), [(0, 0), (1, 0)]);
        // A paragraph with widow control off splits wherever the page ends.
        let off = [Keeps {
            widow_control: false,
            ..Keeps::default()
        }];
        assert_eq!(run(&[para(5)], &off, 40.0), [(0, 0), (0, 4)]);
    }

    #[test]
    fn keeps_and_page_break_before() {
        let mut keeps = vec![Keeps::default(); 3];
        keeps[1].keep_together = true;
        let paras = [para(2), para(3), para(1)];
        assert_eq!(run(&paras, &keeps, 40.0), [(0, 0), (1, 0)]);

        // A heading (para 1) kept with the paragraph after it, which only
        // gets one line on the page: both move.
        let mut keeps = vec![Keeps::default(); 3];
        keeps[1].keep_with_next = true;
        let paras = [para(2), para(1), para(3)];
        assert_eq!(run(&paras, &keeps, 40.0), [(0, 0), (1, 0)]);

        let mut keeps = vec![Keeps::default(); 2];
        keeps[1].page_break_before = true;
        assert_eq!(run(&[para(1), para(1)], &keeps, 100.0), [(0, 0), (1, 0)]);
    }

    #[test]
    fn manual_page_breaks() {
        let mut p = para(1);
        p.lines[0].hard_break = true;
        assert_eq!(run(&[p, para(1)], &[], 100.0), [(0, 0), (1, 0)]);
    }

    #[test]
    fn finds_the_page_for_a_y() {
        let pages = [
            PageStart {
                para: 0,
                line: 0,
                y: 0.0,
                manual: false,
            },
            PageStart {
                para: 3,
                line: 0,
                y: 30.0,
                manual: false,
            },
        ];
        assert_eq!(page_at(&pages, 0.0), 0);
        assert_eq!(page_at(&pages, 29.0), 0);
        assert_eq!(page_at(&pages, 30.0), 1);
        assert_eq!(page_at(&pages, 300.0), 1);
    }

    fn sections(paras: &[ParaLayout], secs: &[SectionLayout], height: f32) -> Vec<Band> {
        let mut tops = Vec::new();
        let mut y = 0.0;
        for p in paras {
            tops.push(y);
            y += p.height;
        }
        let units: Vec<Unit> = paras
            .iter()
            .enumerate()
            .flat_map(|(i, l)| line_units(i, l, tops[i]))
            .collect();
        paginate_sections(&units, &[], secs, &[height], 0.0)
    }

    fn cols(first_para: usize, start: SectionStart, columns: usize) -> SectionLayout {
        SectionLayout {
            first_para,
            start,
            columns,
            column_width: 100.0,
            spacing: 20.0,
        }
    }

    #[test]
    fn overflow_of_a_blank_section_marker_does_not_make_a_page() {
        let one_line = para(1);
        let units: Vec<_> = [0.0, 35.0, 45.0]
            .into_iter()
            .enumerate()
            .flat_map(|(i, top)| line_units(i, &one_line, top))
            .collect();
        let mut keeps = [Keeps::default(); 3];
        keeps[1].blank_section_break = true;
        let first = cols(0, SectionStart::NewPage, 1);
        let next = cols(2, SectionStart::NewPage, 1);
        let pages = |keeps: &[Keeps], next| {
            paginate_sections(&units, keeps, &[first, next], &[40.0], 0.0)
                .iter()
                .map(|b| (b.page, b.para))
                .collect::<Vec<_>>()
        };
        assert_eq!(pages(&keeps, next), [(0, 0), (1, 2)]);
        assert_eq!(
            pages(&keeps, cols(2, SectionStart::OddPage, 1)),
            [(0, 0), (2, 2)]
        );
        keeps[1].page_break_before = true;
        assert_eq!(pages(&keeps, next), [(0, 0), (1, 1), (2, 2)]);
        assert_eq!(pages(&[], next), [(0, 0), (1, 1), (2, 2)]);
    }

    /// Found by fuzzing: a paragraph flagged as a blank marker that has
    /// several lines lost its last line when that line did not fit.
    #[test]
    fn only_an_empty_marker_line_is_left_off_the_page() {
        let units: Vec<_> = [(0, para(4), 0.0), (1, para(1), 40.0)]
            .into_iter()
            .flat_map(|(i, p, top)| line_units(i, &p, top))
            .collect();
        let mut keeps = [Keeps::default(); 2];
        keeps[0].blank_section_break = true;
        let secs = [
            cols(0, SectionStart::NewPage, 1),
            cols(1, SectionStart::NewPage, 1),
        ];
        let bands = paginate_sections(&units, &keeps, &secs, &[36.0], 0.0);
        let placed: Vec<_> = bands.iter().map(|b| (b.page, b.para, b.line)).collect();
        assert_eq!(placed, [(0, 0, 0), (1, 0, 2), (2, 1, 0)]);
        for pair in bands.windows(2) {
            assert_eq!(pair[0].end, pair[1].y, "every line is on a page");
        }
    }

    #[test]
    fn a_continuous_section_uses_its_height_on_the_next_page() {
        let line = para(1);
        let units: Vec<_> = (0..10)
            .flat_map(|i| line_units(i, &line, i as f32 * 10.0))
            .collect();
        let sections = [
            cols(0, SectionStart::NewPage, 1),
            cols(2, SectionStart::NoBreak, 1),
        ];
        let bands =
            paginate_with_section_heights(&units, &[], &sections, 0.0, &[], |_, s| [40.0, 60.0][s]);
        let starts: Vec<_> = bands.iter().map(|b| (b.page, b.section, b.para)).collect();
        assert_eq!(starts, [(0, 0, 0), (0, 1, 2), (1, 1, 4)]);
    }

    #[test]
    fn columns_fill_side_by_side() {
        let paras: Vec<_> = (0..10).map(|_| para(1)).collect();
        let b = sections(&paras, &[cols(0, SectionStart::NewPage, 2)], 40.0);
        let at: Vec<_> = b.iter().map(|b| (b.page, b.x, b.para)).collect();
        assert_eq!(at, [(0, 0.0, 0), (0, 120.0, 4), (1, 0.0, 8)]);
    }

    #[test]
    fn the_room_above_a_row_counts_only_on_the_page_it_is_for() {
        // Eight 10 pt rows, the fifth 5 pt further down for page `page`.
        let bands = |page: usize| {
            let units: Vec<_> = (0..8)
                .flat_map(|i| {
                    let gap = if i < 4 { 0.0 } else { 5.0 };
                    let mut row = line_units(i, &para(1), 10.0 * i as f32 + gap);
                    row[0].gap.height = if i == 4 { 5.0 } else { 0.0 };
                    row[0].gap.page = page;
                    row
                })
                .collect();
            let bands = paginate_sections(&units, &[], &[SectionLayout::default()], &[40.0], 0.0);
            let of = |b: &Band| (b.page, b.para, b.y, b.end, b.lead);
            bands.iter().map(of).collect::<Vec<_>>()
        };
        // On page 2 the room is at its top, and a row goes over to page 3.
        let on_two = [
            (0, 0, 0.0, 40.0, 0.0),
            (1, 4, 40.0, 75.0, 5.0),
            (2, 7, 75.0, 85.0, 0.0),
        ];
        assert_eq!(bands(1), on_two);
        // Meant for page 1, whose foot the row did not fit on.
        let on_one = [(0, 0, 0.0, 40.0, 0.0), (1, 4, 45.0, 85.0, 0.0)];
        assert_eq!(bands(0), on_one);
    }

    /// A section of three columns was drawn over the one column before it.
    #[test]
    fn a_new_column_section_with_other_columns_starts_a_page() {
        let paras: Vec<_> = (0..4).map(|_| para(1)).collect();
        let at = |before: usize, after: usize| -> Vec<_> {
            let secs = [
                cols(0, SectionStart::NewPage, before),
                cols(2, SectionStart::NewColumn, after),
            ];
            let bands = sections(&paras, &secs, 100.0);
            bands.iter().map(|b| (b.page, b.x, b.para)).collect()
        };
        assert_eq!(at(1, 3), [(0, 0.0, 0), (1, 0.0, 2)]);
        assert_eq!(at(3, 2), [(0, 0.0, 0), (1, 0.0, 2)]);
        assert_eq!(at(3, 3), [(0, 0.0, 0), (0, 120.0, 2)]);
    }

    #[test]
    fn a_column_break_starts_the_next_column_and_after_the_last_the_next_page() {
        let mut paras: Vec<_> = (0..4).map(|_| para(1)).collect();
        paras[0].lines[0].hard_break = true;
        paras[0].lines[0].column_break = true;
        let b = sections(&paras, &[cols(0, SectionStart::NewPage, 2)], 100.0);
        let at: Vec<_> = b.iter().map(|b| (b.page, b.x, b.para)).collect();
        assert_eq!(at, [(0, 0.0, 0), (0, 120.0, 1)]);
        // In one column it is a page break, as in Word.
        let b = sections(&paras, &[cols(0, SectionStart::NewPage, 1)], 100.0);
        let at: Vec<_> = b.iter().map(|b| (b.page, b.para)).collect();
        assert_eq!(at, [(0, 0), (1, 1)]);
        // A break in the last column goes on to the next page.
        paras[1].lines[0].hard_break = true;
        paras[1].lines[0].column_break = true;
        let b = sections(&paras, &[cols(0, SectionStart::NewPage, 2)], 100.0);
        let at: Vec<_> = b.iter().map(|b| (b.page, b.x, b.para)).collect();
        assert_eq!(at, [(0, 0.0, 0), (0, 120.0, 1), (1, 0.0, 2)]);
    }

    #[test]
    fn continuous_section_balances_the_columns_above() {
        // Six lines in two columns, then a one-column section with no
        // break: three lines a column, and the new section below them.
        let paras: Vec<_> = (0..8).map(|_| para(1)).collect();
        let secs = [
            cols(0, SectionStart::NewPage, 2),
            cols(6, SectionStart::NoBreak, 1),
        ];
        let b = sections(&paras, &secs, 100.0);
        let at: Vec<_> = b.iter().map(|b| (b.page, b.x, b.top, b.para)).collect();
        assert_eq!(
            at,
            [(0, 0.0, 0.0, 0), (0, 120.0, 0.0, 3), (0, 0.0, 30.0, 6)]
        );
    }

    #[test]
    fn odd_page_sections_leave_a_blank_page() {
        let paras: Vec<_> = (0..2).map(|_| para(1)).collect();
        let secs = [
            cols(0, SectionStart::NewPage, 1),
            cols(1, SectionStart::OddPage, 1),
        ];
        let b = sections(&paras, &secs, 100.0);
        assert_eq!(b.iter().map(|b| b.page).collect::<Vec<_>>(), [0, 2]);
        let pages = page_starts(&b);
        assert_eq!(pages.len(), 3);
        assert_eq!(pages[1].y, pages[2].y);
    }
}
