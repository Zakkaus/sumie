use sumie_core::mouse::{Button, MouseEvent, MousePhase};
use sumie_core::{CellPosition, KeyModifiers, Pane, PaneCommand, PaneEffect};

use super::{close, ready_pane, wait_for_line};
use crate::pane::request_environment;

fn left_at(phase: MousePhase, column: u16, y: f32) -> PaneCommand<'static> {
    PaneCommand::Mouse(MouseEvent {
        phase,
        cell: CellPosition { row: 0, column },
        pixel: [f32::from(column) * 12.0, y],
        over_grid: y >= 0.0,
        modifiers: KeyModifiers::default(),
        link: false,
    })
}

/// Under mouse tracking a plain drag selects in sumie, but the program owns the text that
/// scrolls in, so scrolling the wheel or dragging above the grid hands the drag over.
#[test]
fn scrolling_a_selection_drag_hands_it_to_the_program() {
    use MousePhase::{Motion, Press, Release, Wheel};
    use sumie_core::mouse::SelectStep::{Clear, DragFrom};

    let reports = concat!(
        // The wheel: the held-back press, a drag to the pointer and the notch.
        "\x1b[<0;1;1M\x1b[<32;2;1M\x1b[<64;2;1M\x1b[<32;3;1M\x1b[<0;3;1m",
        // Above the grid: the press and a drag clamped to the first row.
        "\x1b[<0;1;1M\x1b[<32;3;1M\x1b[<0;3;1m",
    );
    let mut pane = ready_pane(
        &format!(
            "stty -echo; printf '\\033[?1002;1006hREADY\\n'; IFS= read -r reports; \
             [ \"$reports\" = \"$(printf '{}')\" ] && echo MATCH; exec cat",
            reports.replace('\x1b', "\\033")
        ),
        &request_environment(),
    );
    let left = Button::Left;
    let steps = [
        (Press(left, 0), 0, 0.0, "none"),
        (Motion, 1, 0.0, "select"),
        (Wheel(-120.0), 1, 0.0, "clear"),
        (Motion, 2, 0.0, "none"),
        (Release(left), 2, 0.0, "none"),
        (Press(left, 0), 0, 0.0, "none"),
        (Motion, 1, 0.0, "select"),
        (Motion, 2, -1.0, "clear"),
        (Release(left), 2, -1.0, "none"),
    ];
    let origin = CellPosition { row: 0, column: 0 };
    for (step, (phase, column, y, expected)) in steps.into_iter().enumerate() {
        let effect = match pane.command(left_at(phase, column, y)).unwrap() {
            PaneEffect::None => "none",
            PaneEffect::Select(DragFrom(p)) if p == origin => "select",
            PaneEffect::Select(Clear) => "clear",
            _ => "other",
        };
        assert_eq!(effect, expected, "step {step}");
    }

    pane.command(PaneCommand::Text(b"\n")).unwrap();
    assert!(pane.pty.flush_input().unwrap());
    wait_for_line(&mut pane, "MATCH");
    close(pane);
}
