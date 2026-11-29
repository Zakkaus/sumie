use super::*;

#[test]
fn missing_truncation_glyph_tries_dots_then_omits_the_suffix() {
    const MISSING: &str = "\u{10ffff}";
    let mut font = FontSystem::new(LABEL_FAMILY, LABEL_PX, 1.0, FontOptions::default()).unwrap();
    let mut dots = TextRun::default();
    font.shape_text_into("...".graphemes(true), &mut dots)
        .unwrap();

    for (fallback, width, glyphs) in [("...", dots.width(), dots.glyphs.len()), (MISSING, 0, 0)] {
        let suffix = shape_truncation_suffix(&mut font, [MISSING, fallback]);
        assert_eq!((suffix.width(), suffix.glyphs.len()), (width, glyphs));
    }
}

#[test]
fn cjk_and_combining_titles_truncate_at_whole_clusters() {
    let mut font = FontSystem::new(LABEL_FAMILY, LABEL_PX, 1.0, FontOptions::default()).unwrap();
    let ellipsis = shape_truncation_suffix(&mut font, ["…", "..."]);
    for (cluster, count) in [("中", 12), ("q\u{301}\u{323}", 16)] {
        let (mut one, mut run) = (TextRun::default(), TextRun::default());
        font.shape_text_into(std::iter::once(cluster), &mut one)
            .unwrap();
        let title = cluster.repeat(count);
        font.shape_text_into(title.graphemes(true), &mut run)
            .unwrap();
        let width = run.width() / 2;
        let (prefix, suffix, shown) = run.fit(width, &ellipsis);
        assert!(
            suffix.is_some() && shown <= width,
            "{cluster}: {shown} > {width}"
        );
        let per = one.glyphs.len();
        assert!(
            !prefix.is_empty() && prefix.len() % per == 0,
            "{cluster}: split cluster"
        );
    }
}

#[test]
fn wrapped_title_marks_the_last_visible_line_as_incomplete() {
    let mut font = FontSystem::new(LABEL_FAMILY, LABEL_PX, 1.0, FontOptions::default()).unwrap();
    let suffix = shape_truncation_suffix(&mut font, ["…", "..."]);
    let mut short = TextRun::default();
    font.shape_text_into("XXXX".graphemes(true), &mut short)
        .unwrap();
    let mut long = TextRun::default();
    font.shape_text_into("XXXXXXXX".graphemes(true), &mut long)
        .unwrap();
    let width = short.width();
    let mut clipped = long.wrapped_lines(width, 1, &suffix);
    let (ink, _, ellipsis) = clipped.next().unwrap();
    assert!(ink.len() < short.glyphs.len());
    assert!(ellipsis.is_some_and(|x| x.cast_unsigned() + suffix.width() <= width));
    assert!(clipped.next().is_none());
    let (_, _, suffix_x) = short.wrapped_lines(width, 1, &suffix).next().unwrap();
    assert!(suffix_x.is_none());
}

#[test]
fn tooltip_atlas_reset_keeps_tab_digits_and_labels_intact() {
    let mut paint = TabPaint::new(240).unwrap();
    paint.font.set_atlas_limit(128);
    let mut errors = FontErrors::default();
    let bg = [17, 21, 30];
    let theme = super::super::palette_for_background(bg);
    let bg = [bg[0], bg[1], bg[2], 255];
    let palette = TabPalette::new(bg, [200; 4], [160; 4], [120; 4]);
    let mut title = "X".repeat(70);
    let prefix = title.len();
    let mut original = None;
    for tail in '!'..='~' {
        title.truncate(prefix);
        title.extend(std::iter::repeat_n(tail, 34));
        paint.measure(
            2,
            1,
            [(&*title, false, None), ("sh", false, None)].into_iter(),
            &mut errors,
        );
        let size = [640, 255];
        let layout = TabLayout::new(size, 240, 1, &paint.measurements).unwrap();
        let generation = paint.font.atlas_resets();
        paint.build(
            TabPlacement {
                layout,
                size,
                active: 1,
                hover: Some(TabHit::Tab(0)),
                tooltip: Some(0),
            },
            palette,
            theme,
            &mut errors,
        );
        let Some((start, _)) = paint.overlay_text else {
            panic!("missing tooltip at {tail}")
        };
        let ink = strip_ink(&paint, start);
        if paint.font.atlas_resets() != generation {
            assert_eq!(
                &ink,
                original.as_ref().unwrap(),
                "atlas reset changed tab ink"
            );
            return;
        }
        original.get_or_insert(ink);
    }
    panic!("fixture did not reset the atlas");
}

fn strip_ink(paint: &TabPaint, end: usize) -> Vec<u8> {
    let atlas = paint.font.atlas();
    let stride = atlas.dimensions()[0] as usize;
    let mut result = Vec::new();
    for glyph in &paint.glyphs.quads[..end] {
        let [x, y] = glyph.atlas.origin.map(|n| n as usize);
        let [width, height] = glyph.atlas.size.map(|n| n as usize);
        for row in y..y + height {
            let start = row * stride + x;
            result.extend_from_slice(&atlas.pixels()[start..start + width]);
        }
    }
    result
}
