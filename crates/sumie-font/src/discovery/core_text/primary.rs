use std::ptr;

use objc2_core_foundation::{CFRetained, CFString};
use objc2_core_text::{CTFont, CTFontUIFontType, kCTFontFamilyNameKey};

/// Returns the primary font and whether it replaced an unknown family.
pub(super) fn resolve(family: &str) -> (CFRetained<CTFont>, bool) {
    let system = |role| {
        // SAFETY: size zero and no language request the platform defaults for this role.
        unsafe { CTFont::new_ui_font_for_language(role, 0.0, None) }
    };
    let fixed_pitch = || {
        // Menlo is a last resort only when Core Text supplies no system fixed-pitch font.
        system(CTFontUIFontType::UserFixedPitch).unwrap_or_else(|| named_font("Menlo"))
    };
    if family.eq_ignore_ascii_case("monospace") {
        return (fixed_pitch(), false);
    }
    // Not the system UI font: its cascade names private CJK faces that discovery cannot load,
    // so CJK labels would wait on the system-wide lookup and draw as missing until it answers.
    let family = if family.eq_ignore_ascii_case("sans-serif") {
        "Helvetica"
    } else {
        family
    };
    let named = named_font(family);
    if names(&named).any(|name| name.eq_ignore_ascii_case(family)) {
        (named, false)
    } else {
        (fixed_pitch(), true)
    }
}

/// Core Text returns a substitute rather than failing for a name it cannot find.
fn named_font(name: &str) -> CFRetained<CTFont> {
    // SAFETY: the name outlives the call; null selects the identity transform.
    unsafe { CTFont::with_name(&CFString::from_str(name), 0.0, ptr::null()) }
}

/// The names that Core Text matches a requested name against: family, PostScript and full
/// names, in English and in the user's language.
fn names(font: &CTFont) -> impl Iterator<Item = String> {
    // SAFETY: font is retained; the exported name key is immutable and null skips reporting
    // the matched language.
    let names = unsafe {
        [
            Some(font.family_name()),
            Some(font.post_script_name()),
            Some(font.full_name()),
            Some(font.display_name()),
            font.localized_name(kCTFontFamilyNameKey, ptr::null_mut()),
        ]
    };
    names.into_iter().flatten().map(|name| name.to_string())
}
