use sumie_core::splits::Rect;

use super::{LinkHighlight, focus, snapshot, view};

#[test]
fn osc8_target_is_drawn_in_the_banner_row() {
    let mut view = view();
    let rect = Rect {
        width: 20 * view.cell[0] + 2 * view.pane_padding()[0],
        ..view.content_rect()
    };
    let snapshot = snapshot(&view, rect);
    let mut draw = |target, banner| {
        view.begin_frame([], snapshot.background);
        let link = LinkHighlight {
            target,
            ..LinkHighlight::default()
        };
        view.build_pane(rect, &snapshot, None, link, banner, focus(1, true));
        view.end_frame(false);
        let draw = view.draw_list(false);
        (draw.backgrounds[0], draw.glyphs.to_vec())
    };
    let preview = draw(Some("https://long-user-name@actual.test/a@b"), None);
    assert_eq!(preview.0[..3], snapshot.foreground);
    assert_ne!(preview.1, []);
    assert_eq!(preview, draw(None, Some("…actual.test")));
    assert_eq!(
        draw(Some("https://actual.test"), None),
        draw(None, Some("https://actual.test")),
    );
    assert_eq!(
        draw(Some(r"https://actual.test\segment@other.test/path"), None),
        draw(None, Some("https://actual.test…")),
    );
    let (background, glyphs) = draw(None, None);
    assert_eq!(background[..3], snapshot.background);
    assert_eq!(glyphs, []);
}

#[test]
fn banner_row_covers_terminal_with_opaque_terminal_colors() {
    let mut view = view();
    let rect = view.content_rect();
    let mut snap = snapshot(&view, rect);
    snap.foreground = [255, 0, 0];
    view.set_background(96, None);
    view.begin_frame([], snap.background);
    view.build_pane(
        rect,
        &snap,
        None,
        LinkHighlight::default(),
        Some("Close? y · Enter/Esc/n"),
        focus(0, true),
    );
    view.end_frame(false);
    let draw = view.frame(false, |_| None).panes.next().unwrap().draw;
    let row = &draw.backgrounds[..usize::from(view.pane_size(rect).cols)];
    assert!(row.iter().all(|&bg| bg == [255, 0, 0, 255]));
    assert!(
        draw.glyphs
            .iter()
            .any(|glyph| glyph.color == super::super::rgba(snap.background))
    );
}

#[test]
fn a_missing_font_family_shows_its_substitute_until_a_reload_resolves_it() {
    use sumie_config::Config;

    use super::{FontSettings, View};
    use crate::reload::font_substitute;

    let dir = std::env::temp_dir().join(format!("sumie-font-substitute-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("sumie.toml");
    std::fs::write(
        &path,
        "language = 'en'\n[font]\nfamily = 'Sumie Missing Family'\n",
    )
    .unwrap();
    let missing = sumie_config::load(&path);
    std::fs::remove_dir_all(&dir).unwrap();
    let missing = missing.unwrap();
    let default = Config::default();

    assert_eq!(font_substitute(&view(), &default), None);
    let font = FontSettings::from_config(missing.font.clone()).unwrap();
    let mut view = View::new(150, [800, 500], [1000, 625], font, &missing.colors, [0, 0]).unwrap();
    let (_, used) = view.font_substitute().unwrap();
    let expected =
        format!("sumie.toml:3: Font \"Sumie Missing Family\" is not installed; using {used}.");
    assert_eq!(font_substitute(&view, &missing), Some(expected));
    view.set_font(default.font.clone()).unwrap();
    assert_eq!(font_substitute(&view, &default), None);
}
