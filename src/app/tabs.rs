mod activity;
mod host;
mod pace;
mod strip;

pub(super) use host::PaneHost;
pub(super) use pace::SnapshotPace;

use std::ops::ControlFlow::{self, Break, Continue};
use std::time::{Duration, Instant};

use crate::platform::{
    Event, PointerButton as Button, PointerEvent, PointerPhase as Phase, Position,
};
use sumie_core::{
    CellRange, Pane, PaneAction, PaneCommand, SelectionPoint, TabAction, splits::Rect,
};
use sumie_ui::TabHit;

use super::notices::{Alerts, Serviced};
use super::window_events::{Confirmation, running};
use super::{Launch, PaneState, PaneTab, Result, Session, View};
use crate::platform::WindowOps;

/// How long to keep draining output after the child is reaped.
const EXIT_DRAIN: Duration = Duration::from_millis(100);

#[derive(Clone, Copy)]
pub(super) enum Action {
    Key(TabAction),
    Pane(PaneAction),
    Close(usize),
    Settings,
    NewWindow,
}

#[derive(Default)]
pub(super) struct BarPointer {
    grid: [bool; 3],
    captured: [bool; 3],
    wheel: f64,
}

impl BarPointer {
    pub(super) fn route(
        &mut self,
        hit: Option<TabHit>,
        over: bool,
        phase: Phase,
    ) -> ControlFlow<Option<Action>> {
        if !over {
            self.wheel = 0.0;
        }
        match phase {
            Phase::Cancel => {
                *self = Self::default();
                Continue(())
            }
            Phase::Release(button) => {
                if std::mem::take(&mut self.grid[button as usize]) {
                    return Continue(());
                }
                if std::mem::take(&mut self.captured[button as usize]) || over {
                    Break(None)
                } else {
                    Continue(())
                }
            }
            Phase::Press(button, _) if over => {
                self.captured[button as usize] = true;
                Break(hit.and_then(|hit| match (button, hit) {
                    (Button::Left, TabHit::Tab(i)) => Some(Action::Key(TabAction::Select(i))),
                    (Button::Left, TabHit::New) => Some(Action::Key(TabAction::Open)),
                    (Button::Left, TabHit::Close(i))
                    | (Button::Middle, TabHit::Tab(i) | TabHit::Close(i)) => Some(Action::Close(i)),
                    _ => None,
                }))
            }
            Phase::Press(button, _) => {
                self.grid[button as usize] = true;
                Continue(())
            }
            Phase::Wheel(delta) if over => {
                self.wheel += delta;
                if self.wheel.abs() < 120.0 {
                    return Break(None);
                }
                #[expect(clippy::cast_possible_truncation, reason = "emit whole notches")]
                let steps = (self.wheel / 120.0) as isize;
                self.wheel %= 120.0;
                Break(Some(Action::Key(TabAction::Cycle(steps))))
            }
            Phase::Motion
                if self.captured.contains(&true) || (over && !self.grid.contains(&true)) =>
            {
                Break(None)
            }
            _ => Continue(()),
        }
    }

    fn change_recipient(&mut self) {
        for (captured, pressed) in self.captured.iter_mut().zip(&mut self.grid) {
            *captured |= std::mem::take(pressed);
        }
    }
}

impl PaneState {
    pub(super) fn label<'a>(&'a self, shell: &'a str) -> &'a str {
        if !self.title.is_empty() {
            &self.title
        } else if !self.directory.label.is_empty() {
            &self.directory.label
        } else {
            shell
        }
    }

    pub(super) fn resize_grid(&mut self, rect: Rect, view: &View) -> Result<()> {
        let old = std::mem::replace(&mut self.rect, rect);
        self.frame_dirty |= old != rect;
        let size = view.pane_size(rect);
        let px = [size.width_px, size.height_px];
        if self.viewport_px == px && self.cell == view.cell {
            return Ok(());
        }
        self.cell = view.cell;
        self.viewport_px = px;
        self.scroll.reset();
        self.clear_selection();
        self.pane.command(PaneCommand::Resize {
            cols: size.cols,
            rows: size.rows,
            px,
            cell_px: view.cell,
        })?;
        self.activity_after = Some(Instant::now() + activity::RESIZE_QUIET);
        if let Some(bar) = &mut self.search {
            bar.resized();
        }
        self.snapshot_dirty = true;
        self.frame_dirty = true;
        Ok(())
    }

    /// When held output may be shown.
    pub(super) fn snapshot_due(&self) -> Option<Instant> {
        self.snapshot_pace.due()
    }

    /// Rebuild now, including output that is still waiting on the pace.
    pub(super) fn update_snapshot(&mut self) -> Result<()> {
        self.snapshot_dirty |= self.snapshot_pace.held();
        self.rebuild_snapshot()
    }

    /// Rebuild unless only paced output is pending.
    pub(super) fn rebuild_snapshot(&mut self) -> Result<()> {
        if self.snapshot_dirty {
            self.snapshot_dirty = false;
            self.snapshot_pace.rebuilt(Instant::now());
            self.hover.before_snapshot(&self.pane.terminal);
            let next = self.pane.snapshot()?;
            self.follow_selection()?;
            if let Some(range) = self.selection.range()
                && !self
                    .pane
                    .terminal
                    .selection_text_matches(range, &self.selected_text)?
            {
                if self.selection.dragging() {
                    // A status line redrawn under the pointer must not end the gesture.
                    self.pane
                        .terminal
                        .write_selection_text(range, &mut self.selected_text)?;
                } else {
                    self.clear_selection();
                    self.frame_dirty = true;
                }
            }
            if self.snapshot.as_ref() != Some(&next) {
                self.snapshot = Some(next);
                self.frame_dirty = true;
            }
        }
        Ok(())
    }

    /// Place the selection where its pinned text now is in the viewport, hide it while
    /// the other screen is active, and clear it once history eviction drops an endpoint.
    fn follow_selection(&mut self) -> Result<()> {
        let Some(pins) = &self.selection_pins else {
            return Ok(());
        };
        let terminal = &self.pane.terminal;
        let mut range = None;
        if terminal.alternate_screen()? == pins.alternate {
            let (Some(start), Some(end)) = (pins.start.position()?, pins.end.position()?) else {
                self.clear_selection();
                self.frame_dirty = true;
                return Ok(());
            };
            let top = i64::from(terminal.viewport_top()?);
            let point = |(row, column): (u32, u16)| SelectionPoint {
                row: i64::from(row) - top,
                column,
            };
            range = Some(CellRange {
                start: point(start),
                end: point(end),
            });
        }
        if range != self.selection.range() {
            self.frame_dirty = true;
            if !self.selection.follow(range) {
                self.clear_selection();
            }
        }
        Ok(())
    }

    pub(super) fn input_closed(&self) -> bool {
        self.exited || self.drain_deadline.is_some()
    }

    fn service(
        &mut self,
        window: &mut impl WindowOps,
        active: bool,
        host: &[u8],
        watch_at: Option<Instant>,
        labels_changed: &mut bool,
        alerts: &mut Alerts,
    ) -> Result<Serviced> {
        let now = alerts.now;
        self.snapshot_dirty |= self.snapshot_pace.released(now);
        self.snapshot_dirty |= self.pane.terminal.expire_render_hold(now)?;
        let ready = window.take_ready(self.id);
        let mut serviced = Serviced::default();
        if ready.exit {
            self.pane.pty.service_child()?;
        }
        let reaped = ready.exit && self.pane.pty.exit_fd().is_none();
        if reaped {
            window.stop_exit(self.id);
            self.drain_deadline = Some(now + EXIT_DRAIN);
        }
        let expired = self.drain_deadline.is_some_and(|at| now >= at);
        if ready.output || reaped || expired {
            let batch =
                activity::Batch::begin(&mut self.pane.terminal, watch_at, self.activity_after)?;
            let (drained, eof) = self.pane.drain_output()?;
            let dirty = drained > 0;
            if dirty {
                self.snapshot_dirty |= self.snapshot_pace.output(now, self.snapshot_dirty, drained);
                self.follow_output()?;
                serviced.activity |= batch.changed(&mut self.pane.terminal)?;
                window.reset_blink(self.id);
            }
            if dirty && let Some(bar) = &mut self.search {
                bar.output(&self.pane.terminal)?;
                self.frame_dirty = true;
            }
            self.handle_events(window, active, labels_changed, alerts, &mut serviced);
            if dirty {
                let changed = self
                    .pane
                    .terminal
                    .with_pwd(|uri| self.directory.update(uri, host))?;
                *labels_changed |= changed && self.title.is_empty();
            }
            if eof {
                window.stop_output(self.id);
                serviced.exited = self.drain_deadline.is_some();
            }
        }
        serviced.exited |= expired;
        if ready.input && !self.input_closed() {
            serviced.exited = !self.pane.pty.flush_input()?;
        }
        Ok(serviced)
    }
}

impl Session {
    pub(super) fn active(&self) -> &PaneState {
        self.tabs.active().expect("live window").focused()
    }
    pub(super) fn active_mut(&mut self) -> &mut PaneState {
        self.tabs.active_mut().expect("live window").focused_mut()
    }

    pub(super) fn bar_input(&mut self, event: &Event) -> ControlFlow<Option<Action>> {
        match *event {
            Event::Pointer(PointerEvent {
                position, phase, ..
            }) => {
                let hit = if matches!(phase, Phase::Press(..)) {
                    self.view.tab_hit(position)
                } else {
                    None
                };
                let routed = self
                    .pointer
                    .route(hit, self.view.over_tab_bar(position), phase);
                self.update_tab_hover((!matches!(phase, Phase::Cancel)).then_some(position));
                routed
            }
            Event::PointerEntered { position, .. } => {
                self.update_tab_hover(Some(position));
                Continue(())
            }
            _ => Continue(()),
        }
    }

    fn update_tab_hover(&mut self, position: Option<Position>) {
        let pressed = self.pointer.grid.contains(&true) || self.pointer.captured.contains(&true);
        if self.view.set_tab_pointer(position.filter(|_| !pressed)) {
            self.active_mut().frame_dirty = true;
        }
    }

    pub(super) fn input_target(&self, event: &Event) -> Option<(usize, u64, u64)> {
        if let Some(id) = self.routing.release_owner(event)
            && id != self.active().id
        {
            let index = self
                .tabs
                .as_slice()
                .iter()
                .position(|tab| tab.panes.binary_search_by_key(&id, |p| p.id).is_ok())?;
            return Some((index, id, self.routing.generation));
        }
        if let Event::ClipboardText { generation, .. }
        | Event::ImeCommit {
            recipient: generation,
            ..
        } = event
        {
            return self
                .tabs
                .as_slice()
                .iter()
                .enumerate()
                .find_map(|(i, tab)| {
                    let pane = tab
                        .panes
                        .iter()
                        .find(|p| p.text_recipient == Some(*generation))?;
                    Some((i, pane.id, *generation))
                });
        }
        Some((
            self.tabs.active_index()?,
            self.active().id,
            self.routing.generation,
        ))
    }

    fn open_tab(
        &mut self,
        window: &mut impl WindowOps,
        config: &sumie_config::Config,
        launch: Launch,
    ) -> Result<()> {
        let count = self.tabs.as_slice().len();
        let resized = self.view.set_tab_count(count + 1);
        let prepared = resized.and_then(|resized| {
            self.spawn_pane(self.view.content_rect(), config, launch, window)
                .map(|pane| (pane, resized))
        });
        let (pane, resized) = match prepared {
            Ok(prepared) => prepared,
            Err(error) => {
                self.view.set_tab_count(count)?;
                self.active_mut().frame_dirty = true;
                tracing::warn!(%error, "could not open tab");
                return Ok(());
            }
        };
        let resize = if resized { self.resize_grid() } else { Ok(()) };
        if resize.is_err() {
            return resize.and(self.retire(pane, window));
        }
        let old = self.tabs.active_index().map(|i| (i, self.active().id));
        self.tabs.open(PaneTab::new(pane));
        self.focus_changed(old, window, true)
    }

    pub(super) fn apply(
        &mut self,
        action: Action,
        window: &mut impl WindowOps,
        config: &sumie_config::Config,
    ) -> Result<()> {
        let index = self.tabs.active_index().unwrap();
        let old = self.active().id;
        match action {
            Action::Key(TabAction::Open) => self.open_tab(window, config, Launch::Shell)?,
            Action::Settings => self.open_tab(window, config, Launch::Settings)?,
            Action::NewWindow => window.open_window(self.inherited_cwd()),
            Action::Close(i)
                if config.window.confirm_close() && running(&self.tabs.as_slice()[i].panes)? =>
            {
                let id = self.tabs.as_slice()[i].panes[0].id;
                self.ask(Confirmation::Tab(id), config.language());
            }
            Action::Close(i) => self.close_tab(i, window)?,
            Action::Key(TabAction::Close)
                if config.window.confirm_close()
                    && running(std::slice::from_ref(self.active()))? =>
            {
                self.ask(Confirmation::Pane(old), config.language());
            }
            Action::Key(TabAction::Close) => self.close_pane(index, old, window)?,
            Action::Pane(command) => self.pane_action(command, old, window, config)?,
            Action::Key(nav) if self.tabs.navigate(nav) => {
                if matches!(nav, TabAction::MoveLeft | TabAction::MoveRight) {
                    self.view.reset_hits();
                    self.active_mut().frame_dirty = true;
                } else {
                    self.focus_changed(Some((index, old)), window, true)?;
                }
            }
            Action::Key(_) => (),
        }
        Ok(())
    }

    pub(super) fn focus_changed(
        &mut self,
        old: Option<(usize, u64)>,
        window: &mut impl WindowOps,
        tab_changed: bool,
    ) -> Result<()> {
        self.link_pointer.clear_link();
        if let Some((i, id)) = old {
            self.link_pointer.leave_thumbnail(&self.view, id);
            let old_tab = &mut self.tabs.as_mut_slice()[i];
            for pane in &mut old_tab.panes {
                pane.clear_link_hover();
            }
            let tab = old_tab.get_mut(id);
            tab.frame_dirty = true;
            window.watch_blink(id, false)?;
            tab.pane.leave_tab()?;
        }
        if tab_changed {
            let tab = self.tabs.active_mut().expect("live window");
            tab.activity = false;
            for pane in &mut tab.panes {
                pane.hide_viewer();
            }
            self.pointer.change_recipient();
            let pointer = std::mem::take(&mut self.pane_pointer);
            self.pane_pointer.visible_panes = pointer.visible_panes;
        } else {
            self.pane_pointer.reset();
        }
        self.routing.reset_pointer();
        let generation = self.routing.change_recipient();
        let recipient = *self.active_mut().text_recipient.get_or_insert(generation);
        window.set_input_generation(generation, recipient);
        self.view.reset_hits();
        self.view.preedit.clear();
        self.view.search_bar = self.active().search.as_ref().map(|_| String::new());
        self.view.search_highlights.clear();
        self.active_mut().frame_dirty = true;
        window.queue_title(self.active().label(&self.shell).to_owned());
        Ok(())
    }

    pub(super) fn close_tab(&mut self, index: usize, window: &mut impl WindowOps) -> Result<()> {
        let focused = self.tabs.active_index() == Some(index);
        self.retire_tab(index, window)?;
        let count = self.tabs.as_slice().len();
        if count != 0 {
            if self.view.set_tab_count(count)? {
                self.resize_grid()?;
            }
            if focused {
                self.focus_changed(None, window, true)?;
            }
            self.active_mut().frame_dirty = true;
        }
        Ok(())
    }

    pub(super) fn service_pty(
        &mut self,
        now: Instant,
        window_visible: bool,
        window: &mut impl WindowOps,
    ) -> Result<bool> {
        let Some(active_index) = self.tabs.active_index() else {
            return Ok(false);
        };
        let mut exited = false;
        let mut labels_changed = false;
        let active = self.active().id;
        let mut activity_changed = false;
        let mut alerts = Alerts {
            gate: &mut self.notices,
            now,
            visible: false,
            background: false,
        };
        for (index, tab) in self.tabs.as_mut_slice().iter_mut().enumerate() {
            let focused = tab.tree.focused();
            alerts.background = index != active_index;
            for pane in &mut tab.panes {
                alerts.visible =
                    window_visible && self.pane_pointer.visible_panes.contains(&pane.id);
                let mut changed = false;
                let watch_at = (index != active_index && !tab.activity).then_some(now);
                let mut serviced = pane.service(
                    window,
                    pane.id == active,
                    self.host.as_bytes(),
                    watch_at,
                    &mut changed,
                    &mut alerts,
                )?;
                pane.settle_progress(&mut serviced, now);
                pane.exited |= serviced.exited;
                activity_changed |= serviced.activity || serviced.progress;
                tab.activity |= serviced.activity;
                if pane.snapshot_dirty {
                    self.pane_pointer.image_click.refresh_viewer(
                        pane,
                        (pane.id == active).then_some((
                            &mut self.view,
                            &mut self.routing,
                            &mut *window,
                        )),
                    )?;
                }
                exited |= pane.exited;
                labels_changed |= changed && pane.id == focused;
                if changed && pane.id == active {
                    window.queue_title(pane.label(&self.shell).to_owned());
                }
            }
        }
        self.active_mut().frame_dirty |= labels_changed || activity_changed;
        Ok(exited)
    }

    pub(super) fn close_pane(
        &mut self,
        index: usize,
        id: u64,
        window: &mut impl WindowOps,
    ) -> Result<()> {
        if self.tabs.as_slice()[index].panes.len() == 1 {
            return self.close_tab(index, window);
        }
        let current_tab = self.tabs.active_index() == Some(index);
        let tab = &mut self.tabs.as_mut_slice()[index];
        let changed = tab.tree.focused() == id;
        tab.tree.close(id);
        let pane = tab.remove(id);
        let resize = tab.resize_grid(&self.view);
        resize.and(self.retire(pane, window))?;
        if current_tab && changed {
            self.focus_changed(None, window, false)?;
        } else if changed {
            self.active_mut().frame_dirty = true;
        }
        Ok(())
    }

    // Output after the exit drain (a descendant keeping the PTY open) is lost.
    pub(super) fn close_exited(&mut self, window: &mut impl WindowOps) -> Result<bool> {
        for index in (0..self.tabs.as_slice().len()).rev() {
            for leaf in (0..self.tabs.as_slice()[index].panes.len()).rev() {
                let pane = &self.tabs.as_slice()[index].panes[leaf];
                if pane.exited {
                    self.close_pane(index, pane.id, window)?;
                }
            }
        }
        Ok(self.tabs.active().is_none())
    }
}

#[cfg(test)]
mod tests;
