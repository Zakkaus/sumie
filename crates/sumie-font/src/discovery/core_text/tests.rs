use std::time::{Duration, Instant};

use super::{Discovery, Request, covers, drawable, installed_character_sets, is_nerd_family};
use crate::{FontError, FontOptions, FontStyle, FontSystem};

impl Discovery {
    /// Repeats the system-wide step until the worker answers.
    pub fn resolve_system_wide(
        &mut self,
        ch: char,
        style: FontStyle,
    ) -> Result<super::Match, FontError> {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            match self.find_system_wide(ch, style) {
                Err(FontError::MissingGlyph { pending: true, .. }) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                found => return found,
            }
        }
    }
}

#[test]
fn drawable_excludes_noncharacters_unassigned_and_private_use() {
    for ch in [
        '\u{fdd0}',
        '\u{fffe}',
        '\u{1ffff}',
        '\u{10ffff}',
        '\u{378}',
        '\u{e0080}',
        '\u{e000}',
        '\u{f0000}',
        '\u{10fffd}',
    ] {
        assert!(!drawable(ch), "U+{:04X}", u32::from(ch));
    }
    for ch in ['A', '水', '\u{1f9ff}', '\u{2a6d6}'] {
        assert!(drawable(ch), "U+{:04X}", u32::from(ch));
    }
}

#[test]
fn undrawable_misses_skip_the_system_wide_step() {
    let mut fonts = FontSystem::new("Menlo", 20.0, 1.0, FontOptions::default()).unwrap();
    // Counted only: the step never reaches Core Text, so the count alone shows whether it ran.
    fonts.discovery.system_wide_counted_only = true;
    for ch in ['\u{fdd0}', '\u{10ffff}', '\u{378}'] {
        let _ = fonts.face_for(ch, FontStyle::default());
    }
    let _ = fonts.discovery.find(Some('\u{e000}'), FontStyle::default());
    assert_eq!(fonts.discovery.system_wide_lookups, 0);
}

#[test]
fn sans_serif_finds_cjk_without_the_system_wide_step() {
    let mut discovery = Discovery::new("sans-serif", None).unwrap();
    // Counted only: a miss before the system-wide step fails instead of waiting for the worker.
    discovery.system_wide_counted_only = true;
    let found = discovery.find(Some('中'), FontStyle::default());
    assert!(found.is_ok(), "{:?}", found.err());
    assert_eq!(discovery.system_wide_lookups, 0);
}

#[test]
fn installed_font_supplies_private_use_icons() {
    let mut discovery = Discovery::new("Menlo", None).unwrap();
    let fonts = installed_character_sets();
    let style = FontStyle::default();
    let request = Request::new(None, style);
    let mut checked = false;
    for ch in ['\u{f015}', '\u{f017}', '\u{f179}'] {
        let mut rejected = Vec::new();
        let covering: Vec<_> = fonts
            .iter()
            .filter(|(_, set)| set.is_long_character_member(ch.into()))
            .filter_map(|(font, _)| {
                discovery
                    .matcher
                    .candidate(font, ch, request, &mut rejected)
            })
            .collect();
        if covering.is_empty() {
            continue;
        }
        let matched = discovery
            .find(Some(ch), style)
            .unwrap_or_else(|error| panic!("{error}"));
        assert!(covers(&matched, ch));
        if covering.iter().any(|font| is_nerd_family(&font.family)) {
            assert!(is_nerd_family(&matched.family), "{}", matched.family);
            assert!(
                discovery.matcher.pua_fonts.get().is_none(),
                "a Nerd Font icon read every installed face"
            );
        }
        checked = true;
    }
    if !checked {
        eprintln!("skipped: no installed font draws U+F015, U+F017 or U+F179");
    }
}

#[test]
fn a_slow_system_wide_lookup_is_pending_after_the_wait() {
    let mut discovery = Discovery::new("Menlo", None).unwrap();
    discovery.system_wide_delay = Duration::from_millis(500);
    let style = FontStyle::default();
    // Neither lookup may wait for the answer. A hosted runner's scheduler adds over 100 ms
    // on its own, so the bound is half the delay, not the wait itself.
    let limit = discovery.system_wide_delay / 2;
    for ch in ['水', '火'] {
        // The second character queues behind the first, so it does not wait.
        let start = Instant::now();
        let found = discovery.find_system_wide(ch, style);
        let elapsed = start.elapsed();
        assert!(
            matches!(found, Err(FontError::MissingGlyph { pending: true, .. })),
            "{ch}: {:?}",
            found.map(|matched| matched.family)
        );
        assert!(elapsed < limit, "{ch}: {elapsed:?}");
    }
    for ch in ['水', '火'] {
        let matched = discovery
            .resolve_system_wide(ch, style)
            .unwrap_or_else(|error| panic!("{ch}: {error}"));
        assert!(matched.family.contains(char::is_alphabetic), "{ch}");
    }
}

#[test]
fn an_answer_another_lookup_took_is_not_queried_again() {
    let mut discovery = Discovery::new("Menlo", None).unwrap();
    discovery.system_wide_delay = Duration::from_millis(200);
    let style = FontStyle::default();
    for ch in ['水', '火'] {
        let _ = discovery.find_system_wide(ch, style);
    }
    // The worker answers in order, so the lookup that takes 火's answer also takes 水's.
    discovery
        .resolve_system_wide('火', style)
        .unwrap_or_else(|error| panic!("{error}"));
    let found = discovery.find_system_wide('水', style);
    assert!(
        !matches!(found, Err(FontError::MissingGlyph { pending: true, .. })),
        "the taken answer was not used"
    );
    let worker = discovery.system_wide.as_ref().unwrap();
    assert!(worker.sent.is_empty(), "queried again: {:?}", worker.sent);
}

/// Distinct advances of a few narrow and wide characters in the primary face.
fn primary_advances(fonts: &FontSystem) -> Vec<f32> {
    let face = &fonts.faces[0];
    let mut advances: Vec<f32> = "il.MW0"
        .chars()
        .map(|ch| {
            let glyph = face.font.charmap().map_unicode(ch).unwrap();
            face.font
                .glyph_metrics()
                .scaled_f32(face.ppem)
                .h_advance(glyph)
        })
        .collect();
    advances.sort_by(f32::total_cmp);
    advances.dedup();
    advances
}

#[test]
fn a_missing_family_falls_back_to_a_monospaced_face() {
    // Core Text's own substitute for a name it cannot find is Helvetica, which is proportional.
    let fonts = FontSystem::new("Sumie Missing Family", 20.0, 1.0, FontOptions::default()).unwrap();
    assert!(fonts.substituted());
    assert_eq!(
        primary_advances(&fonts).len(),
        1,
        "{:?}",
        fonts.family(fonts.primary_face())
    );
}

#[test]
fn installed_and_generic_families_are_not_substituted() {
    use objc2_core_text::{CTFont, CTFontUIFontType};

    // SAFETY: a standard UI font role, with default size and language.
    let mono = unsafe {
        CTFont::new_ui_font_for_language(CTFontUIFontType::UserFixedPitch, 0.0, None)
            .unwrap()
            .family_name()
            .to_string()
    };
    for (family, matched, monospaced) in [
        ("Menlo", "Menlo", true),
        ("menlo", "Menlo", true),
        ("Menlo-Bold", "Menlo", true),
        ("Helvetica", "Helvetica", false),
        ("monospace", mono.as_str(), true),
        ("sans-serif", "Helvetica", false),
    ] {
        let fonts = FontSystem::new(family, 20.0, 1.0, FontOptions::default()).unwrap();
        assert!(!fonts.substituted(), "{family}");
        assert_eq!(
            fonts.family(fonts.primary_face()),
            Some(matched),
            "{family}"
        );
        assert_eq!(primary_advances(&fonts).len() == 1, monospaced, "{family}");
    }
}

#[test]
fn apple_color_emoji_draws_visible_color() {
    let mut fonts = FontSystem::new("Menlo", 20.0, 1.0, FontOptions::default()).unwrap();
    let key = fonts.shape("\u{1f600}", &[2]).unwrap().glyphs[0].key;
    assert_eq!(fonts.family(key.face()), Some("Apple Color Emoji"));
    fonts.rasterize(key).unwrap();
    assert!(
        fonts
            .color_atlas()
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|&[r, g, b, a]| a != 0 && (r != g || g != b))
    );
}
