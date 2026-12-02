//! The process's windows: each event goes to its window, Quit to all of them, and the loop
//! ends after the last window is gone.

use std::{ops::ControlFlow, path::PathBuf};

use sumie_macos::{
    Bridges, Event, Platform, WindowContext, WindowId,
    termination::{Quit, Termination},
};

use super::{Driver, Open, Process, SIZE, Start, State, login};
use crate::{
    Error, Result, capture,
    login::Environment,
    macos::window::{ProcessRequest, Shared},
};

/// The process's windows in the order they opened.
pub(in crate::macos) struct Windows {
    environment: Environment,
    pub(in crate::macos) drivers: Vec<(WindowId, Driver)>,
    process: Process,
    /// The pasteboard order and the context menu turn of every window.
    shared: Shared,
    /// The fatal error the loop ends with once draining is done.
    failure: Option<Error>,
    /// Whether input methods compose in new windows.
    ime: bool,
    /// Whether a window opened since the start or the last [`Self::reset`]; the loop ends
    /// when none is left.
    started: bool,
    /// Where New Window from the menus goes.
    focused: Option<WindowId>,
    /// Where the latest context menu's choice goes.
    menu: Option<WindowId>,
    /// What the counted window presented before it closed.
    pub(super) presented: u64,
}

impl Windows {
    /// Resolve the login shell; call before the first window opens. `ime` lets input methods
    /// compose in every window.
    pub(in crate::macos) fn new(ime: bool) -> Result<Self> {
        Ok(Self {
            environment: login::prepare()?,
            drivers: Vec::new(),
            process: Process {
                termination: Termination::default(),
                open: 0,
            },
            shared: Shared::default(),
            failure: None,
            ime,
            started: false,
            focused: None,
            menu: None,
            presented: 0,
        })
    }

    /// Open a window for `platform`; its first shell starts in `capture`'s directory.
    pub(in crate::macos) fn open(
        &mut self,
        bridges: &Bridges,
        platform: Platform,
        capture: capture::Options,
    ) -> Result<WindowId> {
        let id = platform.id();
        let start = Start {
            capture,
            environment: self.environment.clone(),
        };
        let mut driver = Driver::open(bridges.spawn(id)?, platform, start, &self.shared)?;
        if let State::Open(open) = &mut driver.state {
            open.window.set_ime(self.ime);
        }
        self.drivers.push((id, driver));
        self.process.open += 1;
        self.started = true;
        self.focused = Some(id);
        Ok(id)
    }

    /// Forget the drained windows' process state, so the next window starts a new one: the
    /// runner reopens a window in the same process.
    #[cfg(feature = "macos-ci")]
    pub(in crate::macos) fn reset(&mut self) {
        self.process.termination.cancel();
        self.started = false;
    }

    fn is_open(&self, id: WindowId) -> bool {
        self.drivers
            .iter()
            .any(|(window, driver)| *window == id && matches!(driver.state, State::Open(_)))
    }

    /// The open window `id` once its session started.
    fn session(&mut self, id: WindowId) -> Option<&mut Open> {
        self.drivers
            .iter_mut()
            .find_map(|(window, driver)| match &mut driver.state {
                State::Open(open) if *window == id && open.app.is_some() => Some(&mut **open),
                _ => None,
            })
    }

    /// Whether `id` is still open or draining.
    #[cfg(feature = "macos-ci")]
    pub(in crate::macos) fn contains(&self, id: WindowId) -> bool {
        self.drivers.iter().any(|(window, _)| *window == id)
    }

    /// Handle an event for `target`, or for the application without one.
    pub(in crate::macos) fn handle(
        &mut self,
        context: &WindowContext,
        bridges: &Bridges,
        target: Option<WindowId>,
        event: Event,
    ) -> Result<ControlFlow<()>> {
        let result = self.step(context, bridges, target, event);
        self.settle(context, result)
    }

    /// A fatal error drains every window like Quit; the loop then ends with that error. An
    /// error while draining after one ends the loop at once, with the first.
    pub(in crate::macos) fn settle(
        &mut self,
        context: &WindowContext,
        result: Result<ControlFlow<()>>,
    ) -> Result<ControlFlow<()>> {
        let flow = match result {
            Ok(flow) => flow,
            Err(error) => self.fail(context, error)?,
        };
        match (flow, self.failure.take()) {
            (ControlFlow::Break(()), Some(error)) => Err(error),
            (flow, failure) => {
                self.failure = failure;
                Ok(flow)
            }
        }
    }

    fn fail(&mut self, context: &WindowContext, error: Error) -> Result<ControlFlow<()>> {
        if let Some(first) = self.failure.take() {
            tracing::error!(%error, "a second error ended draining");
            // winit cannot close a window once the loop ended: release them all here.
            self.drivers.clear();
            return Err(first);
        }
        tracing::error!(%error, "draining after a fatal error");
        self.failure = Some(error);
        self.drain(context, Quit::Ordinary)
            .or_else(|error| self.fail(context, error))
    }

    /// Quit closes every window. While one runs programs that confirm-close protects, one
    /// confirmation asks first, in the focused window brought forward; cancelling it closes
    /// nothing, and `y` drains every window at the next turn.
    fn quit(&mut self, context: &WindowContext) -> Result<ControlFlow<()>> {
        let mut confirm = false;
        for (_, driver) in &self.drivers {
            if let State::Open(open) = &driver.state
                && let Some(app) = &open.app
            {
                confirm |= app.quit_needs_confirmation()?;
            }
        }
        if !confirm {
            return self.drain(context, Quit::Ordinary);
        }
        let focused = self.focused.filter(|id| self.session(*id).is_some());
        let newest = || {
            let mut newest = self.drivers.iter().rev();
            newest.find_map(|(id, driver)| match &driver.state {
                State::Open(open) if open.app.is_some() => Some(*id),
                _ => None,
            })
        };
        if let Some(open) = focused.or_else(newest).and_then(|id| self.session(id)) {
            open.window.platform().raise();
            if let Some(app) = &mut open.app {
                app.ask_quit();
            }
        }
        Ok(self.finish())
    }

    /// Drain every window, or upgrade the drain to a system quit.
    fn drain(&mut self, context: &WindowContext, quit: Quit) -> Result<ControlFlow<()>> {
        self.process.termination.begin(quit)?;
        // An error in one window leaves the others draining; the first error ends the loop.
        let mut drained = Ok(());
        for (_, driver) in &mut self.drivers {
            drained = drained.and(driver.drain(context, &mut self.process));
        }
        drained?;
        Ok(self.finish())
    }

    fn step(
        &mut self,
        context: &WindowContext,
        bridges: &Bridges,
        target: Option<WindowId>,
        event: Event,
    ) -> Result<ControlFlow<()>> {
        match (target, event) {
            (None, Event::Quit(Quit::Ordinary)) if !self.drivers.is_empty() => {
                return self.quit(context);
            }
            (None, Event::Quit(quit)) => return self.drain(context, quit),
            (None, Event::AboutToWait) => self.turn(context, bridges)?,
            (None, Event::NewWindow) => {
                let target = self.focused.filter(|id| self.is_open(*id)).or_else(|| {
                    let mut newest = self.drivers.iter().rev();
                    newest.find_map(|(id, _)| self.is_open(*id).then_some(*id))
                });
                self.choose(context, target, Event::NewWindow)?;
            }
            (None, Event::ContextMenuItem(index)) => {
                self.choose(context, self.menu, Event::ContextMenuItem(index))?;
            }
            (Some(id), event) => {
                if let Event::Focused(true) = event {
                    self.focused = Some(id);
                }
                self.deliver(context, id, event)?;
            }
            _ => (),
        }
        // After the windows a closing one asked for opened: the process drains once none is
        // left open.
        if self.started && self.process.open == 0 {
            self.process.termination.begin(Quit::Ordinary)?;
        }
        Ok(self.finish())
    }

    /// Run every window's turn, then open the windows they asked for, also those of a window
    /// that closed in the turn, unless the process drains; a confirmed Quit drains every
    /// window.
    fn turn(&mut self, context: &WindowContext, bridges: &Bridges) -> Result<()> {
        self.shared.menu.begin();
        self.broadcast(context, || Event::AboutToWait)?;
        let mut requested = Vec::new();
        let mut quit = false;
        for (id, driver) in &mut self.drivers {
            let (State::Open(open) | State::Hiding(open, _)) = &mut driver.state else {
                continue;
            };
            if open.window.take_menu_shown() {
                self.menu = Some(*id);
            }
            for request in open.window.take_process_requests() {
                match request {
                    ProcessRequest::NewWindow(cwd) => requested.push(cwd),
                    ProcessRequest::Quit => quit = true,
                }
            }
            // Another window's pasteboard request may have finished in this turn.
            open.window.start_pasteboard();
        }
        if quit {
            // The step ends with `finish`.
            let _ = self.drain(context, Quit::Ordinary)?;
        }
        if self.process.termination.draining() {
            return Ok(());
        }
        // A window that cannot open leaves the others running.
        for cwd in requested {
            if let Err(error) = self.open_in(context, bridges, cwd) {
                tracing::warn!(%error, "could not open a new window");
            }
        }
        Ok(())
    }

    /// Open a window whose first shell starts in `cwd`.
    fn open_in(
        &mut self,
        context: &WindowContext,
        bridges: &Bridges,
        cwd: PathBuf,
    ) -> Result<WindowId> {
        let capture = capture::Options {
            directory: Some(cwd),
            ..capture::Options::default()
        };
        self.open(bridges, Platform::create(context, "sumie", SIZE)?, capture)
    }

    fn broadcast(&mut self, context: &WindowContext, event: impl Fn() -> Event) -> Result<()> {
        for (_, driver) in &mut self.drivers {
            driver.step(context, event(), &mut self.process)?;
        }
        Ok(())
    }

    /// Deliver a window's event; a wake only while its bridge still has reports.
    fn deliver(&mut self, context: &WindowContext, id: WindowId, event: Event) -> Result<()> {
        let ready = matches!(event, Event::Ready);
        let windows = self.drivers.iter();
        let found = recipients(windows.map(|(w, d)| (*w, d.has_window())), id, ready);
        if !ready {
            return match found.first() {
                Some(&index) => self.drivers[index]
                    .1
                    .step(context, event, &mut self.process),
                None => Ok(()),
            };
        }
        let mut result = Ok(());
        for index in found {
            let driver = &mut self.drivers[index].1;
            if driver.bridge.readiness().accept_wake() {
                result = result.and(driver.step(context, Event::Ready, &mut self.process));
            }
        }
        result
    }

    /// Deliver a menu choice to `target` while it is open.
    fn choose(
        &mut self,
        context: &WindowContext,
        target: Option<WindowId>,
        event: Event,
    ) -> Result<()> {
        match self
            .drivers
            .iter_mut()
            .find(|(id, driver)| Some(*id) == target && matches!(driver.state, State::Open(_)))
        {
            Some((_, driver)) => driver.step(context, event, &mut self.process),
            None => Ok(()),
        }
    }

    /// Drop the reaped windows; end the loop once the last is gone.
    fn finish(&mut self) -> ControlFlow<()> {
        let presented = &mut self.presented;
        self.drivers.retain(|(_, driver)| {
            let reaped = matches!(driver.state, State::Reaped);
            if reaped && driver.counted {
                *presented = driver.presented;
            }
            !reaped
        });
        let gone = if self.started {
            self.drivers.is_empty()
        } else {
            // A Quit before the first window.
            self.process.termination.draining()
        };
        if gone {
            return ControlFlow::Break(());
        }
        ControlFlow::Continue(())
    }
}

/// Handle one event with `f`. A panic in it releases every window before it leaves the handler:
/// winit then ends the loop, and cannot close a window after that.
pub(in crate::macos) fn release_on_panic<T>(
    windows: &mut Windows,
    f: impl FnOnce(&mut Windows) -> T,
) -> T {
    after_panic(windows, |windows| windows.drivers.clear(), f)
}

fn after_panic<S, T>(
    state: &mut S,
    release: impl FnOnce(&mut S),
    f: impl FnOnce(&mut S) -> T,
) -> T {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(state))) {
        Ok(value) => value,
        Err(panic) => {
            release(state);
            std::panic::resume_unwind(panic)
        }
    }
}

/// The drivers, by index, that an event for `id` goes to, given each driver's id and whether
/// it still has its native window. Once a window is released `AppKit` may give its address,
/// and so its `WindowId`, to a new window while the old driver still reaps: a window event
/// goes only to the driver with the native window, and a wake to every driver with the id,
/// each of which takes only its own bridge's reports.
fn recipients(
    windows: impl Iterator<Item = (WindowId, bool)>,
    id: WindowId,
    ready: bool,
) -> Vec<usize> {
    let mut found = windows
        .enumerate()
        .filter(|(_, (window, live))| *window == id && (ready || *live))
        .map(|(index, _)| index);
    if ready {
        found.collect()
    } else {
        found.next().into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The handler's state is released before the panic leaves it.
    #[test]
    fn a_panic_releases_the_windows_before_it_leaves_the_handler() {
        let mut state = vec![1, 2];
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            after_panic(&mut state, Vec::clear, |_| panic!("a handler panicked"));
        }));
        assert!(caught.is_err());
        assert_eq!(state, [0; 0]);
    }

    /// The reaping driver of a released window and a new window at the same address.
    #[test]
    fn a_reused_window_id_routes_events_to_the_live_window_and_wakes_to_both() {
        let (old, reused, other) = (WindowId::from(7), WindowId::from(7), WindowId::from(9));
        let drivers = [(old, false), (other, true), (reused, true)];
        assert_eq!(recipients(drivers.into_iter(), reused, false), [2]);
        assert_eq!(recipients(drivers.into_iter(), reused, true), [0, 2]);
        assert_eq!(recipients(drivers.into_iter(), other, false), [1]);
        assert_eq!(
            recipients([(old, false)].into_iter(), old, false),
            [0_usize; 0]
        );
    }
}
