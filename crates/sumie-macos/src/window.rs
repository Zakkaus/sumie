//! The native window and the conversion of its winit events. Pointer positions stay in
//! backing pixels; the binary maps them to the grid without passing through points.

use std::{sync::Arc, time::Instant};

use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{
    NSApplication, NSColor, NSEvent, NSEventModifierFlags, NSFont, NSLineBreakMode, NSScreen,
    NSTextField, NSTextInputContext, NSView, NSWindow, NSWindowButton, NSWindowTitleVisibility,
    NSWorkspace,
};
use objc2_foundation::{NSNumber, NSString, ns_string};
use sumie_core::{
    CellGrid, KeyModifiers,
    mouse::{Button, MousePhase},
};
use winit::{
    dpi::{LogicalPosition, LogicalSize, PhysicalSize},
    event::{
        ElementState, Ime as WinitIme, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent,
    },
    keyboard::{ModifiersKeyState, ModifiersState},
    platform::macos::{
        ActiveEventLoopExtMacOS as _, MonitorHandleExtMacOS as _, OptionAsAlt, ResizeSnap,
        WindowAttributesExtMacOS as _, WindowExtMacOS as _,
    },
    raw_window_handle::{HasWindowHandle as _, RawWindowHandle},
    window::{CursorIcon, Theme, Window, WindowId},
};

use super::{Event, Result, WindowContext, ime::Ime};

/// Tag of the label that shows the title over a title bar painted with the backdrop.
const TITLE_TAG: isize = 0x7375_6d69;

/// Alpha of the title over the foreground color in the key window: the alpha of
/// `secondaryLabelColor` (0.55 in the dark appearance, 0.50 in the light one), so the title
/// recedes behind the terminal as the system title does.
const TITLE_ALPHA_KEY: f64 = 0.55;

/// Alpha of the title in a window that is not key, the alpha of `tertiaryLabelColor`.
const TITLE_ALPHA_INACTIVE: f64 = 0.25;

/// Used when the window has no screen or the screen reports no rate.
const FALLBACK_FPS: u32 = 60;

/// A pointer event in the backing pixels of the window's content view. Scrolling arrives as
/// [`PointerPhase::Scroll`], in winit's units, so the binary converts it once.
#[derive(Clone, Copy)]
pub struct Pointer {
    pub phase: PointerPhase,
    pub position: [f64; 2],
    pub modifiers: KeyModifiers,
}

#[derive(Clone, Copy)]
pub enum PointerPhase {
    /// A button or motion; never a wheel or touch phase.
    Mouse(MousePhase),
    Scroll(Scroll),
}

/// Vertical scrolling as winit reports it: positive reveals the content above.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scroll {
    /// A wheel without precise deltas, in lines; possibly fractional.
    Lines(f64),
    /// A trackpad or precise wheel, in backing pixels.
    Pixels(f64),
    /// The fingers lifted, or the system's momentum ended.
    Ended,
}

/// Window access from the winit main-thread callback. wgpu retains its own owner.
pub struct Platform(pub(super) Arc<Window>);

impl Platform {
    /// Create the window during the event loop's resume callback; `size` is in points. It is
    /// on screen and key but fully transparent, so the user never sees it before its first
    /// frame; [`Self::show`] makes it opaque. It is not ordered out instead: wgpu acquires no
    /// drawable while the window is occluded, and an ordered-out window is.
    ///
    /// # Errors
    /// Returns the window server's creation error.
    pub fn create(context: &WindowContext, title: &str, size: [u32; 2]) -> Result<Self> {
        let attributes = Window::default_attributes()
            .with_title(title)
            .with_inner_size(LogicalSize::new(size[0], size[1]))
            .with_visible(false)
            .with_option_as_alt(OptionAsAlt::OnlyLeft);
        let window = Self(Arc::new(context.create_window(attributes)?));
        window.set_alpha(0.0);
        window.0.set_visible(true);
        Ok(window)
    }

    #[must_use]
    pub fn id(&self) -> WindowId {
        self.0.id()
    }

    #[must_use]
    pub fn window_owner(&self) -> Arc<Window> {
        self.0.clone()
    }

    #[must_use]
    pub fn device_size(&self) -> [u32; 2] {
        self.0.inner_size().into()
    }

    #[must_use]
    pub fn scale(&self) -> f64 {
        self.0.scale_factor()
    }

    #[must_use]
    pub fn reduce_motion() -> bool {
        NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
    }

    #[must_use]
    pub fn has_focus(&self) -> bool {
        self.0.has_focus()
    }

    /// The display the window is on, if `AppKit` placed it on one.
    #[must_use]
    pub fn screen(&self) -> Option<u32> {
        self.0.current_monitor().map(|monitor| monitor.native_id())
    }

    /// `NSScreen.maximumFramesPerSecond` of the window's screen; read it again after a
    /// screen or scale change.
    #[must_use]
    pub fn maximum_frames_per_second(&self) -> u32 {
        let (Some(display), Some(mtm)) = (self.screen(), MainThreadMarker::new()) else {
            return FALLBACK_FPS;
        };
        let screens = NSScreen::screens(mtm);
        (0..screens.count())
            .map(|index| screens.objectAtIndex(index))
            .find(|screen| screen_number(screen) == Some(display))
            .and_then(|screen| u32::try_from(screen.maximumFramesPerSecond()).ok())
            .filter(|&fps| fps > 0)
            .unwrap_or(FALLBACK_FPS)
    }

    /// Snap each live resize step to `grid`, absolutely and in device pixels, as
    /// [`CellGrid::fit`] does. `contentResizeIncrements` would step by whole points and keep
    /// any off-grid offset. With `fit`, also shrink the content to the grid's base plus whole
    /// cells, unless the window is fullscreen or zoomed.
    pub fn set_cell_grid(&self, grid: CellGrid, fit: bool) {
        self.0.set_resize_snap(Some(ResizeSnap {
            base: grid.base,
            cell: grid.cell,
        }));
        let device = self.device_size();
        let [width, height] = grid.fit(device);
        if fit
            && [width, height] != device
            && self.0.fullscreen().is_none()
            && !self.0.is_maximized()
        {
            let _ = self.0.request_inner_size(PhysicalSize::new(width, height));
        }
    }

    /// Dim the centered title while the window is not key, as `AppKit` dims its own.
    pub fn sync_title_focus(&self) {
        if let Some(window) = self.ns_window()
            && let Some(label) = title_label(&window)
            && let Some(color) = label.textColor()
        {
            label.setTextColor(Some(&color.colorWithAlphaComponent(title_alpha(&window))));
        }
    }

    pub fn set_title(&self, title: &str) {
        self.0.set_title(title);
        if let Some(label) = self.ns_window().as_deref().and_then(title_label) {
            label.setStringValue(&NSString::from_str(title));
        }
    }

    /// Paint the window with `background`, straight sRGB whose alpha is the background
    /// opacity. Below full alpha the desktop shows through a non-opaque Metal layer. With a
    /// `title` color, `AppKit` draws no title bar material, so the title bar shows the
    /// background too and the window reads as one sheet, with the title centered in that color;
    /// without it, the title bar keeps its material. `dark` gives the window controls the
    /// appearance that stays readable on the background. `None` restores the opaque window,
    /// its system background color and the system appearance.
    pub fn set_backdrop(&self, background: Option<[u8; 4]>, dark: bool, title: Option<[u8; 3]>) {
        self.0
            .set_transparent(background.is_some_and(|[.., alpha]| alpha < u8::MAX));
        if let Some(color) = background {
            self.0.set_background_color(color);
        }
        if let Some(window) = self.ns_window() {
            let title = title.filter(|_| background.is_some());
            window.setTitlebarAppearsTransparent(title.is_some());
            set_title_label(&window, title);
        }
        self.0
            .set_theme(background.map(|_| if dark { Theme::Dark } else { Theme::Light }));
    }

    /// Blur what is behind the window. winit uses the private
    /// `CGSSetWindowBackgroundBlurRadius`, as other macOS terminals do.
    pub fn set_blur(&self, blur: bool) {
        self.0.set_blur(blur);
    }

    /// Show a context menu for the latest press once the handler returns: `items`, each a
    /// title and the tag its choice arrives with as this window's
    /// [`crate::Event::ContextMenuItem`], after the system's Look Up and Translate items for a
    /// `selection`, followed by its Services.
    pub fn show_context_menu(&self, items: &[(&str, usize)], selection: Option<&str>) {
        self.0.show_context_menu(items, selection);
    }

    /// Bring the window forward and make it key, restoring it from the Dock if minimised.
    pub fn raise(&self) {
        self.0.set_minimized(false);
        self.0.focus_window();
    }

    pub fn set_cursor_text(&self, text: bool) {
        self.0.set_cursor(if text {
            CursorIcon::Text
        } else {
            CursorIcon::Default
        });
    }

    /// Let the input method compose; off, keys reach the session below it.
    pub fn set_ime_allowed(&self, allowed: bool) {
        self.0.set_ime_allowed(allowed);
    }

    /// End the native composition: the pinned winit discards the input method's marked text
    /// when input methods are disallowed, then they are allowed again.
    pub fn cancel_composition(&self) {
        self.0.set_ime_allowed(false);
        self.0.set_ime_allowed(true);
    }

    /// Place the candidate window at the caret, in points from the content view's top left.
    pub fn set_ime_cursor_area(&self, origin: [i32; 2], size: [i32; 2]) {
        self.0.set_ime_cursor_area(
            LogicalPosition::new(origin[0], origin[1]),
            LogicalSize::new(size[0], size[1]),
        );
    }

    /// The keyboard input source the active text input context selected, such as
    /// `com.apple.keylayout.ABC`.
    #[must_use]
    pub fn input_source() -> Option<String> {
        let mtm = MainThreadMarker::new()?;
        NSTextInputContext::currentInputContext(mtm)?
            .selectedKeyboardInputSource()
            .map(|source| source.to_string())
    }

    pub fn request_redraw(&self) {
        self.0.request_redraw();
    }

    pub fn before_present(&self) {
        self.0.pre_present_notify();
    }

    /// Make the window created by [`Self::create`] opaque.
    pub fn show(&self) {
        self.set_alpha(1.0);
    }

    /// Set `NSWindow.alphaValue`.
    fn set_alpha(&self, alpha: f64) {
        if let Some(window) = self.ns_window() {
            window.setAlphaValue(alpha);
        }
    }

    /// winit exposes no `NSWindow`; the application's window whose content view is the window
    /// handle's view is this one.
    pub(super) fn ns_window(&self) -> Option<Retained<NSWindow>> {
        let Ok(RawWindowHandle::AppKit(handle)) =
            self.0.window_handle().map(|handle| handle.as_raw())
        else {
            return None;
        };
        let windows = NSApplication::sharedApplication(MainThreadMarker::new()?).windows();
        (0..windows.count())
            .map(|index| windows.objectAtIndex(index))
            .find(|window| {
                window.contentView().is_some_and(|view| {
                    std::ptr::eq(Retained::as_ptr(&view).cast(), handle.ns_view.as_ptr())
                })
            })
    }

    /// Take the window off screen (`orderOut:`) once no winit handler runs, then call `done`.
    pub fn order_out(&self, context: &WindowContext, done: impl FnOnce() + 'static) {
        let window = self.window_owner();
        context.run_after_handler(move || {
            window.set_visible(false);
            done();
        });
    }
}

fn screen_number(screen: &NSScreen) -> Option<u32> {
    screen
        .deviceDescription()
        .objectForKey(ns_string!("NSScreenNumber"))?
        .downcast::<NSNumber>()
        .ok()
        .map(|number| number.as_u32())
}

/// The desktop's double-click interval in milliseconds.
#[must_use]
pub fn double_click_interval() -> Option<u32> {
    let millis = (NSEvent::doubleClickInterval() * 1000.0).round();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "checked to be a positive interval below u32::MAX milliseconds"
    )]
    (millis > 0.0 && millis < f64::from(u32::MAX)).then_some(millis as u32)
}

/// Input state that winit reports separately from the events that need it.
pub(super) struct Input {
    modifiers: KeyModifiers,
    position: [f64; 2],
    entering: bool,
    origin: Instant,
}

impl Default for Input {
    fn default() -> Self {
        Self {
            modifiers: KeyModifiers::default(),
            position: [0.0; 2],
            entering: false,
            origin: Instant::now(),
        }
    }
}

impl Input {
    pub(super) fn convert(&mut self, event: WindowEvent) -> Option<Event> {
        let pointer = |input: &Self, phase: PointerPhase| {
            Some(Event::Pointer(Pointer {
                phase,
                position: input.position,
                modifiers: input.modifiers,
            }))
        };
        Some(match event {
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => Event::Resized,
            WindowEvent::Moved(_) => Event::Moved,
            WindowEvent::Focused(focused) => Event::Focused(focused),
            WindowEvent::Occluded(occluded) => Event::Occluded(occluded),
            WindowEvent::RedrawRequested => Event::RedrawRequested,
            WindowEvent::CloseRequested => Event::CloseRequested,
            WindowEvent::ModifiersChanged(modifiers) => {
                // Only a known left Option is Meta, as winit's `OptionAsAlt::OnlyLeft` decides:
                // an Option flag without a side bit keeps the layout's characters, and with
                // both held winit already typed the key without Option.
                let left_alt = modifiers.lalt_state() == ModifiersKeyState::Pressed;
                self.modifiers = key_modifiers(modifiers.state(), left_alt);
                Event::ModifiersChanged(self.modifiers)
            }
            WindowEvent::KeyboardInput { event, .. } => {
                // winit has no lock state and reports no `ModifiersChanged` when only Caps Lock
                // toggles, so each key reads AppKit's flags.
                let modifiers = with_caps_lock(self.modifiers, NSEvent::modifierFlags_class());
                Event::Key(super::Key::new(&event, modifiers))
            }
            WindowEvent::Ime(ime) => Event::Ime(match ime {
                WinitIme::Enabled => return None,
                WinitIme::Preedit(text, cursor) => Ime::Preedit { text, cursor },
                WinitIme::Commit(text) => Ime::Commit(text),
                WinitIme::Disabled => Ime::Disabled,
            }),
            WindowEvent::CursorEntered { .. } => {
                self.entering = true;
                return None;
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.position = [position.x, position.y];
                if std::mem::take(&mut self.entering) {
                    return Some(Event::PointerEntered(Pointer {
                        phase: PointerPhase::Mouse(MousePhase::Motion),
                        position: self.position,
                        modifiers: self.modifiers,
                    }));
                }
                return pointer(self, PointerPhase::Mouse(MousePhase::Motion));
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    MouseButton::Left => Button::Left,
                    MouseButton::Middle => Button::Middle,
                    MouseButton::Right => Button::Right,
                    _ => return None,
                };
                let phase = match state {
                    ElementState::Pressed => MousePhase::Press(button, self.millis()),
                    ElementState::Released => MousePhase::Release(button),
                };
                return pointer(self, PointerPhase::Mouse(phase));
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                let scroll = match delta {
                    MouseScrollDelta::LineDelta(_, lines) => Scroll::Lines(f64::from(lines)),
                    MouseScrollDelta::PixelDelta(_) if phase == TouchPhase::Ended => Scroll::Ended,
                    MouseScrollDelta::PixelDelta(pixels) => Scroll::Pixels(pixels.y),
                };
                return pointer(self, PointerPhase::Scroll(scroll));
            }
            _ => return None,
        })
    }

    /// Wrapping milliseconds since the window opened, for double-click timing.
    fn millis(&self) -> u32 {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "press timestamps wrap like the Wayland ones"
        )]
        {
            self.origin.elapsed().as_millis() as u32
        }
    }
}

fn key_modifiers(state: ModifiersState, left_alt: bool) -> KeyModifiers {
    KeyModifiers {
        shift: state.shift_key(),
        control: state.control_key(),
        alt: state.alt_key(),
        right_alt: state.alt_key() && !left_alt,
        alt_consumed: false,
        super_key: state.super_key(),
        caps_lock: false,
        num_lock: false,
    }
}

fn with_caps_lock(modifiers: KeyModifiers, flags: NSEventModifierFlags) -> KeyModifiers {
    KeyModifiers {
        caps_lock: flags.contains(NSEventModifierFlags::CapsLock),
        ..modifiers
    }
}

/// The view that holds the window controls: the closest view the close and minimize buttons
/// share. objc2 marks `superview` unsafe, and `sumie-macos` stays free of unsafe code.
fn titlebar(window: &NSWindow) -> Option<Retained<NSView>> {
    let close = window.standardWindowButton(NSWindowButton::CloseButton)?;
    let minimize = window.standardWindowButton(NSWindowButton::MiniaturizeButton)?;
    close.ancestorSharedWithView(&minimize)
}

fn title_label(window: &NSWindow) -> Option<Retained<NSTextField>> {
    titlebar(window)?.viewWithTag(TITLE_TAG)?.downcast().ok()
}

fn title_alpha(window: &NSWindow) -> f64 {
    if window.isKeyWindow() {
        TITLE_ALPHA_KEY
    } else {
        TITLE_ALPHA_INACTIVE
    }
}

/// Center the title in `color`, in the system title bar font and dimmed like a secondary
/// label, in place of `AppKit`'s, which sits beside the window controls in the system's
/// label color; `None` gives the title back to `AppKit`.
fn set_title_label(window: &NSWindow, color: Option<[u8; 3]>) {
    let Some(bar) = titlebar(window) else {
        return;
    };
    let label = title_label(window);
    let Some([red, green, blue]) = color else {
        if let Some(label) = label {
            label.removeFromSuperview();
        }
        window.setTitleVisibility(NSWindowTitleVisibility::Visible);
        return;
    };
    let channel = |value: u8| f64::from(value) / 255.0;
    let color = NSColor::colorWithSRGBRed_green_blue_alpha(
        channel(red),
        channel(green),
        channel(blue),
        title_alpha(window),
    );
    if let Some(label) = label {
        label.setTextColor(Some(&color));
        return;
    }
    let (Some(mtm), Some(close)) = (
        MainThreadMarker::new(),
        window.standardWindowButton(NSWindowButton::CloseButton),
    ) else {
        return;
    };
    let label = NSTextField::labelWithString(&window.title(), mtm);
    label.setTag(TITLE_TAG);
    label.setFont(Some(&NSFont::titleBarFontOfSize(0.0)));
    label.setTextColor(Some(&color));
    label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    label.setTranslatesAutoresizingMaskIntoConstraints(false);
    bar.addSubview(&label);
    for constraint in [
        label
            .centerXAnchor()
            .constraintEqualToAnchor(&bar.centerXAnchor()),
        label
            .centerYAnchor()
            .constraintEqualToAnchor(&close.centerYAnchor()),
        label
            .widthAnchor()
            .constraintLessThanOrEqualToAnchor_multiplier(&bar.widthAnchor(), 0.6),
    ] {
        constraint.setActive(true);
    }
    window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_carry_the_native_caps_lock_flag() {
        let shift = KeyModifiers {
            shift: true,
            ..KeyModifiers::default()
        };
        let locked = with_caps_lock(
            shift,
            NSEventModifierFlags::CapsLock | NSEventModifierFlags::Shift,
        );
        assert_eq!(
            locked,
            KeyModifiers {
                caps_lock: true,
                ..shift
            }
        );
        assert_eq!(with_caps_lock(locked, NSEventModifierFlags::Shift), shift);
    }
}
