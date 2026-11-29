//! Smooth history scrolling: wheel and touchpad input become motion, and each frame turns
//! that motion into whole rows moved in the terminal plus a pixel offset below the row.

use std::time::{Duration, Instant};

use sumie_core::{mouse::MousePhase, scroll::Motion};
use sumie_ui::SCROLLBAR_ALPHA;

use super::{PaneState, Result, Session};

const VALUE120_PER_NOTCH: f64 = 120.0;
/// One logical pixel of finger movement in `Touch` units.
const VALUE120_PER_LOGICAL_PX: f64 = 12.0;
const DEFAULT_REFRESH: f64 = 1.0 / 60.0;
/// A frame later than this is a stall, not motion to catch up on.
const MAX_STEP: f64 = 0.1;
const BAR_HOLD: Duration = Duration::from_millis(500);
const BAR_FADE: Duration = Duration::from_millis(200);
const BAR_FRAME: Duration = Duration::from_millis(16);

#[derive(Default)]
pub(super) struct PaneScroll {
    motion: Motion,
    /// Pixels the content is scrolled up from its row boundary.
    sub: f64,
    /// The offset of the frame last presented, which is what the pointer sees.
    shown: u32,
    pub(super) scrollbar: Option<([u64; 2], u8)>,
    pub(super) scrollbar_deadline: Option<Instant>,
    scrollbar_dirty: bool,
}

impl PaneScroll {
    pub(super) fn offset(&self) -> u32 {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "below one row"
        )]
        {
            self.sub.round() as u32
        }
    }

    pub(super) const fn shown(&self) -> u32 {
        self.shown
    }

    pub(super) fn show(&mut self) {
        self.shown = self.offset();
        self.scrollbar_dirty = false;
    }

    /// Whether a frame is owed: the offset moved, or motion is still running.
    pub(super) fn pending(&self) -> bool {
        self.motion.active() || self.offset() != self.shown
    }

    /// Another input moved the viewport; drop the offset and any motion.
    pub(super) fn reset(&mut self) {
        self.motion.stop();
        self.sub = 0.0;
    }

    /// Take a wheel or touchpad event as smooth scrolling. Returns false when the program or
    /// the stepped route owns it.
    pub(super) fn wheel(
        &mut self,
        phase: MousePhase,
        scale: u32,
        cell: u32,
        lines: u8,
        now: Duration,
        smooth: impl FnOnce() -> bool,
    ) -> bool {
        if !matches!(
            phase,
            MousePhase::Wheel(_) | MousePhase::Touch(_) | MousePhase::TouchEnd
        ) {
            return false;
        }
        if !smooth() {
            self.reset();
            return false;
        }
        match phase {
            MousePhase::Wheel(value) => {
                let px = value / VALUE120_PER_NOTCH * f64::from(lines) * f64::from(cell);
                self.motion.wheel(px);
            }
            MousePhase::Touch(value) => {
                let px = value / VALUE120_PER_LOGICAL_PX * f64::from(scale) / 120.0;
                self.motion.touch(px, now);
            }
            _ => self.motion.release(now),
        }
        true
    }
}

/// Frame time from presentation timestamps, so motion keeps its speed when a frame is late.
pub(super) struct FrameClock {
    origin: Instant,
    latest: Option<(Duration, Duration)>,
    previous: Option<Duration>,
    last_tick: Option<Instant>,
    refresh: f64,
}

impl FrameClock {
    pub(super) fn new() -> Self {
        Self {
            origin: Instant::now(),
            latest: None,
            previous: None,
            last_tick: None,
            refresh: DEFAULT_REFRESH,
        }
    }

    pub(super) fn elapsed(&self) -> Duration {
        self.origin.elapsed()
    }

    /// Feedback for a presented frame: its time and the predicted refresh interval.
    pub(super) fn presented(&mut self, at: Duration, refresh: Duration) {
        self.latest = Some((at, refresh));
    }

    /// Forget the previous frame when motion starts after a pause.
    pub(super) fn restart(&mut self) {
        self.latest = None;
        self.previous = None;
        self.last_tick = None;
    }

    /// Seconds to advance for the frame about to be drawn.
    pub(super) fn tick(&mut self, now: Instant) -> f64 {
        let fallback = self
            .last_tick
            .map_or(self.refresh, |last| now.duration_since(last).as_secs_f64());
        let dt = match (self.latest.take(), self.previous) {
            (Some((at, refresh)), previous) if previous.is_none_or(|previous| at > previous) => {
                if !refresh.is_zero() {
                    self.refresh = refresh.as_secs_f64();
                }
                self.previous = Some(at);
                previous.map_or(fallback, |previous| {
                    at.saturating_sub(previous).as_secs_f64()
                })
            }
            _ => fallback,
        };
        self.last_tick = Some(now);
        dt.clamp(0.001, MAX_STEP)
    }
}

fn scrollbar_sample(
    last_scroll: Instant,
    now: Instant,
    reduce_motion: impl FnOnce() -> bool,
) -> (u8, Option<Instant>) {
    let fade = last_scroll + BAR_HOLD;
    let end = fade + BAR_FADE;
    if now < fade {
        (SCROLLBAR_ALPHA, Some(fade))
    } else if now >= end || reduce_motion() {
        (0, None)
    } else {
        let remaining = (end - now).as_nanos();
        let alpha = (u128::from(SCROLLBAR_ALPHA) * remaining).div_ceil(BAR_FADE.as_nanos());
        (
            u8::try_from(alpha).unwrap(),
            Some((now + BAR_FRAME).min(end)),
        )
    }
}

impl PaneState {
    /// New output while pinned to the bottom ends any offset: the newest row stays whole.
    pub(super) fn follow_output(&mut self) -> Result<()> {
        if self.scroll.pending() && self.pane.terminal.at_bottom()? {
            self.scroll.reset();
        }
        Ok(())
    }

    /// Advance the motion by `dt` seconds. Returns whether whole rows moved.
    fn step_scroll(&mut self, dt: f64, now: Instant) -> Result<bool> {
        let moved = self.scroll.motion.step(dt);
        if moved == 0.0 {
            return Ok(false);
        }
        let cell = f64::from(self.cell[1]);
        let total = self.scroll.sub + moved;
        let mut rows = (total / cell).floor();
        let mut sub = total - rows * cell;
        let before = self.scroll.offset();
        let (above, below) = self.pane.terminal.scroll_extent()?;
        #[expect(clippy::cast_precision_loss, reason = "row counts are far below 2^53")]
        let (above, below) = (above as f64, below as f64);
        if rows < -above || rows > below || (rows >= below && sub > 0.0) {
            // The end of the history: stop there with a whole row showing.
            rows = rows.clamp(-above, below);
            sub = 0.0;
            self.scroll.motion.stop();
        }
        self.scroll.sub = sub;
        if rows != 0.0 || self.scroll.offset() != before {
            self.pane.last_scroll = Some(now);
        }
        if rows == 0.0 {
            return Ok(false);
        }
        #[expect(clippy::cast_possible_truncation, reason = "clamped to the history")]
        self.pane.terminal.scroll_rows(rows as i32)?;
        self.snapshot_dirty = true;
        self.frame_dirty |= self.search.is_some() || self.selection.range().is_some();
        self.clear_selection();
        Ok(true)
    }

    fn step_scrollbar(&mut self, now: Instant, reduce_motion: impl FnOnce() -> bool) -> Result<()> {
        let Some(last) = self.pane.last_scroll else {
            return Ok(());
        };
        let (alpha, deadline) = scrollbar_sample(last, now, reduce_motion);
        let bar = if alpha == 0 || self.pane.terminal.alternate_screen()? {
            None
        } else {
            let (above, below) = self.pane.terminal.scroll_extent()?;
            (above != 0 || below != 0).then_some(([above, below], alpha))
        };
        if bar.is_none() {
            self.pane.last_scroll = None;
        }
        self.scroll.scrollbar_dirty |= self.scroll.scrollbar != bar;
        self.scroll.scrollbar = bar;
        self.scroll.scrollbar_deadline = bar.and(deadline);
        Ok(())
    }
}

impl Session {
    /// Switch smooth scrolling; turning it off drops every pane's offset so nothing stays shifted.
    pub(super) fn set_smooth_scroll(&mut self, on: bool) {
        if self.smooth_scroll && !on {
            for pane in self.all_panes_mut() {
                pane.scroll.reset();
                pane.frame_dirty = true;
            }
        }
        self.smooth_scroll = on;
    }

    /// Advance every visible pane's scroll motion for the frame about to be drawn.
    pub(super) fn step_scroll(
        &mut self,
        now: Instant,
        mut reduce_motion: impl FnMut() -> bool,
    ) -> Result<()> {
        let tab = self.tabs.active_mut().expect("live window");
        let mut reduced = None;
        let mut reduce_motion = || *reduced.get_or_insert_with(&mut reduce_motion);
        let dt = if self.frame_retry.is_some() {
            None
        } else {
            let animating = tab
                .layout
                .panes
                .iter()
                .any(|&(id, _)| tab.get(id).scroll.motion.active());
            if animating && !reduce_motion() {
                Some(self.clock.tick(now))
            } else {
                if animating {
                    for pane in &mut tab.panes {
                        pane.scroll.reset();
                    }
                }
                self.clock.restart();
                None
            }
        };
        let mut moved = false;
        for i in 0..tab.layout.panes.len() {
            let pane = tab.get_mut(tab.layout.panes[i].0);
            if let Some(dt) = dt {
                moved |= pane.step_scroll(dt, now)?;
            }
            pane.step_scrollbar(now, &mut reduce_motion)?;
        }
        if moved {
            self.link_pointer.clear_link();
        }
        Ok(())
    }

    pub(super) fn scroll_pending(&self) -> bool {
        let tab = self.tabs.active().expect("live window");
        tab.layout.panes.iter().any(|&(id, _)| {
            let scroll = &tab.get(id).scroll;
            scroll.pending() || scroll.scrollbar_dirty
        })
    }

    pub(super) fn show_scroll(&mut self) {
        let tab = self.tabs.active_mut().expect("live window");
        for i in 0..tab.layout.panes.len() {
            tab.get_mut(tab.layout.panes[i].0).scroll.show();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrollbar_holds_then_fades_or_hides_without_motion() {
        let last = Instant::now();
        let hold = last + Duration::from_millis(500);
        let middle = last + Duration::from_millis(600);
        let end = last + Duration::from_millis(700);
        assert_eq!(scrollbar_sample(last, last, || false), (128, Some(hold)));
        assert_eq!(scrollbar_sample(last, last, || true), (128, Some(hold)));
        assert_eq!(scrollbar_sample(last, hold, || true), (0, None));
        assert_eq!(
            scrollbar_sample(last, middle, || false),
            (64, Some(middle + Duration::from_millis(16)))
        );
        assert_eq!(scrollbar_sample(last, end, || false), (0, None));
        assert_eq!(scrollbar_sample(middle, middle, || false).0, 128);
    }

    #[test]
    fn reduced_motion_routes_wheel_to_stepped_scrolling_and_stops_coasting() {
        let mut scroll = PaneScroll::default();
        let event = MousePhase::Wheel(120.0);
        assert!(scroll.wheel(event, 120, 16, 3, Duration::ZERO, || true));
        assert!(scroll.pending());
        assert!(!scroll.wheel(event, 120, 16, 3, Duration::ZERO, || false));
        assert!(!scroll.pending());
    }

    #[test]
    fn a_smooth_notch_glides_the_configured_lines() {
        let mut scroll = PaneScroll::default();
        let notch = MousePhase::Wheel(120.0);
        assert!(scroll.wheel(notch, 120, 16, 5, Duration::ZERO, || true));
        let moved: f64 = (0..100).map(|_| scroll.motion.step(0.05)).sum();
        assert!((moved - 80.0).abs() < 0.5, "{moved}");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn reduced_motion_wheel_falls_through_and_scrolls_three_rows() {
        use std::collections::BTreeMap;

        use crate::input::{self, Effect, Routing};
        use crate::tests::{close, ready_pane};
        use sumie_core::{CellPosition, KeyModifiers};

        let mut pane = ready_pane("printf 'READY\\n'; exec /bin/cat", &BTreeMap::default());
        for _ in 0..12 {
            pane.terminal.write(b"\r\n");
        }
        let event = MousePhase::Wheel(-120.0);
        assert!(!PaneScroll::default().wheel(event, 120, 24, 3, Duration::ZERO, || false));
        let mouse = input::mouse_event(
            event,
            KeyModifiers::default(),
            (CellPosition { column: 0, row: 0 }, [0.0; 2], true),
        );
        let effect = Routing::default().pointer(&mut pane, false, mouse, || None);
        assert_eq!(effect.unwrap(), Effect::ViewportChanged);
        assert_eq!(pane.terminal.scroll_extent().unwrap().1, 3);
        close(pane);
    }
}
