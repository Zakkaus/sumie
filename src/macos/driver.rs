//! Drives the terminal sessions in their `AppKit` windows, all in this one process: one Dock
//! tile, one menu bar and one Cmd+Tab entry. Callbacks queue native events; winit's
//! `about_to_wait`, which fires before the run loop sleeps in every mode (live resize, menu
//! tracking, modal panels), runs one turn per window: the batch (ready PTYs, effects,
//! retirement), then a frame at a free slot.
//!
//! Every pane starts the login shell that `macos::login::prepare` resolved once, before the
//! first window opened.
//!
//! Each window has its own readiness bridge, so pane ids and the session's keys never meet
//! another window's. Its settings come from its own configuration child (`macos::reload`).
//! The session starts from its first result, under the banner if that is a diagnostic, or
//! from the defaults under a loading banner if none arrived by [`FIRST_RESULT`]; later
//! results apply through `App::apply_config`. Closing a window stops its child, and the
//! window is gone once that child and every closing pane child are reaped.
//!
//! Close, Quit and a fatal error all drain the same way: retire every pane (SIGHUP), stop the
//! configuration child, take the window off screen, release the GPU, then reap. A close drains
//! its own window; Quit and a fatal error drain every window, Quit after one confirmation for
//! the whole process while programs run. The process drains once no window stays open; its stages go to `sumie_macos::termination`, whose clock starts then. A system
//! quit ends the reaping at its reply deadline, and a fatal error ends the loop with that error
//! once drained. The loop ends after the last window is gone.

use std::{
    cell::Cell,
    ops::ControlFlow,
    rc::Rc,
    time::{Duration, Instant},
};

use sumie_config::{Config, Language};
use sumie_locale::Locale;
use sumie_macos::{
    Event, Platform, WindowContext,
    readiness::{Bridge, Interest, Key, Readiness},
    termination::{Stage, Termination},
};

mod windows;
pub(super) use windows::{Windows, release_on_panic};

use super::{
    login,
    pasteboard::Pasteboard,
    reload::{self, Reload},
    sources::{Timers, Watches},
    surface,
    window::{MacWindow, Shared},
};
use crate::{
    Result,
    app::{App, Session, Wake},
    capture,
    frame_window::FrameWindow as _,
    gpu::Gpu,
    login::Environment,
};

/// The session's own deadlines: retries, closing children, search.
const DEADLINE: Key = Key::new(u64::MAX - 1, Interest::Timer);
/// How long the window stays blank for the configuration child's first result. A normal start
/// presents its settings 80-100 ms after the window opens (debug build), so it never flashes
/// the defaults; a FIFO or stalled include never answers, and half a second of blank window is
/// still short of looking hung.
const FIRST_RESULT: Duration = Duration::from_millis(500);
/// A window's first size in points.
const SIZE: [u32; 2] = [800, 500];
/// How long teardown waits for submitted GPU work before dropping the surface anyway. The
/// window is already off screen; the wait blocks the main thread.
const DRAIN: Duration = Duration::from_millis(100);

pub(super) enum State {
    Open(Box<Open>),
    /// `orderOut:` is queued; the GPU and the window drop once it ran.
    Hiding(Box<Open>, Rc<Cell<bool>>),
    /// The window is gone; the configuration child and closing pane children keep their exit
    /// watches until they are reaped.
    Reaping(Box<Reaping>),
    /// Every child is reaped or given up.
    Reaped,
}

/// Fields drop in order: the GPU (renderer, then surface) before the window owner, also when
/// Quit ends the loop with the window open.
pub(super) struct Open {
    /// Built from the configuration child's first result or at `first_by`; nothing presents
    /// before it.
    pub(super) app: Option<App>,
    first_by: Instant,
    pub(super) window: MacWindow,
    reload: Reload,
    animation: Wake<Timers>,
}

pub(super) struct Reaping {
    session: Option<Session>,
    reload: Reload,
    pasteboard: Pasteboard,
    watches: Watches,
}

/// One window, from open until its children are reaped.
pub(super) struct Driver {
    /// Taken when the session starts.
    start: Option<Start>,
    pub(super) state: State,
    presented: u64,
    /// Whether the command line's frame limit applies to this window.
    counted: bool,
    /// The language the menus are titled in.
    menu_language: Option<Language>,
    bridge: Bridge,
}

/// What every window shares: the drain of the process.
struct Process {
    /// Entered once no window stays open, or at a system quit or a fatal error.
    termination: Termination,
    /// Windows that have not started hiding.
    open: usize,
    /// The GPUs of windows released while a system quit waits for its reply.
    parked: Vec<Gpu>,
}

/// What a session starts with besides its first settings.
pub(super) struct Start {
    capture: capture::Options,
    environment: Environment,
}

/// Run the terminal driver until its last window closes and every child is reaped.
pub(super) fn run(capture: capture::Options) -> Result<()> {
    let frames = capture.frames;
    let mut windows = Windows::new(true)?;
    let mut first = Some(capture);
    sumie_macos::run(|context, bridges, target, event| {
        release_on_panic(&mut windows, |windows| {
            if let (None, Event::Resumed) = (target, &event)
                && let Some(capture) = first.take()
            {
                windows.open(bridges, Platform::create(context, "sumie", SIZE)?, capture)?;
                return Ok(ControlFlow::Continue(()));
            }
            windows.handle(context, bridges, target, event)
        })
    })?;
    if let Some(count) = frames {
        let presented = windows.presented;
        if presented != count {
            return Err(format!("window closed after {presented} of {count} presentations").into());
        }
    }
    Ok(())
}

impl Driver {
    /// Show the window and start the configuration child; the session waits for its result
    /// until [`FIRST_RESULT`]. Nothing can fail after the child starts.
    fn open(bridge: Bridge, platform: Platform, start: Start, shared: &Shared) -> Result<Self> {
        let readiness = bridge.readiness();
        let mut window = MacWindow::new(platform, readiness.clone(), shared)?;
        tracing::debug!(refresh = ?window.refresh(), "paced the frame slot to the screen");
        let animation = Wake::new(window.watches.animation_timer());
        let first_by = Instant::now() + FIRST_RESULT;
        wake_at(readiness, Some(first_by))?;
        let reload = Reload::spawn(reload::command()?, &mut window.watches)?;
        Ok(Self {
            counted: start.capture.frames.is_some(),
            start: Some(start),
            state: State::Open(Box::new(Open {
                app: None,
                first_by,
                window,
                reload,
                animation,
            })),
            presented: 0,
            menu_language: None,
            bridge,
        })
    }

    /// The session while the window is open.
    #[cfg(feature = "macos-ci")]
    pub(super) fn app(&self) -> Option<&App> {
        match &self.state {
            State::Open(open) => open.app.as_ref(),
            _ => None,
        }
    }

    /// Whether the native window is still alive: its id is not free for another window.
    pub(super) const fn has_window(&self) -> bool {
        matches!(self.state, State::Open(_) | State::Hiding(..))
    }

    /// Enter draining from whatever stage the window is in.
    fn drain(&mut self, context: &WindowContext, process: &mut Process) -> Result<()> {
        match &self.state {
            State::Open(_) => self.hide(context, process),
            State::Hiding(..) | State::Reaped => Ok(()),
            State::Reaping(_) => self.reap(process),
        }
    }

    fn step(&mut self, context: &WindowContext, event: Event, process: &mut Process) -> Result<()> {
        match (&mut self.state, event) {
            (_, Event::Quit(_)) => return self.drain(context, process),
            (State::Open(open), Event::AboutToWait) => {
                let closed = open.turn(self.bridge.readiness(), &mut self.start)?;
                if let Some(app) = &open.app {
                    retitle_menu(
                        context,
                        &mut self.menu_language,
                        app.language(),
                        &mut open.window,
                    );
                }
                if closed {
                    self.hide(context, process)?;
                }
            }
            (State::Open(open) | State::Hiding(open, _), Event::Ready) => {
                open.window.watches.dispatch()?;
            }
            // Without a session the queued close would wait for the first settings.
            (State::Open(open), Event::CloseRequested) if open.app.is_none() => {
                self.hide(context, process)?;
            }
            (State::Open(open), event) => open.window.queue(event),
            (State::Hiding(_, hidden), Event::AboutToWait) if hidden.get() => {
                return self.drop_window(process);
            }
            (State::Reaping(..), Event::Ready | Event::AboutToWait) => return self.reap(process),
            _ => (),
        }
        Ok(())
    }

    /// Retire every pane and stop the configuration child, then take the window off screen
    /// outside the handler. The process drains once no window stays open
    /// ([`Windows`] begins it after the turn).
    fn hide(&mut self, context: &WindowContext, process: &mut Process) -> Result<()> {
        process.open -= 1;
        let State::Open(mut open) = std::mem::replace(&mut self.state, State::Reaped) else {
            unreachable!("only an open window hides");
        };
        let close = match &mut open.app {
            Some(app) => app.close_all(&mut open.window),
            None => Ok(()),
        };
        let stop = open
            .reload
            .close(&mut open.window.watches)
            .and(open.window.close_pasteboard());
        let hidden = Rc::new(Cell::new(false));
        let done = Rc::clone(&hidden);
        open.window
            .platform()
            .order_out(context, move || done.set(true));
        self.state = State::Hiding(open, hidden);
        process.termination.stage(Stage::Hiding, 1);
        close.and(stop)
    }

    /// After `orderOut:`: wait for an empty GPU queue, then drop the renderer and the surface,
    /// then the window owner. Closing children stay watched.
    fn drop_window(&mut self, process: &mut Process) -> Result<()> {
        let State::Hiding(open, _) = std::mem::replace(&mut self.state, State::Reaped) else {
            unreachable!("only a hidden window drops");
        };
        let Open {
            app,
            window,
            reload,
            ..
        } = *open;
        process.termination.stage(Stage::Releasing, 1);
        let (session, gpu) = app.map(App::into_parts).unzip();
        if let Some(gpu) = gpu {
            self.presented = gpu.present_count();
            if let Some(gpu) = park(gpu, process.termination.reply_by(), &mut process.parked)
                && !gpu.wait_idle(DRAIN)
            {
                tracing::warn!("GPU work was still pending when the surface dropped");
            }
        }
        let (watches, pasteboard) = window.into_parts();
        self.state = State::Reaping(Box::new(Reaping {
            session: session.flatten(),
            reload,
            pasteboard,
            watches,
        }));
        self.reap(process)
    }

    fn reap(&mut self, process: &mut Process) -> Result<()> {
        let State::Reaping(reaping) = &mut self.state else {
            unreachable!("only a closed window reaps");
        };
        let Reaping {
            session,
            reload,
            pasteboard,
            watches,
        } = &mut **reaping;
        watches.dispatch()?;
        // Results that arrive after the close no longer apply.
        reload.service(watches)?;
        pasteboard.service(watches)?;
        let now = Instant::now();
        let reply_by = process.termination.reply_by();
        // The configuration child's exit watch and kill timer report through `Event::Ready`.
        let mut open = usize::from(!reload.reaped()) + pasteboard.children();
        let mut deadline = reply_by;
        if let Some(session) = session {
            session.service_closing(now, watches)?;
            open += session.closing_count();
            deadline = deadline.into_iter().chain(session.closing_deadline()).min();
        }
        if open == 0 || reply_by.is_some_and(|at| at <= now) {
            if open > 0 {
                tracing::warn!(
                    open,
                    "replying to the system quit; launchd inherits the rest"
                );
            }
            process.termination.stage(Stage::Exiting, open);
            self.state = State::Reaped;
            return Ok(());
        }
        process.termination.stage(Stage::Reaping, open);
        wake_at(self.bridge.readiness(), deadline)
    }
}

impl Open {
    /// Take the configuration child's results, then one batch, then a frame. Returns whether
    /// the window closes.
    pub(super) fn turn(
        &mut self,
        readiness: &Readiness,
        pending: &mut Option<Start>,
    ) -> Result<bool> {
        let Self {
            app,
            first_by,
            window,
            reload,
            animation,
        } = self;
        let mut results = reload.service(&mut window.watches)?.into_iter();
        let app = if let Some(app) = app {
            app
        } else {
            let first = match results.next() {
                Some(first) => first,
                None if Instant::now() >= *first_by => Err(still_loading()),
                None => return Ok(false),
            };
            let pending = pending.take().ok_or("the session started twice")?;
            app.insert(start(window, pending, first)?)
        };
        window.service_pasteboard()?;
        let closed = app.service_batch(window, |app, window| {
            window.deliver_events(|event, window| app.handle_event(event, window))
        })?;
        if closed {
            return Ok(true);
        }
        for next in results {
            app.apply_config(next, window)?;
        }
        if app.frame(window, animation)? {
            return Ok(true);
        }
        let reveal = window.reveal();
        let deadline = app.wake_deadline(window.frame_slot_available());
        wake_at(readiness, deadline.into_iter().chain(reveal).min())?;
        Ok(false)
    }
}

/// Build the GPU and the app from the first settings result: a diagnostic starts from the
/// defaults under the banner.
fn start(
    window: &MacWindow,
    Start {
        capture,
        environment,
    }: Start,
    first: Result<Config, String>,
) -> Result<App> {
    let (config, banner) = match first {
        Ok(config) => (config, None),
        Err(message) => (Config::default(), Some(message)),
    };
    let gpu = surface::create_gpu(
        window.platform(),
        capture.reads_back(),
        config.minimum_contrast(),
    )?;
    Ok(App::new(gpu, capture, config, banner, environment))
}

/// Title the New Window menu items, the Window menu and the context menu in the settings'
/// language once the session starts and whenever the language changes; the New Window items
/// and the Window menu appear with the first title.
fn retitle_menu(
    context: &WindowContext,
    current: &mut Option<Language>,
    language: Language,
    window: &mut MacWindow,
) {
    if *current != Some(language) {
        *current = Some(language);
        let locale = Locale::from_language(language);
        sumie_macos::set_new_window_title(context, locale.text("menu.new-window"));
        sumie_macos::set_window_menu_title(locale.text("menu.window"));
        window.menu_locale = locale;
    }
}

/// The banner while the first result is late; the result replaces it when it arrives.
fn still_loading() -> String {
    Locale::from_language(Language::default())
        .text("banner.loading")
        .to_owned()
}

/// Keep a released window's GPU in `parked` while a system quit waits for its reply, which is
/// due `reply_by`; otherwise return it to drop. Dropping its queue waits for the GPU with no
/// timeout, and the process exits after the reply anyway.
fn park<T>(gpu: T, reply_by: Option<Instant>, parked: &mut Vec<T>) -> Option<T> {
    if reply_by.is_none() {
        return Some(gpu);
    }
    parked.push(gpu);
    None
}

/// Wake the loop at the session's next deadline, replacing the previous one.
fn wake_at(readiness: &Readiness, at: Option<Instant>) -> Result<()> {
    match at {
        Some(at) => readiness.set_deadline(DEADLINE, at)?,
        None => readiness.remove(DEADLINE),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, collections::BTreeMap, time::Instant};

    use sumie_macos::termination::SYSTEM_KILL;
    use sumie_pty::{Command, Size, SpawnOptions};

    use super::park;

    /// A GPU released while a system quit owes its reply stays alive past the reply: its drop
    /// would wait on the GPU queue with no timeout.
    #[test]
    fn a_system_quit_replies_before_a_released_gpu_drops() {
        struct Gpu<'a>(&'a Cell<u32>);
        impl Drop for Gpu<'_> {
            fn drop(&mut self) {
                self.0.set(self.0.get() + 1);
            }
        }
        let dropped = Cell::new(0);
        let mut parked = Vec::new();
        drop(park(Gpu(&dropped), Some(Instant::now()), &mut parked));
        assert_eq!((dropped.get(), parked.len()), (0, 1));
        drop(park(Gpu(&dropped), None, &mut parked));
        assert_eq!(dropped.get(), 1);
    }

    /// A system quit kills closing children by `SYSTEM_KILL`; panes rely on the PTY's grace
    /// period never being longer, since nothing shortens it.
    #[test]
    fn the_pane_grace_period_ends_by_the_system_kill() {
        let env = BTreeMap::new();
        let size = Size {
            cols: 80,
            rows: 24,
            width_px: 0,
            height_px: 0,
        };
        let options = SpawnOptions::new(Command::LoginShell, &env, size);
        assert!(options.close_grace <= SYSTEM_KILL);
    }
}
