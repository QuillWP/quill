//! Change All walks the visible words and formatting runs together.
//! Each changed paragraph contributes one splice to the open undo step.

use crate::limits::Size;
use crate::para::{Paragraph, Run};
use crate::spell::{is_seen, seen_words};
use crate::{CharProps, Document, Position, StoryId};

fn push(out: &mut Paragraph, text: &str, chp: CharProps, size: &mut Size) -> Result<(), String> {
    let merge = chp.object == 0 && out.runs.last().is_some_and(|r| r.chp == chp);
    size.characters += text.chars().count();
    size.runs += usize::from(!merge);
    if let Some(reason) = size.too_large() {
        return Err(reason);
    }
    out.text.push_str(text);
    if merge {
        out.runs.last_mut().unwrap().len += text.len();
    } else {
        out.runs.push(Run {
            len: text.len(),
            chp,
        });
    }
    Ok(())
}

impl Document {
    /// Replace matching visible words. The caller owns the undo step and
    /// must abandon it and discard the mapped positions on error.
    pub fn change_spelling(
        &mut self,
        word: &str,
        with: &str,
        shown: bool,
        positions: &mut [Position],
    ) -> Result<usize, String> {
        if with.is_empty() || with.contains(['\r', '\n']) {
            return Err("a replacement must be on one line".into());
        }
        let mut size = self.size();
        let by = self.tracking(StoryId::Main);
        let rev = self.new_text_rev(StoryId::Main);
        let mut count = 0;
        for i in 0..self.main.paras.len() {
            let p = &self.main.paras[i];
            let edge = |w: &crate::spell::SeenWord| {
                let mut fields = p.controls.fields();
                w.text == word
                    && fields.any(|f| {
                        let is_fixed = self.control(f.id).is_none_or(|c| c.lock.is_fixed);
                        let holds = f.holds(w.start, w.end);
                        !f.is_beside(w.start, w.end) && (is_fixed || !holds)
                    })
            };
            if !p.controls.is_empty() && seen_words(p, shown).any(|w| edge(&w)) {
                return Err(
                    "a match is in a locked form field or goes over the edge of one".into(),
                );
            }
            // Where each match was and is.
            let mut moved: Vec<[usize; 4]> = Vec::new();
            let mut matches = seen_words(p, shown).filter(|w| w.text == word).peekable();
            if matches.peek().is_none() {
                continue;
            }
            size.characters -= p.text.chars().count();
            size.runs -= p.runs.len();
            let mut out = p.clone();
            out.text.clear();
            out.runs.clear();
            out.identity = Default::default();
            let mut start = 0;
            for (mut a, b, c) in p.run_bounds() {
                while a < b {
                    let Some(m) = matches.peek() else {
                        push(&mut out, &p.text[a..b], *c, &mut size)?;
                        break;
                    };
                    if a < m.start {
                        let end = b.min(m.start);
                        push(&mut out, &p.text[a..end], *c, &mut size)?;
                        a = end;
                        continue;
                    }
                    if a == m.start {
                        start = out.len();
                        push(&mut out, with, CharProps { rev, ..*c }, &mut size)?;
                    }
                    let end = b.min(m.end);
                    let keep = if is_seen(c, shown) {
                        by.as_ref().and_then(|stamp| Self::deleted_format(c, stamp))
                    } else {
                        Some(*c)
                    };
                    if let Some(format) = keep {
                        push(&mut out, &p.text[a..end], format, &mut size)?;
                    }
                    a = end;
                    if a == m.end {
                        // Positions already include the deltas of earlier matches.
                        let old_end = start + (m.end - m.start);
                        for pos in positions
                            .iter_mut()
                            .filter(|pos| pos.para == i && pos.offset > start)
                        {
                            pos.offset = if pos.offset <= old_end {
                                start + with.len()
                            } else {
                                out.len() + (pos.offset - old_end)
                            };
                        }
                        moved.push([m.start, m.end, start, out.len()]);
                        count += 1;
                        matches.next();
                    }
                }
            }
            drop(matches);
            out.controls
                .map(|at| match moved.iter().rfind(|[start, ..]| *start <= at) {
                    None => at,
                    Some([was, .., start, _]) if *was == at => *start,
                    Some([_, was, _, end]) => end + at.saturating_sub(*was),
                });
            self.splice(StoryId::Main, i, 1, vec![out]);
        }
        Ok(count)
    }
}
