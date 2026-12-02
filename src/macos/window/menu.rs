//! The context menu's own items, titled in the settings' language and chosen by index.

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
}

impl Default for ContextMenu {
    fn default() -> Self {
        Self {
            locale: Locale::from_language(Language::default()),
            items: &[],
            shown: false,
        }
    }
}

impl ContextMenu {
    /// Title the menus from now on in `locale`.
    pub(in crate::macos) const fn set_locale(&mut self, locale: Locale) {
        self.locale = locale;
    }

    pub(super) fn show(&mut self, platform: &Platform, selection: Option<&str>) {
        self.items = MenuItem::for_selection(selection.is_some());
        self.shown = true;
        let titles: Vec<&str> = self
            .items
            .iter()
            .map(|item| self.locale.text(item.title_key()))
            .collect();
        platform.show_context_menu(&titles, selection);
    }
}

impl MacWindow {
    pub(super) fn menu_item_chosen(&mut self, index: usize) {
        if let Some(&item) = self.menu.items.get(index) {
            self.push(Event::ContextMenuItem(item));
        }
    }
}
