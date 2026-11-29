use crate::Terminal;

#[test]
fn size_and_color_scheme_queries_get_replies() {
    let mut terminal = Terminal::new(80, 24).unwrap();
    terminal.resize_pixels(80, 24, [9, 18]).unwrap();
    terminal
        .set_colors([255; 3], [0x12, 0x34, 0x56], None, &[[0; 3]; 16])
        .unwrap();
    for (output, reply) in [
        (&b"\x1b[14t"[..], &b"\x1b[4;432;720t"[..]),
        (b"\x1b[18t", b"\x1b[8;24;80t"),
        (b"\x1b[?996n", b"\x1b[?997;1n"),
        (b"\x1b]11;#f0f0e0\x07\x1b[?996n", b"\x1b[?997;2n"),
        (b"\x1b]111\x07\x1b[?996n", b"\x1b[?997;1n"),
    ] {
        terminal.write(output);
        let mut replies = Vec::new();
        terminal.drain_replies(|bytes| replies.extend_from_slice(bytes));
        assert_eq!(
            replies.escape_ascii().to_string(),
            reply.escape_ascii().to_string(),
            "{}",
            output.escape_ascii()
        );
    }
    terminal.resize_pixels(40, 10, [9, 18]).unwrap();
    terminal.write(b"\x1b[18t");
    let mut replies = Vec::new();
    terminal.drain_replies(|bytes| replies.extend_from_slice(bytes));
    assert_eq!(replies, b"\x1b[8;10;40t");
}

#[test]
fn size_queries_wait_for_a_cell_size() {
    let mut terminal = Terminal::new(80, 24).unwrap();
    for output in [&b"\x1b[14t"[..], b"\x1b[16t", b"\x1b[18t"] {
        terminal.write(output);
        let mut replies = Vec::new();
        terminal.drain_replies(|bytes| replies.extend_from_slice(bytes));
        assert!(
            replies.is_empty(),
            "{} got {}",
            output.escape_ascii(),
            replies.escape_ascii()
        );
    }
    terminal.resize_pixels(80, 24, [9, 18]).unwrap();
    terminal.write(b"\x1b[16t");
    let mut replies = Vec::new();
    terminal.drain_replies(|bytes| replies.extend_from_slice(bytes));
    assert_eq!(replies, b"\x1b[6;18;9t");
}

#[test]
fn identity_and_device_attribute_queries_get_replies() {
    let mut terminal = Terminal::new(80, 24).unwrap();
    terminal
        .set_identity("sumie 9.8.7", b"xterm-sumie")
        .unwrap();
    for (output, reply) in [
        (&b"\x1b[>q"[..], &b"\x1bP>|sumie 9.8.7\x1b\\"[..]),
        // XTGETTCAP TN is the TERM name; RGB reports 8 bits per channel.
        (
            b"\x1bP+q544e\x1b\\",
            b"\x1bP1+r544E=787465726D2D73756D6965\x1b\\",
        ),
        (b"\x1bP+q524742\x1b\\", b"\x1bP1+r524742=38\x1b\\"),
        // DA1 is VT220 with ANSI color and no sixel (4); DA2 is type, firmware, ROM.
        (b"\x1b[c", b"\x1b[?62;22c"),
        (b"\x1b[>c", b"\x1b[>1;0;0c"),
        // A kitty graphics query is answered before the DA1 sent after it.
        (
            b"\x1b_Ga=q,i=7,f=24,s=1,v=1;ESIz\x1b\\\x1b[c",
            b"\x1b_Gi=7;OK\x1b\\\x1b[?62;22c",
        ),
    ] {
        terminal.write(output);
        let mut replies = Vec::new();
        terminal.drain_replies(|bytes| replies.extend_from_slice(bytes));
        assert_eq!(
            replies.escape_ascii().to_string(),
            reply.escape_ascii().to_string(),
            "{}",
            output.escape_ascii()
        );
    }
}

#[test]
fn new_colors_notify_only_under_mode_2031() {
    let mut terminal = Terminal::new(80, 24).unwrap();
    let recolor = |terminal: &mut Terminal, background| {
        terminal
            .set_colors([0; 3], background, None, &[[0; 3]; 16])
            .unwrap();
        let mut replies = Vec::new();
        terminal.drain_replies(|bytes| replies.extend_from_slice(bytes));
        replies.escape_ascii().to_string()
    };
    assert_eq!(recolor(&mut terminal, [0xf0; 3]), "");
    terminal.write(b"\x1b[?2031h");
    assert_eq!(recolor(&mut terminal, [0xf0; 3]), "");
    assert_eq!(recolor(&mut terminal, [0xe0; 3]), "");
    assert_eq!(recolor(&mut terminal, [0x12; 3]), "\\x1b[?997;1n");
    assert_eq!(recolor(&mut terminal, [0x20; 3]), "");
    assert_eq!(recolor(&mut terminal, [0xf0; 3]), "\\x1b[?997;2n");
    terminal.write(b"\x1b[?2031l");
    assert_eq!(recolor(&mut terminal, [0x12; 3]), "");
}
