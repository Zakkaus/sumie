use super::*;

fn left_at(phase: MousePhase, column: u16, y: f32) -> MouseEvent {
    MouseEvent {
        phase,
        cell: CellPosition { row: 0, column },
        pixel: [f32::from(column) * 10.0, y],
        over_grid: (0.0..100.0).contains(&y),
        modifiers: KeyModifiers::default(),
        link: false,
    }
}

#[test]
fn only_leaving_the_rows_or_the_wheel_hands_a_tracked_selection_over() {
    use MousePhase::{Motion, Press, Release, Wheel};
    let drag = Dispatch::Select(SelectStep::Drag(SelectionUnit::Cell));
    // Mode 1000 tracks presses but takes no drag, so the selection stays in sumie.
    for (tracking, drags) in [(true, true), (true, false), (false, false)] {
        let modes = MouseModes {
            tracking,
            alternate: false,
            alternate_scroll: false,
        };
        let mut state = MouseState::new(Platform::Linux);
        state.set_grid_height(100.0);
        state.set_program_drags(drags);
        let press = left_at(Press(Button::Left, 0), 0, 50.0);
        let begin = if tracking {
            Dispatch::Ignore
        } else {
            Dispatch::Select(SelectStep::Begin(SelectionUnit::Cell))
        };
        assert_eq!(state.dispatch(press, modes), begin);
        let first = if tracking {
            Dispatch::Select(SelectStep::DragFrom(press.cell))
        } else {
            drag
        };
        assert_eq!(state.dispatch(left_at(Motion, 1, 50.0), modes), first);
        // The last pixel row and the padding beside the grid keep selecting.
        assert_eq!(state.dispatch(left_at(Motion, 2, 99.9), modes), drag);
        let beside = MouseEvent {
            over_grid: false,
            ..left_at(Motion, 3, 50.0)
        };
        assert_eq!(state.dispatch(beside, modes), drag);
        let below = state.dispatch(left_at(Motion, 4, 100.0), modes);
        let wheel = state.dispatch(left_at(Wheel(120.0), 4, 100.0), modes);
        if drags {
            assert_eq!(below, Dispatch::HandOver { press, steps: 0 });
            assert_eq!(wheel, Dispatch::Wheel(WheelRoute::Report, 1));
            let release = state.dispatch(left_at(Release(Button::Left), 4, 100.0), modes);
            assert_eq!(release, Dispatch::Release(Button::Left));
        } else {
            assert_eq!(below, drag);
            let route = if tracking {
                Dispatch::Wheel(WheelRoute::Report, 1)
            } else {
                Dispatch::Wheel(WheelRoute::History, 3)
            };
            assert_eq!(wheel, route);
        }
    }
}
