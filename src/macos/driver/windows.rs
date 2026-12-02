//! The process's windows: each event goes to its window, Quit to all of them, and the loop
//! ends after the last window is gone.

use std::{ops::ControlFlow, path::PathBuf};

use sumie_macos::{
    Bridges, Event, Platform, WindowContext, WindowId,
    termination::{Quit, Termination},
};

use super::{Driver, Process, SIZE, Start, State, login};
use crate::{Error, Result, capture, login::Environment};

/// The process's windows in the order they opened.
pub(in crate::macos) struct Windows {
    environment: Environment,
    pub(in crate::macos) drivers: Vec<(WindowId, Driver)>,
    process: Process,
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
        let mut driver = Driver::open(bridges.spawn(id)?, platform, start)?;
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
            return Err(first);
        }
        tracing::error!(%error, "draining after a fatal error");
        self.failure = Some(error);
        self.drain(context, Quit::Ordinary)
            .or_else(|error| self.fail(context, error))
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
                self.broadcast(context, || Event::Quit(Quit::Ordinary))?;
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
        Ok(self.finish())
    }

    /// Run every window's turn, then open the windows they asked for.
    fn turn(&mut self, context: &WindowContext, bridges: &Bridges) -> Result<()> {
        self.broadcast(context, || Event::AboutToWait)?;
        let mut requested = Vec::new();
        for (id, driver) in &mut self.drivers {
            if let State::Open(open) = &mut driver.state {
                if open.window.take_menu_shown() {
                    self.menu = Some(*id);
                }
                requested.extend(open.window.take_new_window());
            }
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
        let Some((_, driver)) = self.drivers.iter_mut().find(|(window, _)| *window == id) else {
            return Ok(());
        };
        if let Event::Ready = event
            && !driver.bridge.readiness().accept_wake()
        {
            return Ok(());
        }
        driver.step(context, event, &mut self.process)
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
