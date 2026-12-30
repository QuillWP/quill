//! What stands in a paragraph besides its text, such as a picture or a field.
//! A field is made of several runs, from the one where it begins to the one
//! where it ends.

use super::source::{Holds, RunSpan, TextSpan, Within};
use std::ops::Range;

/// A piece of a paragraph that is not text, and the first bytes of the first
/// and the last element that say what it shows.
#[derive(Clone, Copy, Debug)]
pub(super) struct Solid {
    pub piece: usize,
    pub first: usize,
    pub last: usize,
}

/// The pieces of the paragraph being read that are not text.
#[derive(Default)]
pub(super) struct Solids {
    pub all: Vec<Solid>,
    /// Something in the run being read stands before what comes next.
    run_has_more: bool,
    /// The last of them is a field, which began this many elements deep, and
    /// has not ended or ended in the run being read.
    field: Option<Field>,
}

struct Field {
    depth: usize,
    /// It began with its run.
    starts_run: bool,
    has_ended: bool,
}

/// What an element in a run is there for.
pub(super) fn in_run(name: &str) -> Option<Holds> {
    Some(match name {
        "tab" | "br" | "cr" | "softHyphen" | "noBreakHyphen" => Holds::Character,
        "ptab" | "sym" | "drawing" | "pict" | "object" | "ruby" | "AlternateContent"
        | "footnoteReference" | "endnoteReference" | "footnoteRef" | "endnoteRef" => Holds::Thing,
        _ => return None,
    })
}

/// Whether an element of a paragraph is one that text can be beside. Its own
/// text, if any, is not to change.
pub(super) fn in_paragraph(name: &str) -> bool {
    matches!(
        name,
        "fldSimple" | "sdt" | "smartTag" | "customXml" | "bdo" | "dir" | "oMath" | "oMathPara"
    )
}

/// A piece that holds something else than text.
fn piece(at: Range<usize>, holds: Holds, within: Within, run: RunSpan) -> TextSpan {
    let text_tag = match holds {
        Holds::Stretch | Holds::Cut => at.start..at.start,
        _ => at.clone(),
    };
    TextSpan {
        text_tag,
        text: at,
        preserves_space: false,
        holds,
        shows: String::new(),
        runs: Vec::new(),
        stays: false,
        is_comment: false,
        inside: None,
        is_fixed: false,
        is_form: false,
        within,
        run,
    }
}

impl Solids {
    /// Whether a field began in the paragraph that goes on.
    pub fn in_field(&self) -> bool {
        self.field.as_ref().is_some_and(|field| !field.has_ended)
    }

    pub fn begin_run(&mut self) {
        self.run_has_more = false;
    }

    /// Something is in the run that is not of a field.
    pub fn pass(&mut self) {
        self.run_has_more = true;
        self.field = None;
    }

    /// An element of a run, or of the paragraph itself. Its end is set when
    /// it closes.
    pub fn begin(
        &mut self,
        at: Range<usize>,
        holds: Holds,
        within: Within,
        run: &RunSpan,
        pieces: &mut Vec<TextSpan>,
    ) {
        let run = match holds {
            // Not in a run: it is apart from those beside it.
            Holds::Stretch => RunSpan {
                tag: at.start..at.start,
                ..RunSpan::default()
            },
            _ => run.clone(),
        };
        self.all.push(Solid {
            piece: pieces.len(),
            first: at.start,
            last: at.start,
        });
        pieces.push(piece(at, holds, within, run));
    }

    /// A field begins `at` in `run`, `depth` elements deep.
    pub fn begin_field(
        &mut self,
        at: Range<usize>,
        depth: usize,
        within: Within,
        run: &RunSpan,
        pieces: &mut Vec<TextSpan>,
    ) {
        let starts_run = !self.run_has_more;
        self.field = Some(Field {
            depth,
            starts_run,
            has_ended: false,
        });
        self.all.push(Solid {
            piece: pieces.len(),
            first: at.start,
            last: at.start,
        });
        let start = if starts_run { run.tag.start } else { at.start };
        pieces.push(piece(start..at.end, Holds::Cut, within, run.clone()));
    }

    /// The field ends with the element that begins at `at`. None if not as
    /// deep as it began.
    pub fn end_field(&mut self, at: usize, depth: usize) -> Option<()> {
        let field = self.field.as_mut().filter(|field| field.depth == depth)?;
        field.has_ended = true;
        self.all.last_mut()?.last = at;
        Some(())
    }

    /// An element of the field that ended closes, `at` its end.
    pub fn close_field_mark(&mut self, at: usize, pieces: &mut [TextSpan]) {
        if self.field.as_ref().is_some_and(|field| field.has_ended)
            && let Some(piece) = pieces.last_mut()
        {
            piece.text.end = at;
        }
    }

    /// The end of `run`, which is all of it before `at`.
    pub fn end_run(&mut self, at: usize, run: &RunSpan, pieces: &mut [TextSpan]) {
        let (Some(field), Some(piece)) = (&self.field, pieces.last_mut()) else {
            return;
        };
        piece.runs.push(run.clone());
        if field.has_ended {
            piece.text.end = at;
            if field.starts_run {
                piece.holds = Holds::Stretch;
            }
            self.field = None;
        }
    }
}
