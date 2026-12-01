use std::{ffi::c_void, ptr};

use objc2_core_foundation::{
    CFArray, CFCharacterSet, CFDictionary, CFRange, CFRetained, CFSet, CFString, Type,
    kCFTypeSetCallBacks,
};
use objc2_core_text::{
    CTFont, CTFontCollection, CTFontDescriptor, CTFontManagerCopyAvailableFontFamilyNames,
    kCTFontCharacterSetAttribute, kCTFontFamilyNameAttribute,
};

use super::is_nerd_family;

pub(super) type Descriptors = Option<CFRetained<CFArray<CTFontDescriptor>>>;

pub(super) fn descriptor_font(descriptor: &CTFontDescriptor) -> CFRetained<CTFont> {
    // SAFETY: the descriptor is retained and null selects the identity transform.
    unsafe { CTFont::with_font_descriptor(descriptor, 0.0, ptr::null()) }
}

pub(super) fn installed_character_sets() -> Vec<(CFRetained<CTFont>, CFRetained<CFCharacterSet>)> {
    // SAFETY: no options are passed. The collection returns an array of CTFontDescriptors;
    // each font is retained while Core Text copies its character set.
    unsafe {
        CTFontCollection::from_available_fonts(None)
            .matching_font_descriptors()
            .map(|list| CFRetained::cast_unchecked::<CFArray<CTFontDescriptor>>(list))
            .iter()
            .flat_map(|list| list.iter())
            .map(|descriptor| {
                let font = descriptor_font(&descriptor);
                let characters = font.character_set();
                (font, characters)
            })
            .collect()
    }
}

/// The faces of installed Nerd Font families, found by family name without opening the others.
pub(super) fn nerd_character_sets() -> Vec<(CFRetained<CTFont>, CFRetained<CFCharacterSet>)> {
    // SAFETY: Core Text returns an immutable array of CFString family names.
    let families = unsafe {
        CFRetained::cast_unchecked::<CFArray<CFString>>(CTFontManagerCopyAvailableFontFamilyNames())
    };
    families
        .iter()
        .map(|family| family.to_string())
        .filter(|family| is_nerd_family(family))
        .filter_map(|family| family_descriptors(&family))
        .flat_map(|list| {
            list.iter()
                .map(|descriptor| descriptor_font(&descriptor))
                .collect::<Vec<_>>()
        })
        // SAFETY: the font is retained throughout the name and character-set queries.
        .filter(|font| is_nerd_family(&unsafe { font.family_name() }.to_string()))
        .map(|font| {
            // SAFETY: the font is retained; character_set returns an owned CFCharacterSet.
            let characters = unsafe { font.character_set() };
            (font, characters)
        })
        .collect()
}

pub(super) fn character_descriptors(ch: char) -> Descriptors {
    let range = CFRange {
        location: u32::from(ch).try_into().ok()?,
        length: 1,
    };
    // SAFETY: the default allocator is valid and the range is one Unicode scalar value.
    let characters = unsafe { CFCharacterSet::with_characters_in_range(None, range) }?;
    // SAFETY: the set holds the exported, immutable character-set key, and the CFType
    // callbacks retain it for the set's lifetime.
    let mandatory = unsafe {
        let mut keys = [ptr::from_ref::<CFString>(kCTFontCharacterSetAttribute).cast::<c_void>()];
        CFSet::new(None, keys.as_mut_ptr(), 1, &raw const kCFTypeSetCallBacks)
    }?;
    // SAFETY: the mandatory key is the character-set attribute and its value is a CFCharacterSet.
    unsafe {
        matching_descriptors(
            &CFDictionary::<CFString, CFCharacterSet>::from_slices(
                &[kCTFontCharacterSetAttribute],
                &[&characters],
            ),
            Some(&mandatory),
        )
    }
}

pub(super) fn family_descriptors(family: &str) -> Descriptors {
    let family = CFString::from_str(family);
    // SAFETY: the dictionary maps the documented family-name key to a string.
    unsafe {
        matching_descriptors(
            &CFDictionary::<CFString, CFString>::from_slices(
                &[kCTFontFamilyNameAttribute],
                &[&family],
            ),
            None,
        )
    }
}

/// Matches installed faces against `attributes`. Faces must match every attribute named in
/// `mandatory` exactly; Core Text may relax the others.
///
/// # Safety
///
/// Each key must be a Core Text descriptor attribute and its value must have that key's type.
/// `mandatory` must contain only such keys.
unsafe fn matching_descriptors<V: Type>(
    attributes: &CFDictionary<CFString, V>,
    mandatory: Option<&CFSet>,
) -> Descriptors {
    // SAFETY: the caller guarantees the attribute types and keys, and both collections are
    // retained throughout the call. Matching returns an immutable array of CTFontDescriptor
    // objects.
    unsafe {
        CTFontDescriptor::with_attributes(attributes.as_opaque())
            .matching_font_descriptors(mandatory)
            .map(|list| CFRetained::cast_unchecked(list))
    }
}
