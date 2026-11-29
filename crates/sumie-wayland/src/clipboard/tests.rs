use super::{Event, PasteQueue, VecDeque, clipboard_text, text_mime};

#[test]
fn paste_results_keep_request_order_after_failure() {
    let mut queue = PasteQueue::default();
    let mut events = VecDeque::new();
    let [first, failed, last] = [(); 3].map(|()| {
        let sequence = queue.next_sequence();
        queue.push(());
        sequence
    });
    queue.finish(
        last,
        Some(Event::FileUriList {
            data: b"file:///third".to_vec(),
            generation: 2,
        }),
        &mut events,
    );
    assert!(events.is_empty());
    queue.finish(
        first,
        Some(Event::ClipboardText {
            text: "first".into(),
            generation: 0,
        }),
        &mut events,
    );
    assert!(matches!(
        events.pop_front(),
        Some(Event::ClipboardText { text, generation: 0 }) if text == "first"
    ));
    assert!(events.is_empty());
    queue.finish(failed, None, &mut events);
    assert!(matches!(
        events.pop_front(),
        Some(Event::FileUriList { data, generation: 2 }) if data == b"file:///third"
    ));
    assert!(events.is_empty());
}

#[test]
fn empty_mime_list_is_unknown_not_unsupported() {
    assert_eq!(text_mime(&[]), Some("text/plain;charset=utf-8"));
    assert_eq!(text_mime(&["image/png".into()]), None);
}

#[test]
fn an_empty_or_invalid_read_pastes_nothing() {
    assert_eq!(clipboard_text(Vec::new()), None);
    assert_eq!(clipboard_text(vec![0xff]), None);
    assert_eq!(clipboard_text(b"x".to_vec()).as_deref(), Some("x"));
}
