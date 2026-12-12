//! Tooltips for the controls the pointer rests on.

use super::WinState;
use crate::{bars, toolbar};
use std::time::{Duration, Instant};

/// How long the pointer rests on a control before its tooltip shows.
pub(crate) const TIP_DELAY: Duration = Duration::from_millis(600);

/// How far below the top of a ribbon button its tip starts: under a large
/// button's icon (over its caption), and under a small button's row.
/// `chrome::draw_tip` adds its own 20 points to the point it is given.
const RIBBON_TIP_DROP: f32 = 26.0 - 20.0;

/// A tooltip waiting to show, or showing.
pub(super) struct Tip {
    pub(super) text: String,
    /// The pointer when it reached the control, in interface units.
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) due: Instant,
    pub(super) shown: bool,
}

impl WinState {
    /// The pointer reached a different control (or none): start that
    /// control's tooltip. Moving from one showing tip to the next control
    /// shows the next at once, as system tooltips do.
    pub(super) fn retip(&mut self, x: f32, y: f32) {
        // A ribbon button's tip sits at the same place on every button, just
        // under its icon, not under the pointer, so it never jumps about.
        let (mut x, mut y) = (x, y);
        let text = self
            .review
            .badge_hover
            .and_then(|i| self.review.badges.get(i).map(|b| b.tip.clone()))
            .or_else(|| self.tool_palette_tip())
            .or_else(|| {
                let item = self.toolbar.edit.as_ref()?.hover?;
                Some(item.label()).filter(|name| !name.is_empty())
            })
            .or_else(|| {
                let index = self.toolbar.ribbon_hover?;
                let tip = self.toolbar.ribbon.tip(index)?;
                if let Some((left, top)) = self.toolbar.ribbon.item_corner(index) {
                    (x, y) = (left + 4.0, top + RIBBON_TIP_DROP);
                }
                Some(tip).filter(|t| !t.is_empty())
            })
            .or_else(|| match (self.toolbar.hover, self.toolbar.bar_hover) {
                (Some(i), _) => toolbar::tip(i),
                (None, Some(hit)) => bars::tip(hit),
                (None, None) => None,
            });
        let quick = self.toolbar.tip.as_ref().is_some_and(|t| t.shown);
        let now = Instant::now();
        self.toolbar.tip = text.map(|text| Tip {
            text,
            x,
            y,
            due: if quick { now } else { now + TIP_DELAY },
            shown: quick,
        });
    }
}
