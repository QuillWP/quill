//! What fingers on a touch screen mean: taps, scrolling, long presses,
//! drags and pinches. It knows nothing of windows or documents, only of
//! points and times; `touch.rs` says what each gesture does.

use std::time::{Duration, Instant};

type Point = (f32, f32);

/// How far a finger may stray and still be tapping, in points.
const SLOP: f32 = 9.0;
/// How long a finger stays down to make a long press.
const HOLD: Duration = Duration::from_millis(480);
/// How soon and how near a second tap counts as a double tap.
const SECOND_TAP: Duration = Duration::from_millis(420);
const SECOND_TAP_NEAR: f32 = 24.0;
/// How often scrolling moves on after the finger has left.
const FRAME: Duration = Duration::from_millis(16);
/// The speed is measured over this long before the finger lifts.
const SPEED_OVER: Duration = Duration::from_millis(90);
/// Points a second: slower than this there is no coasting, or it ends.
const SLOWEST: f32 = 40.0;
const FASTEST: f32 = 5000.0;
/// Seconds for coasting to fall to about a third of its speed.
const COAST: f32 = 0.32;

/// What a drag that starts at a place does there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Role {
    /// Scrolls what is under the finger.
    Scroll,
    /// Drags it, as a mouse with its button down does.
    Drag,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Act {
    Tap(Point),
    /// Scroll what is at the first point by this much.
    Scroll(Point, Point),
    /// Press, move and let go, as with a mouse.
    Press(Point),
    Move(Point),
    Release(Point),
    /// A long press, the finger moving after it, and lifting.
    Hold(Point),
    HoldMove(Point),
    HoldEnd(Point),
    /// Two fingers: how much further apart, and how far they moved together.
    Pinch(f32, Point),
    PinchEnd,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    Idle,
    /// A finger is down and could still become anything. A touch that
    /// stopped coasting is not a tap too.
    Down {
        since: Instant,
        tap: bool,
    },
    Scroll(Lock),
    Drag,
    Hold,
    Pinch,
    /// Fingers left over from a pinch do nothing until all have lifted.
    Spent,
}

/// Scrolling that starts mostly up or sideways stays so.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Lock {
    Free,
    Up,
    Sideways,
}

struct Finger {
    id: u64,
    start: Point,
    at: Point,
}

struct Coasting {
    from: Point,
    speed: Point,
    last: Instant,
}

pub(super) struct Gestures {
    stage: Stage,
    role: Role,
    fingers: Vec<Finger>,
    /// Where the scrolling finger was, and when, over the last moments.
    trail: Vec<(Instant, Point)>,
    coasting: Option<Coasting>,
    last_tap: Option<(Instant, Point)>,
}

impl Default for Gestures {
    fn default() -> Self {
        Gestures {
            stage: Stage::Idle,
            role: Role::Drag,
            fingers: Vec::new(),
            trail: Vec::new(),
            coasting: None,
            last_tap: None,
        }
    }
}

fn apart(a: Point, b: Point) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn between(a: Point, b: Point) -> Point {
    ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)
}

fn locked((dx, dy): Point, lock: Lock) -> Point {
    match lock {
        Lock::Free => (dx, dy),
        Lock::Up => (0.0, dy),
        Lock::Sideways => (dx, 0.0),
    }
}

impl Gestures {
    pub fn down(&mut self, id: u64, at: Point, role: Role, now: Instant) -> Vec<Act> {
        let coasted = self.coasting.take().is_some();
        self.fingers.retain(|f| f.id != id);
        self.fingers.push(Finger { id, start: at, at });
        if self.fingers.len() == 1 {
            self.role = role;
            self.trail = vec![(now, at)];
            self.stage = Stage::Down {
                since: now,
                // It stops what scrolls. A menu or a handle still answers.
                tap: !coasted || role == Role::Drag,
            };
            return Vec::new();
        }
        // A second finger while something is being dragged is an accident.
        if self.fingers.len() == 2 && matches!(self.stage, Stage::Down { .. } | Stage::Scroll(_)) {
            self.stage = Stage::Pinch;
        }
        Vec::new()
    }

    pub fn moved(&mut self, id: u64, at: Point, now: Instant) -> Vec<Act> {
        let Some(i) = self.fingers.iter().position(|f| f.id == id) else {
            return Vec::new();
        };
        let before = self.fingers[i].at;
        let start = self.fingers[i].start;
        if self.stage == Stage::Pinch {
            if i > 1 {
                return Vec::new();
            }
            let other = self.fingers[1 - i].at;
            self.fingers[i].at = at;
            let factor = apart(at, other).max(1.0) / apart(before, other).max(1.0);
            let (from, to) = (between(before, other), between(at, other));
            return vec![Act::Pinch(factor, (to.0 - from.0, to.1 - from.1))];
        }
        if i != 0 {
            return Vec::new();
        }
        self.fingers[0].at = at;
        match self.stage {
            Stage::Down { .. } if apart(start, at) > SLOP => self.set_off(start, at, now),
            Stage::Scroll(lock) => {
                self.trail.push((now, at));
                self.trail.retain(|(t, _)| now - *t <= SPEED_OVER);
                let by = locked((at.0 - before.0, at.1 - before.1), lock);
                vec![Act::Scroll(start, by)]
            }
            Stage::Drag => vec![Act::Move(at)],
            Stage::Hold => vec![Act::HoldMove(at)],
            _ => Vec::new(),
        }
    }

    /// The finger has moved too far to be tapping.
    fn set_off(&mut self, start: Point, at: Point, now: Instant) -> Vec<Act> {
        let (dx, dy) = (at.0 - start.0, at.1 - start.1);
        match self.role {
            Role::Drag => {
                self.stage = Stage::Drag;
                vec![Act::Press(start), Act::Move(at)]
            }
            Role::Scroll => {
                let lock = if dy.abs() > dx.abs() * 1.7 {
                    Lock::Up
                } else if dx.abs() > dy.abs() * 1.7 {
                    Lock::Sideways
                } else {
                    Lock::Free
                };
                self.stage = Stage::Scroll(lock);
                self.trail = vec![(now, at)];
                vec![Act::Scroll(start, locked((dx, dy), lock))]
            }
        }
    }

    pub fn up(&mut self, id: u64, at: Point, now: Instant) -> Vec<Act> {
        let Some(i) = self.fingers.iter().position(|f| f.id == id) else {
            return Vec::new();
        };
        let finger = self.fingers.remove(i);
        let stage = self.stage;
        if i == 0 || stage == Stage::Pinch {
            self.stage = if self.fingers.is_empty() {
                Stage::Idle
            } else {
                Stage::Spent
            };
        }
        match stage {
            Stage::Down { tap: true, .. } if i == 0 => vec![Act::Tap(self.tap(finger.start, now))],
            Stage::Scroll(lock) if i == 0 => {
                self.coast(finger.start, at, lock, now);
                Vec::new()
            }
            Stage::Drag if i == 0 => vec![Act::Release(at)],
            Stage::Hold if i == 0 => vec![Act::HoldEnd(at)],
            Stage::Pinch => vec![Act::PinchEnd],
            _ => Vec::new(),
        }
    }

    /// The system took the touch away, for a gesture of its own.
    pub fn cancelled(&mut self, id: u64) -> Vec<Act> {
        let Some(finger) = self.fingers.iter().find(|f| f.id == id) else {
            return Vec::new();
        };
        let at = finger.at;
        self.fingers.clear();
        match std::mem::replace(&mut self.stage, Stage::Idle) {
            Stage::Drag => vec![Act::Release(at)],
            Stage::Hold => vec![Act::HoldEnd(at)],
            Stage::Pinch => vec![Act::PinchEnd],
            _ => Vec::new(),
        }
    }

    /// Where a tap counts as being: a second one soon after lands exactly
    /// on the first, since fingers are less exact than a mouse.
    fn tap(&mut self, at: Point, now: Instant) -> Point {
        let at = match self.last_tap {
            Some((t, first)) if now - t < SECOND_TAP && apart(first, at) < SECOND_TAP_NEAR => first,
            _ => at,
        };
        self.last_tap = Some((now, at));
        at
    }

    fn coast(&mut self, from: Point, at: Point, lock: Lock, now: Instant) {
        self.trail.retain(|(t, _)| now - *t <= SPEED_OVER);
        let Some(&(since, first)) = self.trail.first() else {
            return;
        };
        let seconds = (now - since).as_secs_f32();
        if seconds < 0.008 {
            return;
        }
        let (dx, dy) = locked((at.0 - first.0, at.1 - first.1), lock);
        let limit = |d: f32| (d / seconds).clamp(-FASTEST, FASTEST);
        let speed = (limit(dx), limit(dy));
        if speed.0.hypot(speed.1) > SLOWEST * 3.0 {
            self.coasting = Some(Coasting {
                from,
                speed,
                last: now,
            });
        }
    }

    /// When `tick` next has something to do.
    pub fn deadline(&self) -> Option<Instant> {
        match self.stage {
            Stage::Down { since, tap: true } => Some(since + HOLD),
            _ => self.coasting.as_ref().map(|c| c.last + FRAME),
        }
    }

    /// Time has passed: a finger has been down long enough to be a long
    /// press, or scrolling coasts on.
    pub fn tick(&mut self, now: Instant) -> Vec<Act> {
        if let Stage::Down { since, tap: true } = self.stage
            && now >= since + HOLD
        {
            let at = self.fingers[0].start;
            // On something that is dragged a long press is a held button,
            // so a scroll arrow keeps going.
            return match self.role {
                Role::Scroll => {
                    self.stage = Stage::Hold;
                    vec![Act::Hold(at)]
                }
                Role::Drag => {
                    self.stage = Stage::Drag;
                    vec![Act::Press(at)]
                }
            };
        }
        let Some(c) = &mut self.coasting else {
            return Vec::new();
        };
        let seconds = (now.saturating_duration_since(c.last)).as_secs_f32();
        if seconds <= 0.0 {
            return Vec::new();
        }
        c.last = now;
        // The distance covered while the speed falls away smoothly.
        let left = (-seconds / COAST).exp();
        let distance = COAST * (1.0 - left);
        let by = (c.speed.0 * distance, c.speed.1 * distance);
        c.speed = (c.speed.0 * left, c.speed.1 * left);
        let from = c.from;
        if c.speed.0.hypot(c.speed.1) < SLOWEST {
            self.coasting = None;
        }
        vec![Act::Scroll(from, by)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(t: Instant, ms: u64) -> Instant {
        t + Duration::from_millis(ms)
    }

    #[test]
    fn a_second_tap_lands_on_the_first() {
        let t = Instant::now();
        let mut g = Gestures::default();
        assert!(g.down(1, (50.0, 50.0), Role::Scroll, t).is_empty());
        // A finger rolls a little as it lifts.
        assert!(g.moved(1, (53.0, 52.0), after(t, 30)).is_empty());
        assert_eq!(
            g.up(1, (53.0, 52.0), after(t, 60)),
            [Act::Tap((50.0, 50.0))]
        );
        g.down(2, (60.0, 58.0), Role::Scroll, after(t, 200));
        assert_eq!(
            g.up(2, (60.0, 58.0), after(t, 260)),
            [Act::Tap((50.0, 50.0))]
        );
        g.down(3, (60.0, 58.0), Role::Scroll, after(t, 1200));
        assert_eq!(
            g.up(3, (60.0, 58.0), after(t, 1260)),
            [Act::Tap((60.0, 58.0))]
        );
        assert_eq!(g.deadline(), None);
    }

    #[test]
    fn scrolling_keeps_its_direction_and_coasts_to_a_stop() {
        let t = Instant::now();
        let mut g = Gestures::default();
        g.down(1, (100.0, 400.0), Role::Scroll, t);
        let first = g.moved(1, (102.0, 380.0), after(t, 16));
        assert_eq!(first, [Act::Scroll((100.0, 400.0), (0.0, -20.0))]);
        for i in 1..=4u64 {
            let y = 380.0 - 20.0 * i as f32;
            let acts = g.moved(1, (110.0, y), after(t, 16 + 16 * i));
            assert_eq!(acts, [Act::Scroll((100.0, 400.0), (0.0, -20.0))]);
        }
        assert!(g.up(1, (110.0, 300.0), after(t, 82)).is_empty());
        let (mut now, mut far, mut turns) = (after(t, 82), 0.0, 0);
        while let Some(due) = g.deadline() {
            now = due.max(now);
            for act in g.tick(now) {
                let Act::Scroll(_, (dx, dy)) = act else {
                    panic!("{act:?}");
                };
                assert!(dx == 0.0 && dy < 0.0);
                far += dy;
            }
            turns += 1;
            assert!(turns < 400, "coasting never ends");
        }
        assert!(far < -100.0, "{far}");
    }

    #[test]
    fn touching_a_coasting_page_stops_it_and_is_not_a_tap() {
        let t = Instant::now();
        let mut g = Gestures::default();
        g.down(1, (100.0, 400.0), Role::Scroll, t);
        g.moved(1, (100.0, 380.0), after(t, 16));
        g.moved(1, (100.0, 340.0), after(t, 32));
        g.up(1, (100.0, 340.0), after(t, 40));
        assert!(g.deadline().is_some());
        g.down(2, (100.0, 300.0), Role::Scroll, after(t, 100));
        assert_eq!(g.deadline(), None);
        assert!(g.up(2, (100.0, 300.0), after(t, 150)).is_empty());
        // The menu bar, which does not scroll, answers at once.
        g.down(3, (100.0, 400.0), Role::Scroll, after(t, 1000));
        g.moved(3, (100.0, 380.0), after(t, 1016));
        g.moved(3, (100.0, 340.0), after(t, 1032));
        g.up(3, (100.0, 340.0), after(t, 1040));
        assert!(g.deadline().is_some());
        g.down(4, (30.0, 8.0), Role::Drag, after(t, 1100));
        assert_eq!(
            g.up(4, (30.0, 8.0), after(t, 1150)),
            [Act::Tap((30.0, 8.0))]
        );
    }

    #[test]
    fn a_long_press_selects_and_then_follows_the_finger() {
        let t = Instant::now();
        let mut g = Gestures::default();
        g.down(1, (10.0, 10.0), Role::Scroll, t);
        assert!(g.tick(after(t, 200)).is_empty());
        assert_eq!(g.tick(after(t, 500)), [Act::Hold((10.0, 10.0))]);
        assert_eq!(
            g.moved(1, (40.0, 10.0), after(t, 520)),
            [Act::HoldMove((40.0, 10.0))]
        );
        assert_eq!(
            g.up(1, (40.0, 10.0), after(t, 540)),
            [Act::HoldEnd((40.0, 10.0))]
        );
    }

    #[test]
    fn dragging_a_handle_presses_where_the_finger_landed() {
        let t = Instant::now();
        let mut g = Gestures::default();
        g.down(1, (10.0, 10.0), Role::Drag, t);
        assert_eq!(
            g.moved(1, (30.0, 10.0), after(t, 20)),
            [Act::Press((10.0, 10.0)), Act::Move((30.0, 10.0))]
        );
        // A palm that joins in changes nothing.
        g.down(2, (300.0, 300.0), Role::Scroll, after(t, 30));
        assert!(g.moved(2, (340.0, 300.0), after(t, 35)).is_empty());
        assert!(g.up(2, (340.0, 300.0), after(t, 40)).is_empty());
        assert_eq!(
            g.up(1, (30.0, 10.0), after(t, 50)),
            [Act::Release((30.0, 10.0))]
        );
        // The system taking a touch away lets go of what it dragged.
        g.down(3, (10.0, 10.0), Role::Drag, after(t, 900));
        g.moved(3, (30.0, 10.0), after(t, 910));
        assert_eq!(g.cancelled(3), [Act::Release((30.0, 10.0))]);
    }

    #[test]
    fn two_fingers_pinch_and_the_one_left_does_nothing() {
        let t = Instant::now();
        let mut g = Gestures::default();
        g.down(1, (100.0, 100.0), Role::Scroll, t);
        g.down(2, (200.0, 100.0), Role::Scroll, after(t, 10));
        assert_eq!(
            g.moved(2, (300.0, 100.0), after(t, 20)),
            [Act::Pinch(2.0, (50.0, 0.0))]
        );
        assert_eq!(g.up(2, (300.0, 100.0), after(t, 30)), [Act::PinchEnd]);
        assert!(g.moved(1, (100.0, 200.0), after(t, 40)).is_empty());
        assert!(g.up(1, (100.0, 200.0), after(t, 50)).is_empty());
        assert_eq!(g.deadline(), None);
    }
}
