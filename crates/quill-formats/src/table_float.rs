//! A floating table's place as one line of text, for ODT and HTML. Neither
//! has a form of it that Quill reads, so it goes in an attribute of Quill's
//! own: across, from what, down, from what, then the room kept from the
//! text on the left, top, right and bottom, in twips.

use quill_core::props::{Padding, TableFloat};
use quill_core::{FrameH, FrameRel, FrameV};

fn rel(r: FrameRel) -> &'static str {
    match r {
        FrameRel::Column => "column",
        FrameRel::Margin => "margin",
        FrameRel::Page => "page",
    }
}

pub(crate) fn write(f: &TableFloat) -> String {
    let h = match f.h {
        FrameH::Left => "left".into(),
        FrameH::Center => "center".into(),
        FrameH::Right => "right".into(),
        FrameH::Inside => "inside".into(),
        FrameH::Outside => "outside".into(),
        FrameH::At(t) => t.to_string(),
    };
    let v = match f.v {
        FrameV::InLine => "inline".into(),
        FrameV::Top => "top".into(),
        FrameV::Center => "center".into(),
        FrameV::Bottom => "bottom".into(),
        FrameV::At(t) => t.to_string(),
    };
    let from = f.from_text;
    format!(
        "{h} {} {v} {} {} {} {} {}",
        rel(f.h_rel),
        rel(f.v_rel),
        from.left,
        from.top,
        from.right,
        from.bottom
    )
}

/// The same place as Word writes it in HTML. It pastes from HTML in
/// preference to RTF, and floats a table only when told this way.
pub(crate) fn word_css(f: &TableFloat) -> String {
    let pt = |t: i32| format!("{}pt", t as f32 / 20.0);
    let h = match f.h {
        FrameH::Left => "left".into(),
        FrameH::Center => "center".into(),
        FrameH::Right => "right".into(),
        FrameH::Inside => "inside".into(),
        FrameH::Outside => "outside".into(),
        FrameH::At(t) => pt(t),
    };
    let v = match f.v {
        FrameV::InLine => pt(0),
        FrameV::Top => "top".into(),
        FrameV::Center => "middle".into(),
        FrameV::Bottom => "bottom".into(),
        FrameV::At(t) => pt(t),
    };
    // Word calls the column's top the paragraph.
    let down_from = match f.v_rel {
        FrameRel::Column => "paragraph",
        other => rel(other),
    };
    let from = f.from_text;
    format!(
        "mso-table-lspace:{};mso-table-rspace:{};mso-table-tspace:{};mso-table-bspace:{};\
         mso-table-anchor-vertical:{down_from};mso-table-anchor-horizontal:{};\
         mso-table-left:{h};mso-table-top:{v};",
        pt(from.left),
        pt(from.right),
        pt(from.top),
        pt(from.bottom),
        rel(f.h_rel),
    )
}

/// None for text that is not a whole, well formed position.
pub(crate) fn read(text: &str) -> Option<TableFloat> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let [h, h_rel, v, v_rel, left, top, right, bottom] = words[..] else {
        return None;
    };
    let rel = |word| match word {
        "column" => Some(FrameRel::Column),
        "margin" => Some(FrameRel::Margin),
        "page" => Some(FrameRel::Page),
        _ => None,
    };
    let h = match h {
        "left" => FrameH::Left,
        "center" => FrameH::Center,
        "right" => FrameH::Right,
        "inside" => FrameH::Inside,
        "outside" => FrameH::Outside,
        t => FrameH::At(t.parse().ok()?),
    };
    let v = match v {
        "inline" => FrameV::InLine,
        "top" => FrameV::Top,
        "center" => FrameV::Center,
        "bottom" => FrameV::Bottom,
        t => FrameV::At(t.parse().ok()?),
    };
    Some(TableFloat {
        h,
        h_rel: rel(h_rel)?,
        v,
        v_rel: rel(v_rel)?,
        from_text: Padding {
            left: left.parse().ok()?,
            top: top.parse().ok()?,
            right: right.parse().ok()?,
            bottom: bottom.parse().ok()?,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use quill_core::Document;
    use quill_core::para::Mark;

    fn floats(doc: &Document) -> Vec<Option<TableFloat>> {
        doc.main
            .paras
            .iter()
            .filter(|p| p.mark == Mark::RowEnd)
            .map(|p| p.row.as_ref().and_then(|r| r.float))
            .collect()
    }

    #[test]
    fn a_floating_table_keeps_its_place_in_every_format() {
        let places = [
            TableFloat::default(),
            TableFloat {
                h: FrameH::At(2000),
                h_rel: FrameRel::Page,
                v: FrameV::Bottom,
                v_rel: FrameRel::Margin,
                from_text: Padding {
                    left: 100,
                    top: 40,
                    right: 200,
                    bottom: 60,
                },
            },
            TableFloat {
                h: FrameH::Outside,
                h_rel: FrameRel::Margin,
                v: FrameV::At(720),
                v_rel: FrameRel::Page,
                from_text: Padding::default(),
            },
        ];
        for place in places {
            let rtf = br"{\rtf1 \trowd\cellx3000 \pard\intbl a\cell\row \trowd\cellx3000 \pard\intbl b\cell\row \pard After\par}";
            let mut doc = crate::rtf::read(rtf).unwrap();
            for p in &mut doc.main.paras {
                if let Some(row) = p.row.as_deref_mut() {
                    row.float = Some(place);
                }
            }
            let want = vec![Some(place); 2];
            let native = crate::native::read(&crate::native::write(&doc, 0)).unwrap();
            assert_eq!(floats(&native), want, "QWP");
            let docx = crate::docx::read(&crate::docx::write(&doc, 0)).unwrap();
            assert_eq!(floats(&docx), want, "DOCX");
            let back = crate::rtf::read(&crate::rtf::write(&doc)).unwrap();
            assert_eq!(floats(&back), want, "RTF");
            let odt = crate::odt_read::read(&crate::odt::write(&doc, 0)).unwrap();
            assert_eq!(floats(&odt), want, "ODT");
            let html = crate::html::read_file(&crate::html::write(&doc)).unwrap();
            assert_eq!(floats(&html.0), want, "HTML");
            let copied = crate::html::write_clipboard(&doc, true);
            assert!(copied.contains(&word_css(&place)), "clipboard");
            let file = String::from_utf8(crate::html::write(&doc)).unwrap();
            assert!(!file.contains("mso-"), "a file");
        }
        assert_eq!(
            word_css(&TableFloat::default()),
            "mso-table-lspace:9pt;mso-table-rspace:9pt;mso-table-tspace:0pt;\
             mso-table-bspace:0pt;mso-table-anchor-vertical:paragraph;\
             mso-table-anchor-horizontal:column;mso-table-left:left;mso-table-top:0pt;"
        );
        assert_eq!(read("left column"), None);
        assert_eq!(read("left column 0 column 1 2 3 x"), None);
    }
}
