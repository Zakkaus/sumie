//! The process's windows: each event goes to its window, Quit to all of them, and the loop
//! ends after the last window is gone.

use std::{ops::ControlFlow, path::PathBuf, time::Instant};

use sumie_macos::{
    Bridges, Event, Platform, WindowContext, WindowId,
    readiness::Readiness,
    termination::{Quit, Termination},
};

use super::{Driver, Open, Process, SIZE, Start, State, login, wake_at};
use crate::{
    Error, Result,
    app::App,
    capture,
    login::Environment,
    macos::window::{ProcessRequest, Shared},
};

/// The process's windows in the order they opened.
pub(in crate::macos) struct Windows {
    environment: Environment,
    pub(in crate::macos) drivers: Vec<(WindowId, Driver)>,
    process: Process,
    /// The pasteboard queue of every window.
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
    /// An ordinary Quit decided at the next turn, after the PTY output already read: a
    /// program that just started counts.
    quit: bool,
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
                parked: Vec::new(),
            },
            shared: Shared::default(),
            failure: None,
            ime,
            started: false,
            focused: None,
            quit: false,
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

    /// The open window `id` once its session started, and its readiness.
    fn session(&mut self, id: WindowId) -> Option<(&mut Open, &Readiness)> {
        self.drivers
            .iter_mut()
            .find_map(|(window, driver)| match &mut driver.state {
                State::Open(open) if *window == id && open.app.is_some() => {
                    Some((&mut **open, driver.bridge.readiness()))
                }
                _ => None,
            })
    }

    /// The windows whose native window is still alive.
    #[cfg(feature = "macos-ci")]
    pub(in crate::macos) fn live(&self) -> usize {
        let live = self
            .drivers
            .iter()
            .filter(|(_, driver)| driver.has_window());
        live.count()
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
    /// confirmation asks first, brought forward; cancelling it closes nothing, and `y` drains
    /// every window at the next turn.
    fn quit(&mut self, context: &WindowContext) -> Result<ControlFlow<()>> {
        let mut confirm = false;
        let mut sessions = Vec::new();
        for (id, driver) in &self.drivers {
            if let State::Open(open) = &driver.state
                && let Some(app) = &open.app
            {
                confirm |= app.quit_needs_confirmation()?;
                sessions.push((*id, app.asks_quit()));
            }
        }
        if !confirm {
            return self.drain(context, Quit::Ordinary);
        }
        let target = quit_target(&sessions, self.focused);
        if let Some((open, readiness)) = target.and_then(|id| self.session(id)) {
            open.window.platform().raise();
            if let Some(app) = &mut open.app
                && !app.asks_quit()
            {
                ask_quit(app, readiness)?;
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
            (None, Event::Quit(Quit::Ordinary)) if !self.drivers.is_empty() => self.quit = true,
            (None, Event::Quit(quit)) => return self.drain(context, quit),
            (None, Event::AboutToWait) => self.turn(context, bridges)?,
            (None, Event::NewWindow) => {
                // The focused open window, else the newest.
                let focused = self.focused;
                let open = self.drivers.iter_mut().rev();
                let open = open.filter(|(_, driver)| matches!(driver.state, State::Open(_)));
                if let Some((_, driver)) = open.min_by_key(|(id, _)| Some(*id) != focused) {
                    driver.step(context, Event::NewWindow, &mut self.process)?;
                }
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

    /// Run every window's turn, then decide a Quit and open the windows they asked for, also
    /// those of a window that closed in the turn, unless the process drains; a confirmed Quit
    /// drains every window.
    fn turn(&mut self, context: &WindowContext, bridges: &Bridges) -> Result<()> {
        self.broadcast(context, || Event::AboutToWait)?;
        let mut requested = Vec::new();
        let mut quit = false;
        for (_, driver) in &mut self.drivers {
            let (State::Open(open) | State::Hiding(open, _)) = &mut driver.state else {
                continue;
            };
            for request in open.window.take_process_requests() {
                match request {
                    ProcessRequest::NewWindow(cwd) => requested.push(cwd),
                    ProcessRequest::Quit => quit = true,
                }
            }
            // After every window's batch: requests start in input order.
            open.window.start_pasteboard();
        }
        // The step ends with `finish`.
        if quit {
            let _ = self.drain(context, Quit::Ordinary)?;
        } else if std::mem::take(&mut self.quit) {
            let _ = self.quit(context)?;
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

    /// Deliver a window's event. Once a window is released `AppKit` may give its address, and
    /// so its `WindowId`, to a new window while the old driver still reaps: a window event goes
    /// to the driver with the native window, and a wake to every driver with the id while its
    /// own bridge has reports.
    fn deliver(&mut self, context: &WindowContext, id: WindowId, event: Event) -> Result<()> {
        let mut drivers = self.drivers.iter_mut().filter(|(window, _)| *window == id);
        if !matches!(event, Event::Ready) {
            return match drivers.find(|(_, driver)| driver.has_window()) {
                Some((_, driver)) => driver.step(context, event, &mut self.process),
                None => Ok(()),
            };
        }
        let mut result = Ok(());
        for (_, driver) in drivers {
            if driver.bridge.readiness().accept_wake() {
                result = result.and(driver.step(context, Event::Ready, &mut self.process));
            }
        }
        result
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

/// Where Quit asks, given the open sessions in the order they opened and whether each asks
/// already: the window that asks, so a repeated Quit brings that confirmation back instead of a
/// second one, else the focused window, else the newest.
fn quit_target(sessions: &[(WindowId, bool)], focused: Option<WindowId>) -> Option<WindowId> {
    let asking = sessions.iter().find(|(_, asks)| *asks);
    let focused = sessions.iter().find(|(id, _)| Some(*id) == focused);
    asking.or(focused).or(sessions.last()).map(|(id, _)| *id)
}

/// Ask whether to quit in a window whose turn already drew and set its wake: wake it now, so
/// the confirmation shows without waiting for input or output.
fn ask_quit<G>(app: &mut App<G>, readiness: &Readiness) -> Result<()> {
    app.ask_quit();
    wake_at(readiness, Some(Instant::now()))
}

/// Handle one event with `f`. A panic in it releases every window before it leaves the handler:
/// winit then ends the loop, and cannot close a window after that. A check build reports the
/// windows left and exits 101 there, since a panic cannot unwind out of every `AppKit` callback
/// and the abort would leave a crash report on the desktop.
pub(in crate::macos) fn release_on_panic<T>(
    windows: &mut Windows,
    f: impl FnOnce(&mut Windows) -> T,
) -> T {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(windows))) {
        Ok(value) => value,
        Err(panic) => {
            windows.drivers.clear();
            #[cfg(feature = "macos-ci")]
            {
                drop(panic);
                println!("runner windows after the loop {}", windows.live());
                std::process::exit(101);
            }
            #[cfg(not(feature = "macos-ci"))]
            std::panic::resume_unwind(panic)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Quit asked in the first window; the second, focused, asks to Quit again.
    #[test]
    fn a_repeated_quit_brings_back_the_pending_confirmation() {
        let (first, second) = (WindowId::from(1), WindowId::from(2));
        assert_eq!(
            quit_target(&[(first, true), (second, false)], Some(second)),
            Some(first)
        );
        let neither = [(first, false), (second, false)];
        assert_eq!(quit_target(&neither, Some(first)), Some(first));
        assert_eq!(quit_target(&neither, None), Some(second));
    }

    /// Quit asks after the window's turn drew and set its wake; asking wakes it again at once.
    #[test]
    fn asking_to_quit_wakes_the_window() {
        let (sender, wakes) = std::sync::mpsc::channel();
        let bridge = sumie_macos::readiness::Bridge::spawn(move || {
            let _ = sender.send(());
        })
        .unwrap();
        let mut app = App::new(
            (),
            capture::Options::default(),
            sumie_config::Config::default(),
            None,
            Environment::new([]).unwrap(),
        );
        ask_quit(&mut app, bridge.readiness()).unwrap();
        assert!(
            wakes
                .recv_timeout(std::time::Duration::from_secs(1))
                .is_ok(),
            "the confirmation waits for the next event"
        );
    }
}
