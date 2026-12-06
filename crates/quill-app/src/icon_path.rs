//! The `path` shape of the icon format: SVG path data, flattened to lines.
//!
//! The words after the tone are SVG path commands and their numbers, each
//! as its own word: `M 7 5 h 6 a 3.5 3.5 0 0 1 0 7 z`. Moves, lines,
//! horizontal and vertical lines, cubic curves, arcs and closes are read,
//! in absolute and relative form. Coordinates are the SVG's own, measured
//! from the edge of the grid, not from the center of its first square.

type Pt = (f32, f32);

/// One run of connected points, and whether it was closed with `z`.
pub struct Subpath {
    pub points: Vec<Pt>,
    pub closed: bool,
}

/// Steps along a flattened cubic curve.
const CURVE_STEPS: usize = 12;
/// Degrees per step along a flattened arc.
const ARC_STEP: f32 = 10.0;

/// Flatten path words into the runs they draw. Words that do not read as
/// path data end the path where they are.
pub fn flatten(words: &[&str]) -> Vec<Subpath> {
    let mut out: Vec<Subpath> = Vec::new();
    let mut cur: Vec<Pt> = Vec::new();
    let (mut at, mut start) = ((0.0f32, 0.0f32), (0.0f32, 0.0f32));
    let mut i = 0;
    let mut cmd = ' ';
    let finish = |cur: &mut Vec<Pt>, out: &mut Vec<Subpath>, closed: bool| {
        if cur.len() >= 2 {
            out.push(Subpath {
                points: std::mem::take(cur),
                closed,
            });
        }
        cur.clear();
    };
    while i < words.len() {
        let w = words[i];
        if w.len() == 1 && w.as_bytes()[0].is_ascii_alphabetic() {
            cmd = w.chars().next().unwrap_or(' ');
            i += 1;
            if cmd.eq_ignore_ascii_case(&'z') {
                finish(&mut cur, &mut out, true);
                at = start;
                continue;
            }
        }
        let n = match cmd.to_ascii_uppercase() {
            'M' | 'L' => 2,
            'H' | 'V' => 1,
            'C' => 6,
            'A' => 7,
            _ => break,
        };
        let Some(v) = words.get(i..i + n).and_then(|ws| {
            ws.iter()
                .map(|w| w.parse::<f32>().ok())
                .collect::<Option<Vec<f32>>>()
        }) else {
            break;
        };
        i += n;
        let base = if cmd.is_ascii_lowercase() {
            at
        } else {
            (0.0, 0.0)
        };
        if cmd.eq_ignore_ascii_case(&'m') {
            finish(&mut cur, &mut out, false);
            at = (base.0 + v[0], base.1 + v[1]);
            start = at;
            cur.push(at);
            // More pairs after a move are lines.
            cmd = if cmd == 'm' { 'l' } else { 'L' };
            continue;
        }
        if cur.is_empty() {
            cur.push(at);
        }
        at = match cmd.to_ascii_uppercase() {
            'L' => (base.0 + v[0], base.1 + v[1]),
            'H' => (base.0 + v[0], at.1),
            'V' => (at.0, base.1 + v[0]),
            'C' => {
                let p = |k: usize| (base.0 + v[k], base.1 + v[k + 1]);
                cubic(&mut cur, at, p(0), p(2), p(4));
                p(4)
            }
            _ => {
                let to = (base.0 + v[5], base.1 + v[6]);
                arc(
                    &mut cur,
                    at,
                    (v[0], v[1], v[2]),
                    (v[3] != 0.0, v[4] != 0.0),
                    to,
                );
                to
            }
        };
        if matches!(cmd.to_ascii_uppercase(), 'L' | 'H' | 'V') {
            cur.push(at);
        }
    }
    finish(&mut cur, &mut out, false);
    out
}

fn cubic(out: &mut Vec<Pt>, p0: Pt, p1: Pt, p2: Pt, p3: Pt) {
    for k in 1..=CURVE_STEPS {
        let t = k as f32 / CURVE_STEPS as f32;
        let u = 1.0 - t;
        let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
        out.push((
            a * p0.0 + b * p1.0 + c * p2.0 + d * p3.0,
            a * p0.1 + b * p1.1 + c * p2.1 + d * p3.1,
        ));
    }
}

/// An elliptical arc from `from` to `to`: SVG's endpoint form, converted
/// to a center and swept in `ARC_STEP` degree steps.
fn arc(
    out: &mut Vec<Pt>,
    from: Pt,
    (rx, ry, rot): (f32, f32, f32),
    (large, sweep): (bool, bool),
    to: Pt,
) {
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx == 0.0 || ry == 0.0 || from == to {
        out.push(to);
        return;
    }
    let phi = rot.to_radians();
    let (cp, sp) = (phi.cos(), phi.sin());
    let (dx, dy) = ((from.0 - to.0) / 2.0, (from.1 - to.1) / 2.0);
    let (x1, y1) = (cp * dx + sp * dy, -sp * dx + cp * dy);
    let scale = x1 * x1 / (rx * rx) + y1 * y1 / (ry * ry);
    if scale > 1.0 {
        let s = scale.sqrt();
        rx *= s;
        ry *= s;
    }
    let num = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1;
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let sign = if large == sweep { -1.0 } else { 1.0 };
    let k = sign * (num / den).max(0.0).sqrt();
    let (cxp, cyp) = (k * rx * y1 / ry, -k * ry * x1 / rx);
    let (cx, cy) = (
        cp * cxp - sp * cyp + (from.0 + to.0) / 2.0,
        sp * cxp + cp * cyp + (from.1 + to.1) / 2.0,
    );
    let angle = |ux: f32, uy: f32| uy.atan2(ux);
    let a0 = angle((x1 - cxp) / rx, (y1 - cyp) / ry);
    let mut delta = angle((-x1 - cxp) / rx, (-y1 - cyp) / ry) - a0;
    if sweep && delta < 0.0 {
        delta += std::f32::consts::TAU;
    } else if !sweep && delta > 0.0 {
        delta -= std::f32::consts::TAU;
    }
    let steps = (delta.abs().to_degrees() / ARC_STEP).ceil().max(1.0) as usize;
    for s in 1..=steps {
        let a = a0 + delta * s as f32 / steps as f32;
        let (ex, ey) = (rx * a.cos(), ry * a.sin());
        out.push((cp * ex - sp * ey + cx, sp * ex + cp * ey + cy));
    }
    // End exactly where the path says, whatever rounding did.
    if let Some(last) = out.last_mut() {
        *last = to;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<&str> {
        text.split_whitespace().collect()
    }

    #[test]
    fn lines_and_closing() {
        let runs = flatten(&words("M 1 1 h 4 v 3 z"));
        assert_eq!(runs.len(), 1);
        assert!(runs[0].closed);
        assert_eq!(runs[0].points, vec![(1.0, 1.0), (5.0, 1.0), (5.0, 4.0)]);
    }

    #[test]
    fn a_move_starts_a_new_run() {
        let runs = flatten(&words("M 0 0 l 2 0 M 5 5 l 0 2"));
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[1].points, vec![(5.0, 5.0), (5.0, 7.0)]);
        assert!(!runs[0].closed);
    }

    #[test]
    fn relative_moves_after_a_close_start_at_the_run_start() {
        let runs = flatten(&words("M 2 2 l 2 0 z m 1 1 l 1 0"));
        assert_eq!(runs[1].points, vec![(3.0, 3.0), (4.0, 3.0)]);
    }

    #[test]
    fn a_half_circle_arc_ends_where_it_should_and_bulges() {
        let runs = flatten(&words("M 0 0 a 2 2 0 0 1 4 0"));
        let pts = &runs[0].points;
        assert_eq!(pts.last(), Some(&(4.0, 0.0)));
        // Sweep 1 goes clockwise on screen: through the top, y negative.
        let top = pts.iter().map(|p| p.1).fold(0.0f32, f32::min);
        assert!((top + 2.0).abs() < 0.05, "top {top}");
    }

    #[test]
    fn a_full_circle_from_two_arcs_stays_round() {
        let runs = flatten(&words("M 1 3 a 2 2 0 1 0 4 0 a 2 2 0 1 0 -4 0"));
        for &(x, y) in &runs[0].points {
            let d = ((x - 3.0).powi(2) + (y - 3.0).powi(2)).sqrt();
            assert!((d - 2.0).abs() < 0.02, "({x}, {y}) is {d} from the center");
        }
    }

    #[test]
    fn a_cubic_ends_at_its_last_point() {
        let runs = flatten(&words("M 0 0 c 1 0 2 1 3 3"));
        assert_eq!(runs[0].points.last(), Some(&(3.0, 3.0)));
    }

    #[test]
    fn nonsense_ends_the_path_without_panicking() {
        let runs = flatten(&words("M 0 0 l 1 1 x y l 2"));
        assert_eq!(runs.len(), 1);
    }
}
