//! The context menu's own items, titled in the settings' language. Each item's tag names it,
//! and its choice comes back to the window that showed it, so a later menu in this or another
//! window cannot change what a pending choice means.

use sumie_locale::Locale;

use super::MacWindow;
use crate::platform::{Event, MenuItem};

/// Every item, indexed by its tag.
const ITEMS: [MenuItem; 2] = [MenuItem::Copy, MenuItem::Paste];

impl MacWindow {
    pub(super) fn show_menu(&self, selection: Option<&str>) {
        let items = items(self.menu_locale, selection.is_some());
        self.platform.show_context_menu(&items, selection);
    }

    pub(super) fn menu_item_chosen(&mut self, tag: usize) {
        if let Some(&item) = ITEMS.get(tag) {
            self.push(Event::ContextMenuItem(item));
        }
    }
}

/// The titles and tags of the items for a menu with or without a selection.
fn items(locale: Locale, selection: bool) -> Vec<(&'static str, usize)> {
    let tag = |item| ITEMS.iter().position(|known| *known == item);
    MenuItem::for_selection(selection)
        .iter()
        .map(|&item| {
            (
                locale.text(item.title_key()),
                tag(item).expect("every item has a tag"),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A menu without a selection shows after one with it, as when another right-click comes
    /// before the first menu's choice: the choice keeps naming the item it was made on.
    #[test]
    fn a_choice_names_its_item_whatever_menu_showed_since() {
        let copy = items(Locale::En, true)[0].1;
        let later = items(Locale::En, false);
        assert_eq!(ITEMS.get(copy), Some(&MenuItem::Copy));
        assert_eq!(ITEMS.get(later[0].1), Some(&MenuItem::Paste));
    }
}
