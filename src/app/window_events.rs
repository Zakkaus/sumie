//! Apply window events and reloaded settings to the session, GPU and window.

use sumie_config::{Config, Language, TitlebarColor};
use sumie_core::KeyAction;
use sumie_locale::Locale;

use super::{App, PaneState, Session, tabs};
use crate::{
    Result,
    gpu::{self, Gpu},
    pane::set_cursor_defaults,
    platform::{Effects, Event, LogicalKey, WindowOps},
    reload,
    view::{self, View},
};

impl App {
    /// Apply a settings result. A diagnostic shows in the banner and keeps the active settings;
    /// any settings, even identical ones, replace the banner with the font substitution notice,
    /// or remove it.
    pub(crate) fn apply_config(
        &mut self,
        next: Result<Config, String>,
        window: &mut impl WindowOps,
    ) -> Result<()> {
        let next = match next {
            Ok(next) => next,
            Err(message) => {
                if show_error(&mut self.banner, message)
                    && let Some(session) = &mut self.session
                {
                    session.active_mut().frame_dirty = true;
                }
                return Ok(());
            }
        };
        let changes = self.config.changes(&next);
        let mut banner = None;
        if let Some(session) = &mut self.session {
            let mut resize_grid = changes.padding;
            if changes.font {
                match session.view.set_font(next.font.clone()) {
                    Ok(resized) => resize_grid |= resized,
                    Err(error) => {
                        let locale = Locale::from_language(self.config.language());
                        let message = reload::font_diagnostic(&error, &next, locale);
                        session.active_mut().frame_dirty |= show_error(&mut self.banner, message);
                        return Ok(());
                    }
                }
            }
            if changes.padding {
                session.view.set_padding(next.window.padding());
            }
            session.active_mut().frame_dirty |=
                session.view.set_padding_color(next.window.padding_color());
            if resize_grid {
                session.resize_grid()?;
            }
            for tab in session.all_panes_mut() {
                tab.pane.configure_mouse(&next);
                if changes.scrollback_limit {
                    tab.pane
                        .terminal
                        .set_scrollback_bytes(next.scrollback_limit())?;
                    tab.snapshot_dirty = true;
                    if let Some(bar) = &mut tab.search {
                        bar.output(&tab.pane.terminal)?;
                        tab.frame_dirty = true;
                    }
                }
                if changes.thumbnail_rows {
                    tab.pane
                        .terminal
                        .set_thumbnail_rows(next.images.thumbnail_rows());
                }
                if changes.terminal_colors {
                    tab.pane.recolor(&next.colors)?;
                    tab.snapshot_dirty = true;
                }
                if changes.cursor {
                    set_cursor_defaults(&mut tab.pane.terminal, next.cursor)?;
                    tab.snapshot_dirty = true;
                }
            }
            session.set_smooth_scroll(next.scroll.smooth());
            session.wheel_lines = next.scroll.wheel_lines();
            session.routing.set_bindings(&next.keybinds);
            if changes.selection_colors {
                session.view.set_selection_colors(&next.colors);
            }
            if changes.background {
                let redraw = set_background(&mut self.gpu, window, &mut session.view, &next);
                session.active_mut().frame_dirty |= redraw;
            }
            banner = reload::font_substitute(&session.view, &next);
            session.active_mut().frame_dirty |=
                changes.selection_colors || changes.minimum_contrast || self.banner != banner;
        }
        if changes.minimum_contrast {
            self.gpu.set_minimum_contrast(next.minimum_contrast());
        }
        self.banner = banner;
        self.config = next;
        Ok(())
    }

    /// Whether quitting would end programs in this window that confirm-close protects.
    #[cfg(target_os = "macos")]
    pub(crate) fn quit_needs_confirmation(&self) -> Result<bool> {
        match &self.session {
            Some(session) => session.closing_needs_confirmation(&self.config),
            None => Ok(false),
        }
    }

    /// Apply one window event. Returns whether the window closes.
    pub(crate) fn handle_event<W: WindowOps>(
        &mut self,
        event: Event,
        window: &mut W,
    ) -> Result<bool> {
        match event {
            Event::CloseRequested => {
                return self.session.as_mut().map_or(Ok(true), |session| {
                    session.request_window_close(&self.config)
                });
            }
            Event::Exposed => {
                if let Some(session) = &mut self.session {
                    session.active_mut().frame_dirty = true;
                }
            }
            Event::Configured {
                activated,
                suspended,
            } => {
                if !suspended && (self.suspended || activated && !self.focused) {
                    window.recover_frame_slot();
                }
                self.suspended = suspended;
                if suspended && let Some(session) = &mut self.session {
                    session.frame_retry = None;
                }
                if self.focused != activated {
                    self.focused = activated;
                    if let Some(session) = &mut self.session {
                        session.active_mut().frame_dirty = true;
                        if !activated {
                            session.link_pointer.clear_link();
                            session.view.set_tab_pointer(None);
                        }
                    }
                }
            }
            Event::Resized {
                device: (width, height),
                scale,
                logical,
            } => {
                let logical = logical.into();
                let device = [width, height];
                if let Some(session) = &mut self.session {
                    session.request_resize(scale, logical, device);
                } else {
                    self.start_session(scale, logical, device, window)?;
                }
            }
            Event::KeyboardFocus(focused) => {
                if let Some(session) = &mut self.session {
                    session.keyboard_focus(focused)?;
                }
            }
            Event::Presented { at, refresh } => {
                if let Some(session) = &mut self.session {
                    session.clock.presented(at, refresh);
                }
            }
            event @ Event::NewWindow => {
                if let (Some(session), Some(action)) = (&mut self.session, menu_action(&event)) {
                    session.apply(action, window, &self.config)?;
                }
            }
            event => return self.handle_input(event, window),
        }
        Ok(false)
    }

    fn handle_input(&mut self, event: Event, window: &mut impl WindowOps) -> Result<bool> {
        let Some(session) = &mut self.session else {
            return Ok(false);
        };
        if session.confirmation.is_none() && self.hint_drawn && self.banner.is_none() {
            let consumed = super::first_run::consume(&mut self.hint, &event);
            if self.hint.is_none() {
                self.hint_drawn = false;
                session.active_mut().frame_dirty = true;
            }
            if consumed {
                return Ok(false);
            }
        }
        let banner = self.banner.is_some() || self.hint.is_some();
        session.dispatch_input(event, window, banner, &self.config)
    }

    /// Start the session at the window's first size.
    fn start_session<W: WindowOps>(
        &mut self,
        scale: u32,
        logical: [u32; 2],
        device: [u32; 2],
        window: &mut W,
    ) -> Result<()> {
        let gpu = &mut self.gpu;
        let environment = self.environment.take().ok_or("the session started twice")?;
        let primary_selection = window.has_primary_selection();
        let mut session = Session::new(
            (scale, logical, device),
            self.capture.directory.as_deref(),
            window,
            tabs::PaneHost::new(
                environment,
                gpu.image_dimension_limit(),
                W::click_interval(),
                primary_selection,
            ),
            W::hostname()?,
            &self.config,
        )?;
        set_background(gpu, window, &mut session.view, &self.config);
        session.view.set_atlas_limit(gpu.image_dimension_limit());
        gpu.resize(device);
        if self.banner.is_none() {
            self.banner = reload::font_substitute(&session.view, &self.config);
        }
        self.hint = super::first_run::hint(self.config.language());
        self.session = Some(session);
        Ok(())
    }
}

/// The Quit confirmation touches only the session, not the GPU.
#[cfg(target_os = "macos")]
impl<G> App<G> {
    /// Ask whether to quit the application; `y` reaches [`WindowOps::quit`].
    pub(crate) fn ask_quit(&mut self) {
        if let Some(session) = &mut self.session {
            session.ask(Confirmation::Quit, self.config.language());
        }
    }

    /// Whether this window asks whether to quit.
    pub(crate) fn asks_quit(&self) -> bool {
        let session = self.session.as_ref();
        session.is_some_and(|session| matches!(session.confirmation, Some((Confirmation::Quit, _))))
    }
}

/// The session action a menu item requests. New Window takes the shortcut's path, so the
/// window starts in the focused pane's directory.
fn menu_action(event: &Event) -> Option<tabs::Action> {
    match event {
        Event::NewWindow => Some(tabs::Action::NewWindow),
        _ => None,
    }
}

pub(super) enum Confirmation {
    Window,
    #[cfg(target_os = "macos")]
    Quit,
    Tab(u64),
    Pane(u64),
    Paste {
        text: String,
        generation: u64,
    },
}

impl Confirmation {
    pub(super) fn text(&self, locale: Locale) -> &'static str {
        locale.text(match self {
            Self::Window => "confirm.window",
            #[cfg(target_os = "macos")]
            Self::Quit => "confirm.quit",
            Self::Tab(_) => "confirm.tab",
            Self::Pane(_) => "confirm.pane",
            Self::Paste { .. } => "confirm.paste",
        })
    }

    pub(super) fn targets(&self, pane: &PaneState) -> bool {
        match *self {
            Self::Window => false,
            #[cfg(target_os = "macos")]
            Self::Quit => false,
            Self::Tab(id) | Self::Pane(id) => id == pane.id,
            Self::Paste { generation, .. } => pane.text_recipient == Some(generation),
        }
    }
}

pub(super) fn running(panes: &[PaneState]) -> Result<bool> {
    for pane in panes {
        let local = &pane.pane;
        if !pane.exited
            && local.pty.child_pid().is_some()
            && match local.terminal.semantic_prompt()? {
                Some(at_prompt) => !at_prompt,
                None => local.pty.has_foreground_job(),
            }
        {
            return Ok(true);
        }
    }
    Ok(false)
}

impl Session {
    pub(super) fn request_window_close(&mut self, config: &Config) -> Result<bool> {
        if self.closing_needs_confirmation(config)? {
            if !matches!(self.confirmation, Some((Confirmation::Window, _))) {
                self.ask(Confirmation::Window, config.language());
            }
            return Ok(false);
        }
        Ok(true)
    }

    /// Whether closing the window would end programs that confirm-close protects.
    fn closing_needs_confirmation(&self, config: &Config) -> Result<bool> {
        if config.window.confirm_close() {
            for tab in self.tabs.as_slice() {
                if running(&tab.panes)? {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    pub(super) fn confirmation_text(&self) -> Option<&'static str> {
        self.confirmation.as_ref().map(|&(_, text)| text)
    }

    pub(super) fn ask(&mut self, confirmation: Confirmation, language: Language) {
        let text = confirmation.text(Locale::from_language(language));
        self.confirmation = Some((confirmation, text));
        self.confirmation_presented = false;
        self.active_mut().frame_dirty = true;
    }

    pub(super) fn dismiss_confirmation(&mut self) -> Option<Confirmation> {
        if let Some(tab) = self.tabs.active_mut() {
            tab.focused_mut().frame_dirty = true;
        }
        self.confirmation_presented = false;
        self.confirmation
            .take()
            .map(|(confirmation, _)| confirmation)
    }

    pub(super) fn dispatch_input(
        &mut self,
        event: Event,
        window: &mut impl WindowOps,
        banner: bool,
        config: &Config,
    ) -> Result<bool> {
        if self.confirmation.is_some() {
            return self.answer_confirmation(event, window);
        }
        let banner = banner || self.has_paste_notice();
        if let Some(action) = self.input(event, window, banner, Some(config.language()))? {
            self.apply(action, window, config)?;
        }
        Ok(self.tabs.active().is_none())
    }

    fn answer_confirmation(&mut self, event: Event, window: &mut impl WindowOps) -> Result<bool> {
        if self.routing.release_owner(&event).is_some() {
            self.input(event, window, true, None)?;
            return Ok(false);
        }
        let Event::Key {
            logical,
            action: KeyAction::Press,
            modifiers,
            ..
        } = event
        else {
            return Ok(false);
        };
        if modifiers.control || modifiers.alt || modifiers.right_alt || modifiers.super_key {
            return Ok(false);
        }
        let enter = matches!(logical, LogicalKey::Enter | LogicalKey::NumpadEnter);
        let paste = matches!(self.confirmation, Some((Confirmation::Paste { .. }, _)));
        if matches!(
            logical,
            LogicalKey::Escape | LogicalKey::Character('n' | 'N')
        ) || (enter && !paste)
        {
            self.dismiss_confirmation();
            return Ok(false);
        }
        if !self.confirmation_presented
            || !(enter || matches!(logical, LogicalKey::Character('y' | 'Y')))
        {
            return Ok(false);
        }
        match self.dismiss_confirmation().expect("pending confirmation") {
            Confirmation::Window => return Ok(true),
            #[cfg(target_os = "macos")]
            Confirmation::Quit => window.quit(),
            Confirmation::Paste { text, generation } => {
                self.input(
                    Event::ClipboardText { text, generation },
                    window,
                    false,
                    None,
                )?;
            }
            close @ (Confirmation::Tab(id) | Confirmation::Pane(id)) => {
                if let Some(index) = self
                    .tabs
                    .as_slice()
                    .iter()
                    .position(|tab| tab.panes.binary_search_by_key(&id, |pane| pane.id).is_ok())
                {
                    if matches!(close, Confirmation::Tab(_)) {
                        self.close_tab(index, window)?;
                    } else {
                        self.close_pane(index, id, window)?;
                    }
                }
            }
        }
        Ok(self.tabs.active().is_none())
    }
}

/// Show a settings diagnostic. Returns whether the banner changed.
pub(crate) fn show_error(banner: &mut Option<String>, message: String) -> bool {
    if banner.as_ref() == Some(&message) {
        return false;
    }
    tracing::warn!(error = %message, "invalid configuration");
    *banner = Some(message);
    true
}

/// Returns whether the frame must be redrawn.
fn set_background(
    gpu: &mut Gpu,
    window: &mut impl WindowOps,
    view: &mut View,
    config: &Config,
) -> bool {
    let alpha = gpu::background_alpha(config.window.background_opacity());
    let transparent = gpu.set_transparent(alpha != u8::MAX);
    let background = config.colors.background();
    let (backdrop, alpha, painted) = backdrop(
        background,
        transparent.then_some(alpha),
        config.window.titlebar_color(),
    );
    let changed = window.set_background_effects(
        backdrop,
        Effects {
            dark: !view::is_light(background),
            title: (config.window.titlebar_color() == TitlebarColor::Background)
                .then(|| config.colors.foreground()),
            blur: transparent && config.window.background_blur(),
        },
    );
    view.set_background(alpha, painted) || changed
}

/// For the terminal `background` at `alpha`, `None` while opaque: the window's backdrop as
/// straight sRGB with the opacity in alpha, the view's default-background alpha, and the color
/// the window paints behind the surface. A macOS window paints the backdrop itself, title bar
/// included, so the view must not composite that color again. An opaque window has a backdrop
/// only for a title bar in the background color; `TitlebarColor::System` keeps the system's.
fn backdrop(
    background: [u8; 3],
    alpha: Option<u8>,
    titlebar: TitlebarColor,
) -> (Option<[u8; 4]>, u8, Option<[u8; 3]>) {
    let [red, green, blue] = background;
    let painted = alpha
        .filter(|_| cfg!(target_os = "macos"))
        .map(|_| background);
    let window = match (alpha, titlebar) {
        (Some(alpha), _) => Some(alpha),
        (None, TitlebarColor::Background) => Some(u8::MAX),
        (None, TitlebarColor::System) => None,
    };
    (
        window.map(|alpha| [red, green, blue, alpha]),
        alpha.unwrap_or(u8::MAX),
        painted,
    )
}

#[cfg(test)]
mod tests {
    use sumie_config::TitlebarColor;

    use super::{Event, backdrop, menu_action, tabs::Action};

    #[test]
    fn the_new_window_menu_item_opens_a_window_like_the_shortcut() {
        assert!(matches!(
            menu_action(&Event::NewWindow),
            Some(Action::NewWindow)
        ));
        assert!(menu_action(&Event::CloseRequested).is_none());
    }

    #[test]
    fn a_translucent_window_takes_the_terminal_background_at_the_opacity() {
        let background = [30, 30, 46];
        let alpha = crate::gpu::background_alpha(0.8);
        let painted = cfg!(target_os = "macos").then_some(background);
        for titlebar in [TitlebarColor::Background, TitlebarColor::System] {
            assert_eq!(
                backdrop(background, Some(alpha), titlebar),
                (Some([30, 30, 46, 204]), 204, painted)
            );
        }
        // An opaque window paints the title bar in the background unless it keeps the system's.
        assert_eq!(
            backdrop(background, None, TitlebarColor::Background),
            (Some([30, 30, 46, 255]), 255, None)
        );
        assert_eq!(
            backdrop(background, None, TitlebarColor::System),
            (None, 255, None)
        );
        // The title bar takes the appearance that stays readable on that background.
        assert!(!crate::view::is_light([30, 30, 46]));
        assert!(crate::view::is_light([250, 250, 250]));
    }
}
