//! Pictures, text boxes and frames, from DrawingML and VML.

use super::{Part, Reader, descendant};
use crate::report as notes;
use crate::xml::Element;
use quill_core::para::{Mark, Paragraph, chars};
use quill_core::props::CharProps;
use std::collections::HashMap;
use std::sync::Arc;

/// The text boxes in a drawing, not counting boxes inside boxes.
fn text_boxes<'e>(e: &'e Element, positioned: bool, out: &mut Vec<(&'e Element, bool)>) {
    let positioned = positioned
        || e.name == "anchor"
        || (e.attr("style").is_some()
            && vml_style(e)
                .get("position")
                .is_some_and(|v| v.eq_ignore_ascii_case("absolute")));
    match e.name.as_str() {
        "txbxContent" => out.push((e, positioned)),
        // Word gives each shape twice: a modern Choice and an old VML
        // Fallback. Read only the first.
        "AlternateContent" => {
            if let Some(first) = e
                .elements()
                .find(|x| x.name == "Choice" || x.name == "Fallback")
            {
                text_boxes(first, positioned, out);
            }
        }
        _ => {
            for c in e.elements() {
                text_boxes(c, positioned, out);
            }
        }
    }
}

/// The first VML shape in a `w:pict` or `w:object`: the element that
/// carries its CSS-like style.
pub(super) fn vml_shape(e: &Element) -> Option<&Element> {
    e.elements()
        .find(|c| c.attr("style").is_some())
        .or_else(|| e.elements().find_map(vml_shape))
}

/// A VML style ("position:absolute;width:2in") as lower-case properties.
pub(super) fn vml_style(shape: &Element) -> HashMap<String, String> {
    shape
        .attr("style")
        .unwrap_or_default()
        .split(';')
        .filter_map(|d| d.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect()
}

/// A VML length in twips: pt, in, cm, mm, pc or px (a plain number is in
/// pixels, as in CSS).
pub(super) fn vml_length(v: &str) -> Option<i32> {
    let v = v.trim();
    let split = v
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+'))
        .unwrap_or(v.len());
    let n: f64 = v[..split].parse().ok()?;
    let per = match v[split..].trim() {
        "pt" => 20.0,
        "in" => 1440.0,
        "cm" => 1440.0 / 2.54,
        "mm" => 144.0 / 2.54,
        "pc" => 240.0,
        "px" | "" => 15.0,
        _ => return None,
    };
    let t = n * per;
    t.is_finite()
        .then(|| t.clamp(-31_680.0, 31_680.0).round() as i32)
}

/// Whether the text flows round a VML shape. Without a `w10:wrap` type
/// the shape is in front of the text (or behind it), and the text runs
/// under it.
pub(super) fn vml_wraps(e: &Element) -> bool {
    descendant(e, "wrap")
        .and_then(|w| w.attr("type"))
        .is_some_and(|t| t != "none")
}

/// Where an absolutely placed VML shape sits, as a frame; None for one
/// that sits in the text.
pub(super) fn vml_frame(style: &HashMap<String, String>) -> Option<quill_core::Frame> {
    use quill_core::{FrameH, FrameRel, FrameV};
    if style.get("position").map(String::as_str) != Some("absolute") {
        return None;
    }
    let get = |k: &str| style.get(k).map(String::as_str);
    let len = |k: &str| get(k).and_then(vml_length).unwrap_or(0);
    let h_rel = match get("mso-position-horizontal-relative") {
        Some("margin") => FrameRel::Margin,
        Some("page" | "left-margin-area" | "right-margin-area") => FrameRel::Page,
        _ => FrameRel::Column,
    };
    let h = match get("mso-position-horizontal") {
        Some("center") => FrameH::Center,
        Some("right") => FrameH::Right,
        Some("inside") => FrameH::Inside,
        Some("outside") => FrameH::Outside,
        Some("left") => FrameH::Left,
        _ => FrameH::At(len("margin-left") + len("left")),
    };
    let v_rel = match get("mso-position-vertical-relative") {
        Some("margin") => Some(FrameRel::Margin),
        Some("page" | "top-margin-area" | "bottom-margin-area") => Some(FrameRel::Page),
        _ => None,
    };
    let v = match (v_rel, get("mso-position-vertical")) {
        (None, _) => FrameV::InLine,
        (Some(_), Some("center")) => FrameV::Center,
        (Some(_), Some("bottom")) => FrameV::Bottom,
        (Some(_), Some("top")) => FrameV::Top,
        (Some(_), _) => FrameV::At(len("margin-top") + len("top")),
    };
    let from_text = len("mso-wrap-distance-left").max(len("mso-wrap-distance-right"));
    Some(quill_core::Frame {
        h,
        h_rel,
        v,
        v_rel: v_rel.unwrap_or(FrameRel::Margin),
        width: None,
        from_text: from_text.clamp(0, 1440),
        ..quill_core::Frame::default()
    })
}

/// A drawing's page or text-relative position as a frame.
fn anchor_frame(a: &Element) -> quill_core::Frame {
    use quill_core::{FrameH, FrameRel, FrameV};
    let emu = |text: String| text.trim().parse::<i64>().ok().map(|e| (e / 635) as i32);
    let place = |name: &str| {
        let p = a.child(name);
        let from = p.and_then(|p| p.attr("relativeFrom")).unwrap_or_default();
        let align = p
            .and_then(|p| p.child("align"))
            .map(|x| x.text().trim().to_string());
        let offset = p
            .and_then(|p| p.child("posOffset"))
            .and_then(|x| emu(x.text()));
        (from.to_string(), align, offset)
    };
    let (from, align, offset) = place("positionH");
    let h_rel = match from.as_str() {
        "margin" => FrameRel::Margin,
        "page" | "leftMargin" | "rightMargin" | "insideMargin" | "outsideMargin" => FrameRel::Page,
        _ => FrameRel::Column,
    };
    let h = match (from.as_str(), align.as_deref(), offset) {
        ("rightMargin", _, _) => FrameH::Right,
        (_, Some("center"), _) => FrameH::Center,
        (_, Some("right"), _) => FrameH::Right,
        (_, Some("inside"), _) => FrameH::Inside,
        (_, Some("outside"), _) => FrameH::Outside,
        (_, None, Some(t)) => FrameH::At(t),
        _ => FrameH::Left,
    };
    let (from, align, offset) = place("positionV");
    let v_rel = match from.as_str() {
        "margin" => FrameRel::Margin,
        _ => FrameRel::Page,
    };
    let v = match (from.as_str(), align.as_deref(), offset) {
        ("margin" | "page" | "topMargin", Some("center"), _) => FrameV::Center,
        ("margin" | "page", Some("bottom"), _) | ("bottomMargin", _, _) => FrameV::Bottom,
        ("margin" | "page" | "topMargin", Some(_), _) => FrameV::Top,
        ("margin" | "page" | "topMargin", None, Some(t)) => FrameV::At(t),
        ("paragraph" | "line", None, Some(t)) if t != 0 => FrameV::At(t),
        _ => FrameV::InLine,
    };
    let dist = |n: &str| a.attr(n).and_then(|v| emu(v.to_string())).unwrap_or(0);
    quill_core::Frame {
        h,
        h_rel,
        v,
        v_rel: match (from.as_str(), v) {
            (_, FrameV::InLine) => FrameRel::Margin,
            ("paragraph" | "line", _) => FrameRel::Column,
            _ => v_rel,
        },
        width: None,
        from_text: dist("distL").max(dist("distR")).clamp(0, 1440),
        ..quill_core::Frame::default()
    }
}

/// A `w:framePr` as a frame.
pub(super) fn read_frame(x: &Element) -> quill_core::Frame {
    use quill_core::{FrameH, FrameRel, FrameV};
    let rel = |v: Option<&str>| match v {
        Some("page") => FrameRel::Page,
        Some("margin") => FrameRel::Margin,
        _ => FrameRel::Column,
    };
    let drop = x.attr("dropCap").filter(|v| *v != "none");
    let h = match (x.attr("xAlign"), x.int("x")) {
        (Some("center"), _) => FrameH::Center,
        (Some("right"), _) => FrameH::Right,
        (Some("inside"), _) => FrameH::Inside,
        (Some("outside"), _) => FrameH::Outside,
        (Some(_), _) => FrameH::Left,
        (None, Some(t)) => FrameH::At(t),
        (None, None) => FrameH::Left,
    };
    let v_anchor = x.attr("vAnchor");
    let v = match (x.attr("yAlign"), x.int("y")) {
        (Some("center"), _) => FrameV::Center,
        (Some("bottom"), _) => FrameV::Bottom,
        (Some("inline"), _) => FrameV::InLine,
        (Some(_), _) => FrameV::Top,
        // Anchored to the text with no offset: where the paragraph is.
        (None, Some(t)) if t != 0 || v_anchor != Some("text") => FrameV::At(t),
        _ => FrameV::InLine,
    };
    quill_core::Frame {
        // Word marks a drop cap as centered on the page, but positions it
        // at the paragraph's first line. Quill frames use ordinary frame
        // coordinates, so keep the cap at the start of its text column.
        h: if drop.is_some() { FrameH::Left } else { h },
        // ECMA's omitted default is page, but Microsoft Word uses text for
        // both omitted anchors. Follow the producer whose files we read.
        h_rel: if drop.is_some() {
            FrameRel::Column
        } else {
            rel(x.attr("hAnchor"))
        },
        v,
        v_rel: if v == FrameV::InLine {
            // The anchor is semantically unused for an inline frame; keep
            // Quill's latent default so its own round trip remains exact.
            FrameRel::Margin
        } else {
            match v_anchor {
                Some("page") => FrameRel::Page,
                Some("margin") => FrameRel::Margin,
                _ => FrameRel::Column,
            }
        },
        width: x.int("w").filter(|w| *w > 0),
        from_text: x.int("hSpace").unwrap_or(0),
        drop_lines: if drop.is_some() {
            x.int("lines").unwrap_or(3).clamp(1, 10) as u8
        } else {
            0
        },
        in_margin: drop == Some("margin"),
        // Older Quill documents used a private attribute beside wrap="around".
        overlay: x.attr("wrap") == Some("none") || x.attr("overlay") == Some("1"),
        avoid_body: x.attr("avoidBody") == Some("1"),
    }
}

/// Elements that make a drawing more than the picture in it.
const SHAPES: [&str; 3] = ["wsp", "wgp", "wpc"];

/// The size of the mark for an object that floats over the text.
const FLOATING_MARK: (i32, i32) = (160, 160);

/// The room an object takes in the text, and whether it takes none because
/// it floats in front of the text or behind it.
fn kept_place(x: &Element) -> ((i32, i32), bool) {
    let drawing = |name| {
        (x.name == name)
            .then_some(x)
            .or_else(|| descendant(x, name))
    };
    if let Some(at) = drawing("anchor").or_else(|| drawing("inline")) {
        let emu = |name| {
            at.child("extent")
                .and_then(|e| e.attr(name)?.trim().parse::<i64>().ok())
                .map_or(1440, |v| (v / 635).clamp(20, i32::MAX as i64) as i32)
        };
        let over = at.name == "anchor"
            && (at.child("wrapNone").is_some() || at.attr("behindDoc") == Some("1"));
        return ((emu("cx"), emu("cy")), over);
    }
    let shape = vml_shape(x);
    let style = shape.map(vml_style).unwrap_or_default();
    let side = |name: &str| style.get(name).and_then(|v| vml_length(v));
    let rule = shape.is_some_and(|s| s.attr("hr") == Some("t"));
    let width = match side("width") {
        // A horizontal line as wide as the text says 0.
        Some(0) | None if rule => 8640,
        width => width.unwrap_or(1440),
    };
    let height = side("height").unwrap_or(if rule { 30 } else { 1440 });
    let over = style
        .get("position")
        .is_some_and(|v| v.eq_ignore_ascii_case("absolute"))
        && !vml_wraps(x);
    ((width.max(20), height.max(20)), over)
}

impl Reader<'_, '_> {
    /// Read the text boxes in `x` into the paragraphs that follow this one.
    /// Returns whether there were any.
    pub(super) fn read_text_boxes(&mut self, x: &Element) -> bool {
        let paras = self.text_box_paras(x);
        let any = !paras.is_empty();
        self.pending.extend(paras);
        any
    }

    /// The paragraphs of the text boxes in a drawing.
    fn text_box_paras(&mut self, x: &Element) -> Vec<Paragraph> {
        let mut boxes = Vec::new();
        text_boxes(x, false, &mut boxes);
        let mut paras = Vec::new();
        if boxes.is_empty() {
            return paras;
        }
        let held = std::mem::take(&mut self.pending);
        let floating = std::mem::take(&mut self.floating);
        let in_table = self.in_table;
        self.in_box += 1;
        for (b, positioned) in boxes {
            let start = paras.len();
            let depth = std::mem::take(&mut self.foreign_depth);
            let contents = std::mem::take(&mut self.in_contents);
            self.read_block(b, &mut paras, in_table);
            self.foreign_depth = depth;
            self.in_contents = contents;
            // A blank floating box in a header or footer does not take
            // up space in the story's text flow.
            if positioned
                && self.part == Part::Header
                && paras[start..]
                    .iter()
                    .all(|p| p.is_empty() && p.mark == Mark::Paragraph)
            {
                paras.truncate(start);
            }
        }
        self.in_box -= 1;
        self.in_table = in_table;
        self.pending = held;
        self.floating = floating;
        paras
    }

    /// Whether a drawing anchored here can become a frame: in the main
    /// text, outside tables and other text boxes, as the original allows.
    pub(super) fn can_float(&self) -> bool {
        self.part == Part::Main && !self.in_table && self.in_box == 0
    }

    pub(super) fn can_place_overlay(&self) -> bool {
        self.part == Part::Header && !self.in_table && self.in_box == 0
    }

    /// A positioned VML header box can be drawn independently of the flow.
    pub(super) fn float_header_box(&mut self, x: &Element, chp: CharProps) -> bool {
        use quill_core::{FrameRel, FrameV};
        let Some(shape) = vml_shape(x) else {
            return false;
        };
        let mut boxes = Vec::new();
        text_boxes(x, false, &mut boxes);
        if !matches!(boxes.as_slice(), [(_, true)]) || descendant(x, "imagedata").is_some() {
            return false;
        }
        let style = vml_style(shape);
        let Some(mut frame) = vml_frame(&style) else {
            return false;
        };
        let len = |k| style.get(k).and_then(|v| vml_length(v));
        if frame.v == FrameV::InLine {
            frame.v = FrameV::At(len("margin-top").unwrap_or(0) + len("top").unwrap_or(0));
            frame.v_rel = FrameRel::Column;
        }
        frame.overlay = true;
        frame.avoid_body = vml_wraps(x);
        self.float_parts(x, None, frame, len("width"), chp)
    }

    /// A floating drawing as framed paragraphs before its paragraph: its
    /// picture, then its text boxes' text. False when it has neither.
    pub(super) fn float_drawing(&mut self, x: &Element, anchor: &Element, chp: CharProps) -> bool {
        let mut frame = anchor_frame(anchor);
        frame.overlay = anchor.child("wrapNone").is_some() || anchor.attr("behindDoc") == Some("1");
        if (self.part != Part::Main && !frame.overlay)
            || (self.part == Part::Main && anchor.attr("behindDoc") == Some("1"))
        {
            return false;
        }
        frame.avoid_body = self.part == Part::Header
            && anchor.elements().any(|e| {
                matches!(
                    e.name.as_str(),
                    "wrapSquare" | "wrapTight" | "wrapThrough" | "wrapTopAndBottom"
                )
            });
        let picture = self.read_drawing(x);
        let width = descendant(anchor, "extent")
            .and_then(|e| e.attr("cx"))
            .and_then(|v| v.trim().parse::<i64>().ok())
            .map(|emu| (emu / 635) as i32);
        self.float_parts(x, picture, frame, width, chp)
    }

    /// A floating picture and the text boxes in `x` as framed paragraphs
    /// before the paragraph being read; `width` is the box's, for a frame
    /// that holds only text. False when there is neither.
    pub(super) fn float_parts(
        &mut self,
        x: &Element,
        picture: Option<quill_core::Picture>,
        mut frame: quill_core::Frame,
        width: Option<i32>,
        chp: CharProps,
    ) -> bool {
        let mut paras = Vec::new();
        if let Some(pic) = picture {
            let n = self.doc.styles.get(0);
            let mut p = Paragraph::new(n.pap.clone(), n.chp);
            let id = self.doc.add_object(quill_core::Object::Picture(pic));
            p.insert(
                0,
                &chars::OBJECT.to_string(),
                CharProps { object: id, ..chp },
            );
            paras.push(p);
            self.report.note(notes::ANCHORED);
        }
        let boxes = self.text_box_paras(x);
        if !boxes.is_empty() {
            self.report.note(notes::TEXT_BOXES);
            // A box is as wide as Word drew it; a picture sets its own.
            if paras.is_empty() {
                frame.width = width.map(|w| w.clamp(144, 31_680));
            }
        }
        paras.extend(boxes);
        if paras.is_empty() {
            return false;
        }
        for p in &mut paras {
            p.pap.frame = Some(frame);
        }
        self.floating.extend(paras);
        true
    }

    /// What a drawing, VML picture or embedded object Quill cannot keep
    /// held: a text box, a picture, a chart or object, or a shape.
    pub(super) fn note_drawing(&mut self, x: &Element) {
        let what = if descendant(x, "txbxContent").is_some() || descendant(x, "textbox").is_some() {
            notes::TEXT_BOXES_LOST
        } else if x.name == "object"
            || descendant(x, "chart").is_some()
            || descendant(x, "OLEObject").is_some()
        {
            notes::OBJECTS
        } else if descendant(x, "blip").is_some() || descendant(x, "imagedata").is_some() {
            notes::PICTURES
        } else {
            notes::DRAWINGS
        };
        self.report.note(what);
    }

    /// A chart, SmartArt, shape or picture Quill cannot show, as an object
    /// to write back as it is. None for one with text in it that would be
    /// out of reach, an embedded object, and one that cannot be cut out.
    pub(super) fn kept_object(&mut self, x: &Element) -> Option<quill_core::Picture> {
        use quill_core::KeptKind;
        let has = |name| descendant(x, name).is_some();
        let text = has("txbxContent")
            || has("linkedTxbx")
            || descendant(x, "textbox").is_some_and(|t| t.elements().next().is_some());
        if text || x.name == "object" || has("OLEObject") || has("control") {
            return None;
        }
        let kind = if has("chart") {
            KeptKind::Chart
        } else if has("relIds") {
            KeptKind::SmartArt
        } else if (has("blip") || has("imagedata")) && !SHAPES.iter().any(|name| has(name)) {
            KeptKind::Picture
        } else {
            KeptKind::Shape
        };
        let (size, floating) = kept_place(x);
        let mut kept = self.keeper.cut(self.zip, &mut self.budget, x)?;
        // What a program that does not know the object shows instead.
        let likeness = match kind {
            KeptKind::Shape => None,
            _ => self.read_drawing(x),
        };
        kept.kind = kind;
        kept.floating = floating;
        kept.likeness = likeness.is_some() && !floating;
        let mut pic = match likeness.filter(|_| kept.likeness) {
            Some(pic) => pic,
            None => quill_core::Picture::from_shared(crate::docx::kept::stand_in())?,
        };
        pic.size = if floating { FLOATING_MARK } else { size };
        pic.crop = quill_core::Crop::default();
        pic.link.clear();
        pic.caption.clear();
        pic.decorative = false;
        let described = descendant(x, "docPr").and_then(|d| d.attr("descr"));
        pic.description = described
            .or_else(|| vml_shape(x).and_then(|s| s.attr("alt")))
            .unwrap_or_default()
            .to_string();
        pic.kept = Some(Arc::new(kept));
        pic.keep_in_bounds();
        Some(pic)
    }

    /// A picture from a `w:drawing`: its file, the size it is shown at and
    /// its cropping.
    /// The picture in a VML shape (`v:imagedata`), at the size its style
    /// gives.
    fn picture_for(&mut self, id: &str) -> Option<quill_core::Picture> {
        // The archive finds a file whatever the case of its name, so the
        // cache must too, or one picture named many ways is decoded for each.
        let path = self.images.get(id)?.to_ascii_lowercase();
        if let Some(cached) = self.picture_cache.get(&path) {
            return cached.clone();
        }
        // Charge the expanded entry before ZIP allocates it. Past the limit
        // nothing more is inflated or decoded; the file is refused when
        // reading ends.
        let size = self.zip.entry_size(&path)?;
        if !self.budget.add_picture(&path, size) {
            return None;
        }
        let Some(bytes) = self.zip.read(&path).ok().flatten() else {
            self.budget.remove_picture(&path);
            self.picture_cache.insert(path, None);
            return None;
        };
        let Some(picture) = crate::images::picture(Arc::<[u8]>::from(bytes)) else {
            self.budget.remove_picture(&path);
            self.picture_cache.insert(path, None);
            return None;
        };
        if !self.budget.set_picture_bytes(&path, picture.data.len()) {
            self.picture_cache.insert(path, None);
            return None;
        }
        let picture = Some(picture);
        self.picture_cache.insert(path, picture.clone());
        picture
    }

    pub(super) fn vml_picture(
        &mut self,
        x: &Element,
        style: &HashMap<String, String>,
    ) -> Option<quill_core::Picture> {
        let data = descendant(x, "imagedata")?;
        let mut pic = self.picture_for(data.attr("id")?)?;
        let size = |k: &str| style.get(k).and_then(|v| vml_length(v));
        if let (Some(w), Some(h)) = (size("width"), size("height")) {
            pic.size = (w.max(20), h.max(20));
        }
        Some(pic)
    }

    pub(super) fn read_drawing(&mut self, d: &Element) -> Option<quill_core::Picture> {
        let blip = descendant(d, "blip")?;
        let mut pic = self.picture_for(blip.attr("embed")?)?;
        if let Some(ext) = descendant(d, "extent") {
            let emu = |n: &str| ext.attr(n).and_then(|v| v.parse::<i64>().ok());
            if let (Some(cx), Some(cy)) = (emu("cx"), emu("cy")) {
                let twips = |value: i64| (value / 635).clamp(20, i32::MAX as i64) as i32;
                pic.size = (twips(cx), twips(cy));
            }
        }
        if let Some(src) = descendant(d, "srcRect") {
            let v = |n: &str| src.int(n).unwrap_or(0);
            pic.crop = quill_core::Crop {
                left: v("l"),
                top: v("t"),
                right: v("r"),
                bottom: v("b"),
            };
        }
        // Alt text, its title (Quill's caption), the picture's own link and
        // the decorative mark. Word puts the text on the drawing and the
        // picture inside it; the drawing's is the one people edit.
        let props = descendant(d, "docPr");
        let text = |name: &str| {
            props
                .and_then(|p| p.attr(name))
                .or_else(|| descendant(d, "cNvPr").and_then(|p| p.attr(name)))
                .unwrap_or_default()
                .to_string()
        };
        pic.description = text("descr");
        pic.caption = text("title");
        if let Some(rid) = props
            .and_then(|p| p.child("hlinkClick"))
            .and_then(|h| h.attr("id"))
            && let Some(url) = self.links.get(rid)
        {
            pic.link = url.clone();
        }
        pic.decorative = descendant(d, "decorative")
            .and_then(|e| e.attr("val"))
            .is_some_and(|v| matches!(v, "1" | "true"));
        quill_core::limits::clip_picture_text(&mut pic.description);
        quill_core::limits::clip_picture_text(&mut pic.caption);
        if pic.link.len() > quill_core::link::MAX_URL_BYTES {
            pic.link.clear();
        }
        Some(pic)
    }
}
