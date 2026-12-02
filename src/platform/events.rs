use sumie_core::{KeyAction, PhysicalKey};

pub(crate) use sumie_core::{
    KeyModifiers as Modifiers,
    mouse::{Button as PointerButton, MousePhase as PointerPhase},
};

/// A layout symbol, independent of both physical position and composed input text.
#[derive(Clone, Copy)]
pub(crate) enum LogicalKey {
    Character(char),
    Escape,
    Enter,
    NumpadEnter,
    Backspace,
    Insert,
    Home,
    End,
    Left,
    Right,
    F3,
    /// No recognized logical key; the platform may still supply a character mapping.
    Other(Option<char>),
}

impl LogicalKey {
    pub(crate) fn character(self) -> Option<char> {
        match self {
            Self::Character(ch) => Some(ch),
            Self::Escape => Some('\x1b'),
            Self::Enter | Self::NumpadEnter => Some('\r'),
            Self::Backspace => Some('\x08'),
            Self::Other(ch) => ch,
            _ => None,
        }
    }
}

/// A pointer position in the coordinate space its platform reports. `view::geometry` maps
/// both spaces to the device pixels of the presented buffer.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Position {
    /// Device pixels of the buffer, already scaled by the platform (`AppKit` backing pixels).
    /// Never convert these through a rounded point extent.
    #[cfg_attr(
        all(target_os = "linux", not(test)),
        expect(dead_code, reason = "only AppKit reports backing pixels")
    )]
    DevicePx(f64, f64),
    /// Surface-local logical coordinates; the compositor stretches the buffer over them.
    #[cfg_attr(
        all(target_os = "macos", not(test)),
        expect(dead_code, reason = "only Wayland reports surface-logical positions")
    )]
    SurfaceLogical(f64, f64),
}

#[derive(Clone, Copy)]
pub(crate) struct PointerEvent {
    pub(crate) phase: PointerPhase,
    pub(crate) position: Position,
    pub(crate) modifiers: Modifiers,
}

/// An item of the context menu that sumie titles itself; only macOS shows the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(
    all(target_os = "linux", not(test)),
    expect(dead_code, reason = "only macOS has the context menu")
)]
pub(crate) enum MenuItem {
    Copy,
    Paste,
}

impl MenuItem {
    /// The context menu's own items, in order: Copy only over a selection.
    #[cfg_attr(
        all(target_os = "linux", not(test)),
        expect(dead_code, reason = "only macOS shows the context menu")
    )]
    pub(crate) const fn for_selection(selected: bool) -> &'static [Self] {
        if selected {
            &[Self::Copy, Self::Paste]
        } else {
            &[Self::Paste]
        }
    }

    /// The locale key of the item's title.
    #[cfg_attr(
        target_os = "linux",
        expect(dead_code, reason = "only macOS titles the context menu")
    )]
    pub(crate) const fn title_key(self) -> &'static str {
        match self {
            Self::Copy => "menu.copy",
            Self::Paste => "menu.paste",
        }
    }
}

/// Events are delivered in dispatch order. Do not log input text.
pub(crate) enum Event {
    Configured {
        activated: bool,
        suspended: bool,
    },
    Resized {
        logical: (u32, u32),
        device: (u32, u32),
        /// Scale in units of 1/120.
        scale: u32,
    },
    #[cfg_attr(
        target_os = "macos",
        expect(dead_code, reason = "only Wayland reports frame feedback")
    )]
    FrameReady,
    /// A submitted frame reached the screen at `at` on the compositor's clock.
    #[cfg_attr(
        target_os = "macos",
        expect(dead_code, reason = "only Wayland reports frame feedback")
    )]
    Presented {
        at: std::time::Duration,
        /// Predicted refresh interval; zero if unknown.
        refresh: std::time::Duration,
    },
    /// The window is visible again, and what it presented may be gone: `AppKit` can purge an
    /// occluded layer's contents (display sleep, a GPU switch). Draw the latest content once.
    #[cfg_attr(
        target_os = "linux",
        expect(
            dead_code,
            reason = "Wayland keeps the attached buffer while a window is suspended"
        )
    )]
    Exposed,
    CloseRequested,
    /// The macOS application or Dock menu's New Window item; opens a window as the
    /// `new-window` shortcut does.
    #[cfg_attr(
        all(target_os = "linux", not(test)),
        expect(dead_code, reason = "only macOS has the New Window menu items")
    )]
    NewWindow,
    /// The user chose a context menu item; it acts as the matching shortcut does.
    #[cfg_attr(
        all(target_os = "linux", not(test)),
        expect(dead_code, reason = "only macOS has the context menu")
    )]
    ContextMenuItem(MenuItem),
    ClipboardText {
        text: String,
        generation: u64,
    },
    Key {
        physical: PhysicalKey,
        logical: LogicalKey,
        utf8: Option<String>,
        modifiers: Modifiers,
        action: KeyAction,
    },
    ModifiersChanged(Modifiers),
    /// The window gained or lost the keyboard; reported on a change only, never for a
    /// modifier change. Losing it ends every held key.
    KeyboardFocus(bool),
    PointerEntered {
        position: Position,
        modifiers: Modifiers,
    },
    Pointer(PointerEvent),
    /// Replace the composition overlay; an empty text clears it.
    ImePreedit {
        text: String,
        /// The input method's selected clause in UTF-8 byte offsets, on character
        /// boundaries; `None`, or an empty range, underlines the whole text.
        cursor: Option<(usize, usize)>,
        generation: u64,
    },
    ImeCommit {
        text: String,
        recipient: u64,
    },
}
