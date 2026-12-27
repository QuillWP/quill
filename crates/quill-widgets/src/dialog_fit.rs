//! Makes room in a dialog for controls bigger than it was laid out for.
//!
//! A dialog gives each item a fixed place, in points, for controls 20
//! points high. A desktop theme's buttons and fields are often half as high
//! again, and its font wider. `Stretch` maps the dialog's own coordinates,
//! one axis at a time, to places far enough apart for every control: order
//! and alignment are kept, and only the parts that need room grow.

/// Room something needs: at least `size` between `start` and `end`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Need {
    pub start: f32,
    pub end: f32,
    pub size: f32,
}

/// Where each coordinate of one axis goes.
#[derive(Debug)]
pub struct Stretch {
    /// Coordinates in the dialog, in order, with where each one goes.
    stops: Vec<(f32, f32)>,
}

impl Stretch {
    /// Spread `0..length` so every need is met and no gap is smaller than
    /// it was, times `scale`.
    pub fn new(needs: &[Need], scale: f32, length: f32) -> Stretch {
        let mut edges: Vec<f32> = needs.iter().flat_map(|n| [n.start, n.end]).collect();
        edges.extend([0.0, length]);
        edges.sort_by(f32::total_cmp);
        edges.dedup();
        let mut stretch = Stretch {
            stops: Vec::with_capacity(edges.len()),
        };
        for edge in edges {
            let mut place = match stretch.stops.last() {
                Some(&(before, at)) => at + (edge - before) * scale,
                None => edge * scale,
            };
            for need in needs.iter().filter(|n| n.end == edge && n.start < edge) {
                place = place.max(stretch.at(need.start) + need.size);
            }
            stretch.stops.push((edge, place));
        }
        stretch
    }

    /// Where coordinate `x` goes.
    pub fn at(&self, x: f32) -> f32 {
        let after = self.stops.partition_point(|&(edge, _)| edge < x);
        match (after.checked_sub(1), self.stops.get(after)) {
            (_, Some(&(edge, place))) if edge == x => place,
            (Some(before), Some(&(edge, place))) => {
                let (from, start) = self.stops[before];
                start + (x - from) / (edge - from) * (place - start)
            }
            (Some(before), None) => self.stops[before].1,
            (None, Some(&(_, place))) => place,
            (None, None) => x,
        }
    }

    /// How long `start..end` becomes.
    pub fn span(&self, start: f32, end: f32) -> f32 {
        self.at(end) - self.at(start)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn need(start: f32, end: f32, size: f32) -> Need {
        Need { start, end, size }
    }

    #[test]
    fn a_dialog_with_room_only_scales() {
        let s = Stretch::new(&[need(10.0, 30.0, 20.0)], 1.25, 100.0);
        assert_eq!(s.at(0.0), 0.0);
        assert_eq!(s.at(10.0), 12.5);
        assert_eq!(s.at(100.0), 125.0);
        assert_eq!(s.at(50.0), 62.5);
    }

    #[test]
    fn rows_move_apart_for_taller_controls() {
        // Two rows of fields 20 high, 4 apart, that need 34 each.
        let rows = [need(22.0, 42.0, 34.0), need(46.0, 66.0, 34.0)];
        let s = Stretch::new(&rows, 1.0, 80.0);
        assert_eq!(s.span(22.0, 42.0), 34.0);
        assert_eq!(s.span(42.0, 46.0), 4.0);
        assert_eq!(s.span(46.0, 66.0), 34.0);
        // What is under them moves down and keeps its size.
        assert_eq!(s.span(66.0, 80.0), 14.0);
    }

    #[test]
    fn columns_side_by_side_share_the_room() {
        // A field beside two checkboxes: the room the field makes is the
        // checkboxes' too, so the dialog does not grow twice.
        let s = Stretch::new(
            &[
                need(0.0, 40.0, 60.0),
                need(0.0, 16.0, 24.0),
                need(20.0, 36.0, 24.0),
            ],
            1.0,
            40.0,
        );
        assert_eq!(s.at(40.0), 60.0);
        assert!(s.span(20.0, 36.0) >= 24.0);
    }

    #[test]
    fn every_need_is_met_in_overlapping_rows() {
        let needs = [
            need(5.0, 25.0, 40.0),
            need(20.0, 45.0, 31.0),
            need(24.0, 30.0, 22.0),
            need(44.0, 60.0, 50.0),
        ];
        let s = Stretch::new(&needs, 1.1, 70.0);
        for n in needs {
            assert!(s.span(n.start, n.end) >= n.size - 0.01, "{n:?}");
        }
        let places: Vec<f32> = (0..=70).map(|x| s.at(x as f32)).collect();
        assert!(places.is_sorted());
    }
}
