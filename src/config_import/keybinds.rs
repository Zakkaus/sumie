//! Translate a Ghostty `keybind` value to the sumie binding for the same action.

use std::collections::HashSet;

use sumie_config::Value;
use sumie_core::{BINDINGS, Binding, Chord, Platform};

use super::ghostty::Target;

/// Ghostty action to the id of the sumie action in `sumie_core::BINDINGS`.
const ACTIONS: &[(&str, &str)] = &[
    ("copy_to_clipboard", "copy"),
    ("paste_from_clipboard", "paste"),
    ("start_search", "search"),
    ("new_tab", "new-tab"),
    ("new_window", "new-window"),
    ("close_surface", "close-pane"),
    ("previous_tab", "previous-tab"),
    ("next_tab", "next-tab"),
    ("last_tab", "last-tab"),
    ("move_tab:-1", "move-tab-left"),
    ("move_tab:1", "move-tab-right"),
    ("new_split:right", "split-right"),
    ("new_split:down", "split-down"),
    ("goto_split:left", "focus-left"),
    ("goto_split:right", "focus-right"),
    ("goto_split:up", "focus-up"),
    ("goto_split:down", "focus-down"),
    ("resize_split:left,8", "resize-left"),
    ("resize_split:right,8", "resize-right"),
    ("resize_split:up,8", "resize-up"),
    ("resize_split:down,8", "resize-down"),
    ("toggle_split_zoom", "zoom-pane"),
    ("increase_font_size:1", "font-increase"),
    ("decrease_font_size:1", "font-decrease"),
    ("reset_font_size", "font-reset"),
    ("scroll_page_up", "page-up"),
    ("scroll_page_down", "page-down"),
];

pub(super) fn translate(value: &str, seen: &mut HashSet<Chord>) -> Option<(Target, Value)> {
    // A literal `=` in a Ghostty trigger is followed by `=` or `+`.
    let (end, _) = value
        .match_indices('=')
        .find(|(index, _)| !matches!(value.as_bytes().get(index + 1), Some(b'=' | b'+')))?;
    let (trigger, action) = value.split_at(end);
    let mut bare = trigger;
    while let Some((flag, rest)) = bare.split_once(':') {
        if !matches!(flag, "all" | "global" | "unconsumed" | "performable") {
            break;
        }
        bare = rest;
    }
    let chord = chord(bare)?;
    if !seen.insert(chord) || bare != trigger {
        return None;
    }
    let action = &action[1..];
    let target = match ACTIONS.iter().find(|(name, _)| *name == action) {
        Some((_, id)) => format!("keybinds.{id}"),
        None => match action.strip_prefix("goto_tab:")?.parse::<u8>().ok()? {
            number @ 1..=8 => format!("keybinds.tab-{number}"),
            _ => return None,
        },
    };
    if !chord.is_supported_on(Platform::current()) {
        return None;
    }
    Some((Target::Key(target), Value::String(chord.to_string())))
}

pub(super) fn binding(target: &str, value: &Value) -> Option<(&'static Binding, Chord)> {
    let id = target.strip_prefix("keybinds.")?;
    let binding = BINDINGS.iter().find(|binding| binding.id == id)?;
    Some((binding, Chord::parse(value.as_str()?)?))
}

/// Spell the trigger the way `Chord::parse` reads it; a sequence, prefix or unknown key fails.
fn chord(trigger: &str) -> Option<Chord> {
    let (modifiers, key) = trigger.rsplit_once('+').unwrap_or(("", trigger));
    let mut text = String::new();
    for modifier in modifiers.split('+').filter(|name| !name.is_empty()) {
        text += match modifier {
            "ctrl" | "control" => "Ctrl+",
            "shift" => "Shift+",
            "alt" | "opt" | "option" => "Alt+",
            "super" | "cmd" | "command" => "Super+",
            _ => return None,
        };
    }
    // `page_up` is `PageUp`, `plus` is `Plus`.
    for word in key.split('_') {
        let mut letters = word.chars();
        text.extend(letters.next().map(|first| first.to_ascii_uppercase()));
        text += letters.as_str();
    }
    Chord::parse(&text)
}
