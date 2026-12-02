#![forbid(unsafe_code)]
#![cfg(target_os = "macos")]

//! Owns macOS windows, input, input methods, and clipboard access. Does not
//! match shortcuts, make business decisions, or block the main loop on reads
//! from the clipboard.

use std::{collections::HashMap, error::Error, io, ops::ControlFlow};

use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{EventLoop, EventLoopProxy},
    platform::macos::{ActiveEventLoopExtMacOS as _, QuitReason},
};

pub use winit::{event_loop::ActiveEventLoop as WindowContext, window::WindowId};

use objc2::{MainThreadMarker, MainThreadOnly as _};
use objc2_app_kit::{NSApplication, NSMenu, NSMenuItem};
use objc2_foundation::NSString;

pub use keyboard::{Key, Symbol};
use readiness::Bridge;
#[cfg(doc)]
use readiness::Readiness;
use termination::Quit;
pub use window::{Platform, Pointer, PointerPhase, Scroll, double_click_interval};

pub mod exit;
pub mod ime;
mod keyboard;
pub mod pasteboard;
pub mod readiness;
#[cfg(feature = "macos-ci")]
pub mod runner;
pub mod termination;
mod window;

pub enum Event {
    Resumed,
    /// The backing size or scale factor changed; read both from the window.
    Resized,
    Focused(bool),
    Occluded(bool),
    /// The window moved, possibly onto another screen.
    Moved,
    RedrawRequested,
    CloseRequested,
    /// The run loop is about to sleep, in any mode: the end of one batch of events.
    AboutToWait,
    /// The window's readiness bridge woke: check [`Readiness::accept_wake`], then take its
    /// reports with [`Readiness::take`].
    Ready,
    /// `AppKit` asked to quit. Ordinary requests may await confirmation; a system request
    /// requires a reply after draining and can upgrade a pending ordinary Quit.
    Quit(Quit),
    /// The user chose New Window from the application menu or the Dock menu.
    NewWindow,
    /// The user chose the item with this tag in a context menu the window showed.
    ContextMenuItem(usize),
    Key(Key),
    /// The keyboard modifiers changed; winit reports empty modifiers when the window loses
    /// focus with any held.
    ModifiersChanged(sumie_core::KeyModifiers),
    PointerEntered(Pointer),
    Pointer(Pointer),
    /// An input-method event; the window decides which composition owns it.
    Ime(ime::Ime),
    #[cfg(feature = "macos-ci")]
    RunnerCommand(runner::Command),
}

type Result<T, E = Box<dyn Error>> = std::result::Result<T, E>;

/// Dispatch on the main thread, with the window an event belongs to; application events have
/// none. Return `Break` from the callback to exit: through `AppKit` once an [`Event::Quit`]
/// arrived, so the intercepted Quit proceeds, else by ending the loop.
///
/// An error ends the loop without `terminate:`, and `run` returns it, unless a system quit
/// waits for its reply: then the error is logged and the reply lets the process exit, since
/// log out, restart and shut down are never refused.
///
/// # Errors
/// Propagates window creation, event loop, bridge and application errors.
pub fn run(callback: impl Callback) -> Result<()> {
    let event_loop = EventLoop::<Wake>::with_user_event().build()?;
    let proxy = event_loop.create_proxy();
    let bridges = Bridges::new(proxy.clone(), Wake::Ready);
    let mut handler = Handler::new(callback, bridges, hooks(proxy));
    event_loop.run_app(&mut handler)?;
    handler.result
}

#[derive(Clone)]
enum Wake {
    Ready(WindowId),
    Quit(Quit),
    NewWindow,
    ContextMenu(WindowId, usize),
}

/// The application callback: each window's registrations go through the [`Readiness`] of a
/// bridge from [`Bridges`].
pub trait Callback:
    FnMut(&WindowContext, &Bridges, Option<WindowId>, Event) -> Result<ControlFlow<()>>
{
}

impl<F: FnMut(&WindowContext, &Bridges, Option<WindowId>, Event) -> Result<ControlFlow<()>>>
    Callback for F
{
}

/// Starts a window's readiness bridge; its wakes arrive as that window's [`Event::Ready`].
pub struct Bridges(Box<dyn Fn(WindowId) -> io::Result<Bridge>>);

impl Bridges {
    fn new<T: Clone + Send + 'static>(proxy: EventLoopProxy<T>, ready: fn(WindowId) -> T) -> Self {
        Self(Box::new(move |window| {
            Bridge::spawn(waker(proxy.clone(), ready(window)))
        }))
    }

    /// Start the bridge for `window`. Keep it until the window's last child is reaped.
    ///
    /// # Errors
    /// Returns kqueue and thread creation errors.
    pub fn spawn(&self, window: WindowId) -> io::Result<Bridge> {
        (self.0)(window)
    }
}

/// The bridge's wake: one proxy event, whose run-loop source winit adds in common modes.
fn waker<T: Clone + Send + 'static>(proxy: EventLoopProxy<T>, event: T) -> impl Fn() + Send {
    move || {
        let _ = proxy.send_event(event.clone());
    }
}

/// Installs the Quit hook once the loop runs; requests arrive as the loop's own user event.
type Intercept = Box<dyn FnOnce(&WindowContext)>;

/// The Quit hook and the requests of the New Window and context menu items. Windows stay
/// separate: `AppKit` would otherwise merge a new one into the key window's tabs.
fn hooks(proxy: EventLoopProxy<Wake>) -> Intercept {
    let quit = intercept(proxy.clone(), Wake::Quit);
    Box::new(move |context| {
        context.set_allows_automatic_window_tabbing(false);
        context.intercept_context_menu(proxy.clone(), Wake::ContextMenu);
        context.intercept_new_window(proxy, || Wake::NewWindow);
        quit(context);
    })
}

/// Show the application and Dock menus' New Window item with `title`, or retitle it. Choosing
/// it delivers [`Event::NewWindow`]; the item has no key equivalent, so Cmd+N stays a key event.
pub fn set_new_window_title(context: &WindowContext, title: &str) {
    context.set_new_window_title(title);
}

/// Title the Window menu, adding it to the menu bar first if needed. `AppKit` lists every
/// window in it.
pub fn set_window_menu_title(title: &str) {
    let Some(main_thread) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(main_thread);
    let title = NSString::from_str(title);
    if let Some(menu) = app.windowsMenu() {
        menu.setTitle(&title);
        return;
    }
    let Some(bar) = app.mainMenu() else {
        return;
    };
    let menu = NSMenu::initWithTitle(NSMenu::alloc(main_thread), &title);
    let item = NSMenuItem::new(main_thread);
    item.setSubmenu(Some(&menu));
    bar.addItem(&item);
    app.setWindowsMenu(Some(&menu));
}

fn intercept<T: 'static>(proxy: EventLoopProxy<T>, event: fn(Quit) -> T) -> Intercept {
    Box::new(move |context| {
        context.intercept_quit(proxy, move |reason: QuitReason| event(reason.into()));
    })
}

struct Handler<F> {
    callback: F,
    bridges: Bridges,
    result: Result<()>,
    inputs: HashMap<WindowId, window::Input>,
    intercept: Option<Intercept>,
    /// The strongest Quit winit holds until `finish_quit`.
    quit: Option<Quit>,
    /// The callback ended the loop; later events are not delivered.
    done: bool,
}

impl<F: Callback> Handler<F> {
    fn new(callback: F, bridges: Bridges, intercept: Intercept) -> Self {
        Self {
            callback,
            bridges,
            result: Ok(()),
            inputs: HashMap::new(),
            intercept: Some(intercept),
            quit: None,
            done: false,
        }
    }

    fn emit(&mut self, context: &WindowContext, window: Option<WindowId>, event: Event) {
        if context.exiting() || self.done {
            return;
        }
        match (self.callback)(context, &self.bridges, window, event) {
            Ok(ControlFlow::Continue(())) => (),
            Ok(ControlFlow::Break(())) => self.finish(context),
            Err(error) if self.quit == Some(Quit::System) => {
                tracing::error!(%error, "replying to the system quit after a fatal error");
                self.finish(context);
            }
            Err(error) => {
                self.result = Err(error);
                self.done = true;
                context.exit();
            }
        }
    }

    fn finish(&mut self, context: &WindowContext) {
        self.done = true;
        match self.quit {
            Some(quit) => {
                tracing::info!(reason = ?quit, "drained; letting AppKit quit");
                context.finish_quit();
            }
            None => context.exit(),
        }
    }

    fn resume(&mut self, context: &WindowContext) {
        if let Some(intercept) = self.intercept.take() {
            intercept(context);
        }
        self.emit(context, None, Event::Resumed);
    }

    fn quit(&mut self, context: &WindowContext, quit: Quit) {
        self.quit = self.quit.max(Some(quit));
        self.emit(context, None, Event::Quit(quit));
    }

    fn route(&mut self, context: &WindowContext, id: WindowId, event: WindowEvent) {
        if matches!(event, WindowEvent::Destroyed) {
            self.inputs.remove(&id);
            return;
        }
        if let Some(event) = self.inputs.entry(id).or_default().convert(event) {
            self.emit(context, Some(id), event);
        }
    }
}

impl<F: Callback> ApplicationHandler<Wake> for Handler<F> {
    fn resumed(&mut self, context: &WindowContext) {
        self.resume(context);
    }

    fn user_event(&mut self, context: &WindowContext, wake: Wake) {
        match wake {
            Wake::Ready(window) => self.emit(context, Some(window), Event::Ready),
            Wake::Quit(quit) => self.quit(context, quit),
            Wake::NewWindow => self.emit(context, None, Event::NewWindow),
            Wake::ContextMenu(window, tag) => {
                self.emit(context, Some(window), Event::ContextMenuItem(tag));
            }
        }
    }

    fn window_event(&mut self, context: &WindowContext, id: WindowId, event: WindowEvent) {
        self.route(context, id, event);
    }

    fn about_to_wait(&mut self, context: &WindowContext) {
        self.emit(context, None, Event::AboutToWait);
    }
}

/// The user's language and region from the system settings as a locale name such as `en_US`,
/// or `None` when the settings name no region. The identifier may carry a script and keywords,
/// as in `zh-Hant_TW@rg=twzzzz`; both are dropped.
#[must_use]
pub fn system_locale() -> Option<String> {
    let identifier = objc2_foundation::NSLocale::currentLocale()
        .localeIdentifier()
        .to_string();
    let (language, region) = identifier.split('@').next()?.split_once('_')?;
    let language = language.split('-').next()?;
    let region = region.split('_').next()?;
    (!language.is_empty() && !region.is_empty()).then(|| format!("{language}_{region}"))
}
