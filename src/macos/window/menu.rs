//! The context menu's own items, titled in the settings' language and chosen by index.

use std::{cell::Cell, rc::Rc};

use sumie_config::Language;
use sumie_locale::Locale;
use sumie_macos::Platform;

use super::MacWindow;
use crate::platform::{Event, MenuItem};

pub(in crate::macos) struct ContextMenu {
    locale: Locale,
    /// The latest menu's own items, which a choice indexes.
    items: &'static [MenuItem],
    /// Set by each menu until the driver takes it: the choice comes to this window.
    pub(super) shown: bool,
    turn: Turn,
}

/// Whether a context menu showed in this turn, shared by every window. Menus queued in one
/// turn would pop up one after another, and a choice carries only its index, so only the
/// first shows: the choice then reaches the window whose items it indexes.
#[derive(Clone, Default)]
pub(in crate::macos) struct Turn(Rc<Cell<bool>>);

impl Turn {
    /// Start a turn: a menu may show again.
    pub(in crate::macos) fn begin(&self) {
        self.0.set(false);
    }
}

impl ContextMenu {
    pub(super) fn new(turn: Turn) -> Self {
        Self {
            locale: Locale::from_language(Language::default()),
            items: &[],
            shown: false,
            turn,
        }
    }

    /// Title the menus from now on in `locale`.
    pub(in crate::macos) const fn set_locale(&mut self, locale: Locale) {
        self.locale = locale;
    }

    pub(super) fn show(&mut self, platform: &Platform, selection: Option<&str>) {
        if let Some(titles) = self.take_turn(selection.is_some()) {
            platform.show_context_menu(&titles, selection);
        }
    }

    /// The titles of a menu that may show in this turn.
    fn take_turn(&mut self, selection: bool) -> Option<Vec<&'static str>> {
        if self.turn.0.replace(true) {
            tracing::debug!("another context menu shows in this turn; dropped this one");
            return None;
        }
        self.items = MenuItem::for_selection(selection);
        self.shown = true;
        Some(
            self.items
                .iter()
                .map(|item| self.locale.text(item.title_key()))
                .collect(),
        )
    }
}

impl MacWindow {
    pub(super) fn menu_item_chosen(&mut self, index: usize) {
        if let Some(&item) = self.menu.items.get(index) {
            self.push(Event::ContextMenuItem(item));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Right-clicks in two windows in one batch: the second menu's items would replace what
    /// the first menu's choice indexes.
    #[test]
    fn one_context_menu_shows_a_turn_across_windows() {
        let turn = Turn::default();
        let (mut first, mut second) = (
            ContextMenu::new(turn.clone()),
            ContextMenu::new(turn.clone()),
        );
        assert!(first.take_turn(true).is_some());
        assert!(second.take_turn(false).is_none());
        assert!(first.take_turn(false).is_none());
        assert_eq!(first.items, MenuItem::for_selection(true));
        assert!(!second.shown);
        turn.begin();
        assert!(second.take_turn(false).is_some());
        assert!(second.shown);
    }
}
