//! Frames: pictures, text boxes and equations, floated or in line.

use super::text::append;
use super::{Reader, base64_decode, length};
use crate::xml::Element;
use crate::{report as notes, xml};
use quill_core::para::{Paragraph, chars};
use quill_core::props::{CharProps, Frame, FrameH, FrameRel, FrameV};
use quill_core::{Object, Picture};
use std::sync::Arc;

#[cfg(test)]
thread_local! {
    /// How many pictures written in a document were decoded, for a test.
    pub(super) static INLINE_DECODES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl<'a> Reader<'a> {
    /// Whether frame `f` floats and can become a Quill frame: in the main
    /// text, outside tables and other frames, as the original allows.
    pub(super) fn can_float(&self, f: &Element) -> bool {
        self.main
            && !self.in_table
            && self.in_box == 0
            && !matches!(f.attr("anchor-type"), None | Some("as-char"))
    }

    /// A floating frame as framed paragraphs before its paragraph: its
    /// picture, then its text. False when it has neither.
    pub(super) fn float_frame(&mut self, f: &'a Element, chp: CharProps) -> bool {
        // Text that runs through the frame does not flow round it: a frame
        // would push the text aside, so it stays in the text.
        let chain = self.chain("graphic", f.attr("style-name"));
        let wrap = chain
            .iter()
            .rev()
            .find_map(|s| s.child("graphic-properties").and_then(|g| g.attr("wrap")));
        if wrap == Some("run-through") {
            return false;
        }
        let picture = self.frame_picture(f);
        self.frame_notes(f, picture.is_some());
        let mut frame = self.odt_frame(f);
        let mut paras = Vec::new();
        if let Some(pic) = picture {
            let n = self.doc.styles.get(0);
            let mut p = Paragraph::new(n.pap.clone(), n.chp);
            let id = self.doc.add_object(Object::Picture(pic));
            append(
                &mut p,
                &chars::OBJECT.to_string(),
                CharProps { object: id, ..chp },
            );
            paras.push(p);
        } else {
            // A text box is as wide as it was drawn; a picture sets its own.
            frame.width = f
                .attr("width")
                .or_else(|| f.attr("min-width"))
                .and_then(length)
                .map(|w| w.clamp(144, 31_680));
        }
        let held = std::mem::take(&mut self.pending);
        let floating = std::mem::take(&mut self.floating);
        self.in_box += 1;
        let mut text = Vec::new();
        self.read_block(f, &mut text, false);
        self.in_box -= 1;
        text.append(&mut self.pending);
        self.pending = held;
        self.floating = floating;
        if text.iter().any(|p| !p.text.is_empty()) {
            paras.extend(text);
        }
        if paras.is_empty() {
            return false;
        }
        for p in &mut paras {
            p.pap.frame = Some(frame);
        }
        self.floating.extend(paras);
        true
    }

    /// Where a floating frame sits, from its graphic style and offsets.
    /// The original's frames cannot sit at an offset from a paragraph, so a
    /// frame placed by its paragraph goes where the paragraph is.
    fn odt_frame(&self, f: &Element) -> Frame {
        let chain = self.chain("graphic", f.attr("style-name"));
        let get = |name: &str| {
            chain
                .iter()
                .rev()
                .find_map(|s| s.child("graphic-properties").and_then(|g| g.attr(name)))
        };
        let hrel = get("horizontal-rel").unwrap_or("paragraph");
        let h_rel = match hrel {
            "page-content" => FrameRel::Margin,
            r if r.starts_with("page") => FrameRel::Page,
            _ => FrameRel::Column,
        };
        let h = match get("horizontal-pos").unwrap_or("center") {
            "left" => FrameH::Left,
            "right" => FrameH::Right,
            "inside" => FrameH::Inside,
            "outside" => FrameH::Outside,
            "from-left" | "from-inside" => FrameH::At(f.attr("x").and_then(length).unwrap_or(0)),
            _ => FrameH::Center,
        };
        let page = f.attr("anchor-type") == Some("page");
        let vrel = get("vertical-rel").unwrap_or(if page { "page" } else { "paragraph" });
        let v_rel = match vrel {
            "page" => Some(FrameRel::Page),
            "page-content" => Some(FrameRel::Margin),
            _ => None,
        };
        let v = match (v_rel, get("vertical-pos").unwrap_or("top")) {
            (None, _) => FrameV::InLine,
            (Some(_), "middle") => FrameV::Center,
            (Some(_), "bottom") => FrameV::Bottom,
            (Some(_), "from-top") => FrameV::At(f.attr("y").and_then(length).unwrap_or(0)),
            (Some(_), _) => FrameV::Top,
        };
        let margin = |name: &str| get(name).and_then(length).unwrap_or(0);
        Frame {
            h,
            h_rel,
            v,
            v_rel: v_rel.unwrap_or(FrameRel::Margin),
            width: None,
            from_text: margin("margin-left")
                .max(margin("margin-right"))
                .clamp(0, 1440),
            ..Frame::default()
        }
    }

    /// The MathML of a formula in frame `f`: inside the frame in a flat
    /// file, or in the object's own content.xml in a package.
    pub(super) fn frame_math(&self, f: &Element) -> Option<Element> {
        let object = f.child("object")?;
        if let Some(math) = object.child("math") {
            return Some(math.clone());
        }
        let href = object.attr("href")?.trim_start_matches("./");
        let bytes = (self.pictures)(&format!("{}/content.xml", href.trim_end_matches('/')))?;
        let root = xml::parse(&bytes).ok()?;
        (root.name == "math").then_some(root)
    }

    /// Notes for a frame: a picture Quill cannot show, an embedded object,
    /// text in a text box, or a picture moved into the text.
    pub(super) fn frame_notes(&mut self, f: &Element, shown: bool) {
        let has_image = f.child("image").is_some();
        if has_image && !shown {
            self.report.note(notes::PICTURES);
        }
        if !shown
            && f.elements().any(|c| {
                matches!(
                    c.name.as_str(),
                    "object" | "object-ole" | "plugin" | "applet"
                )
            })
        {
            self.report.note(notes::OBJECTS);
        }
        if shown && !matches!(f.attr("anchor-type"), None | Some("as-char")) {
            self.report.note(notes::ANCHORED);
        }
        if f.child("text-box")
            .is_some_and(|t| !t.text().trim().is_empty())
        {
            self.report.note(notes::TEXT_BOXES);
        }
    }

    /// The picture written in the document itself as base64, charged to the
    /// budget under `key`.
    fn inline_picture(&mut self, data: &Element, key: &str) -> Option<Picture> {
        #[cfg(test)]
        INLINE_DECODES.set(INLINE_DECODES.get() + 1);
        let text = data.text();
        let encoded = text.bytes().filter(|b| !b.is_ascii_whitespace()).count();
        let estimated = encoded.saturating_add(3) / 4 * 3;
        if !self.budget.add_picture(key, estimated) {
            return None;
        }
        let picture = base64_decode(&text)
            .map(Arc::<[u8]>::from)
            .and_then(crate::images::picture);
        match &picture {
            Some(pic) if !self.budget.set_picture_bytes(key, pic.data.len()) => return None,
            Some(_) => {}
            None => self.budget.remove_picture(key),
        }
        picture
    }

    /// The picture in a frame, if it holds one Quill can show. A frame can
    /// offer several images (an SVG and a PNG fallback); the first that
    /// decodes is used.
    pub(super) fn frame_picture(&mut self, f: &'a Element) -> Option<Picture> {
        for img in f.children_named("image") {
            let picture = match img.attr("href") {
                Some(h) if !h.is_empty() => {
                    // One name for every way of writing the same file's, or
                    // it is decoded for each. The archive ignores case.
                    let key = h.trim_start_matches("./").to_ascii_lowercase();
                    if let Some(cached) = self.picture_cache.get(&key) {
                        cached.clone()
                    } else {
                        let Some(bytes) = (self.picture_size)(h) else {
                            continue;
                        };
                        if !self.budget.add_picture(&key, bytes) {
                            // Past the picture limit; the file is refused when
                            // reading ends.
                            return None;
                        }
                        let picture = (self.pictures)(h).and_then(crate::images::picture);
                        if let Some(pic) = &picture {
                            if !self.budget.set_picture_bytes(&key, pic.data.len()) {
                                self.picture_cache.insert(key, None);
                                return None;
                            }
                        } else {
                            self.budget.remove_picture(&key);
                        }
                        self.picture_cache.insert(key, picture.clone());
                        picture
                    }
                }
                _ => {
                    let Some(data) = img.child("binary-data") else {
                        continue;
                    };
                    // The element lives as long as the reader, so its address
                    // names it. A repeated table cell comes here each time.
                    let key = format!("inline picture {data:p}");
                    if let Some(cached) = self.picture_cache.get(&key) {
                        cached.clone()
                    } else {
                        let picture = self.inline_picture(data, &key);
                        self.picture_cache.insert(key, picture.clone());
                        picture
                    }
                }
            };
            if let Some(mut pic) = picture {
                let w = f.attr("width").and_then(length);
                let h = f.attr("height").and_then(length);
                if let (Some(w), Some(h)) = (w, h) {
                    pic.size = (w.max(20), h.max(20));
                }
                return Some(pic);
            }
        }
        None
    }
}
