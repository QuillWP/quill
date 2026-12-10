//! Exercise layout, hit-testing and pagination with bounded, valid documents.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quill_core::para::chars;
use quill_core::{CharProps, ParaProps, Paragraph, SectionStart};
use quill_layout::paginate::{
    Keeps, SectionLayout, Unit, line_units, page_at, page_starts, paginate_sections,
};
use quill_layout::{Catalog, Fonts, LayoutOptions, ParaLayout, layout_paragraph};
use std::cell::RefCell;

thread_local! {
    static FONTS: RefCell<Fonts> = {
        let fonts = Fonts::new(Catalog::scan_system());
        assert!(
            !fonts.family_names().is_empty(),
            "pagination fuzzing needs an installed font"
        );
        RefCell::new(fonts)
    };
}

fn check_carets(text: &str, layout: &ParaLayout) {
    assert!(!layout.lines.is_empty());
    assert!(layout.height.is_finite() && layout.height > 0.0);
    for (index, line) in layout.lines.iter().enumerate() {
        assert!(line.start <= line.end);
        assert!(text.is_char_boundary(line.start));
        assert!(text.is_char_boundary(line.end));
        assert!(line.top.is_finite() && line.height.is_finite());
        let positions = [line.left - 1.0, (line.left + line.end_x) / 2.0, line.end_x + 1.0];
        for x in positions {
            let (offset, upstream) = layout.hit(index, x);
            assert!(text.is_char_boundary(offset));
            let (line, caret_x) = layout.caret(offset, upstream);
            assert!(line < layout.lines.len() && caret_x.is_finite());
        }
    }
    for offset in text.char_indices().map(|(i, _)| i).chain([text.len()]) {
        for upstream in [true, false] {
            let (line, x) = layout.caret(offset, upstream);
            assert!(line < layout.lines.len() && x.is_finite());
        }
    }
}

fn exercise(data: &[u8], fonts: &mut Fonts) {
    let mut units = Vec::new();
    let mut keeps = Vec::new();
    let mut sections = vec![SectionLayout {
        columns: 2,
        column_width: 96.0,
        spacing: 12.0,
        ..SectionLayout::default()
    }];
    let mut y = 0.0;
    for (para, bytes) in data.chunks(8).take(16).enumerate() {
        let flags = bytes[0];
        let section_starts = [
            SectionStart::NoBreak,
            SectionStart::NewColumn,
            SectionStart::NewPage,
            SectionStart::OddPage,
            SectionStart::EvenPage,
        ];
        if para > 0 && flags & 16 != 0 {
            sections.push(SectionLayout {
                first_para: para,
                start: section_starts[(flags as usize >> 5) % section_starts.len()],
                columns: 1 + usize::from(flags & 32 != 0),
                ..sections[0]
            });
        }
        keeps.push(Keeps {
            page_break_before: flags & 1 != 0,
            keep_with_next: flags & 2 != 0,
            keep_together: flags & 4 != 0,
            blank_section_break: flags & 64 != 0,
widow_control: flags & 8 != 0,
        });
        let mut text = String::new();
        let words = ["word ", "café ", "e\u{301} ", "漢字 ", "שלום ", "👩\u{200d}💻 ", "\t"];
        for &byte in &bytes[1..] {
            match byte & 15 {
                0 => text.push(chars::LINE_BREAK),
                1 => text.push(chars::PAGE_BREAK),
                n => text.push_str(words[n as usize % words.len()]),
            }
        }
        let paragraph = Paragraph::with_text(&text, CharProps::default(), ParaProps::default());
        let options = LayoutOptions {
            width: sections.last().unwrap().column_width,
            ..LayoutOptions::default()
        };
        let layout = layout_paragraph(&paragraph, &|_| "Helvetica".into(), fonts, &options);
        check_carets(&text, &layout);

        // Pagination takes each table row as a single unit, even when the
        // text in a cell wraps. A row's cell layout is independent.
        if flags & 128 != 0 {
            units.push(Unit {
                para,
                line: 0,
                top: y,
                bottom: y + layout.height,
                first: true,
                last: true,
                hard_break: false,
                column_break: false,
                notes: 0.0,
            });
        } else {
            units.extend(line_units(para, &layout, y));
        }
        if flags & 64 != 0 {
            units.last_mut().unwrap().notes = 12.0;
        }
        y += layout.height;
    }
    if units.is_empty() {
        return;
    }
    let bands = paginate_sections(&units, &keeps, &sections, &[36.0, 64.0, 96.0], 4.0);
    assert!(!bands.is_empty() && bands.len() <= units.len());
    assert_eq!(bands[0].y, units[0].top);
    assert_eq!(bands.last().unwrap().end, units.last().unwrap().bottom);
    for band in &bands {
        assert!(band.y.is_finite() && band.end.is_finite());
        assert!(band.y <= band.end);
        assert!(band.section < sections.len());
        assert!(units.iter().any(|unit| {
            (unit.para, unit.line, unit.top) == (band.para, band.line, band.y)
        }));
    }
    for pair in bands.windows(2) {
        assert!((pair[0].para, pair[0].line) < (pair[1].para, pair[1].line));
        assert!(pair[0].page <= pair[1].page);
        assert_eq!(pair[0].end, pair[1].y);
    }
    let pages = page_starts(&bands);
    for page in &pages {
        assert_eq!(
            page_at(&pages, page.y),
            pages.iter().rposition(|start| start.y <= page.y).unwrap()
        );
    }
}

fuzz_target!(|data: &[u8]| FONTS.with_borrow_mut(|fonts| exercise(data, fonts)));
