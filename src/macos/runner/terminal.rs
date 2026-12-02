//! The terminal driver under the runner's controller: pings, typed text, window steps and
//! counters, and one line per present for the frame-slot checks. For the close and Quit
//! checks it also requests Quit, injects a fatal error or a stalled main thread, opens a second
//! window with Cmd+N, and closes a window and opens the next in one process (`cycle`, then
//! `open`). Commands go to the newest open window.

use std::{
    env,
    ops::ControlFlow,
    thread,
    time::{Duration, Instant},
};

use sumie_macos::{
    Event, Platform, WindowContext, WindowId,
    runner::{self as native, Command},
};

use super::super::driver::{Driver, Open, State, Windows, release_on_panic};
use crate::{Result, capture};

/// The probe window's size in points: small enough to drag on the smallest panel.
const SIZE: [u32; 2] = [640, 400];
/// How long a report waits for the session; the driver starts it by its first-result
/// deadline, so only a stuck start runs out.
const REPORT_WAIT: Duration = Duration::from_secs(5);
/// How long `stall` blocks the main thread: well past every drain deadline.
const STALL: Duration = Duration::from_secs(60);

/// What the controller asked for besides the driver's own state.
#[derive(Default)]
struct Control {
    /// Set while a report waits for the session.
    report: Option<Instant>,
    /// The window a `cycle` closes; once it is drained the runner stays in the process, and
    /// `open` shows the next window.
    cycle: Option<WindowId>,
    cycles: u64,
    /// Each named window and its latest present count.
    windows: Vec<(WindowId, u64)>,
    /// Injected input-method events, reported once the batch that carries them is delivered.
    injected: Vec<String>,
}

pub(in crate::macos) fn run(mut capture: capture::Options) -> Result<()> {
    let readback = env::var_os("SUMIE_MACOS_CI_READBACK").is_some();
    capture.readback = readback;
    let mut first = Some(capture);
    let mut control = Control::default();
    let mut windows = Windows::new(false)?;
    let started = Instant::now();
    let result = native::run(|context, bridges, target, event| {
        release_on_panic(&mut windows, |windows| {
            let mut flow = match event {
                Event::Resumed | Event::RunnerCommand(Command::Open) => {
                    let capture = first.take().unwrap_or(capture::Options {
                        readback,
                        ..capture::Options::default()
                    });
                    windows.open(bridges, Platform::create(context, "sumie", SIZE)?, capture)?;
                    name_windows(windows, &mut control, started);
                    return Ok(ControlFlow::Continue(()));
                }
                Event::RunnerCommand(Command::FailTwice) => {
                    let _ = windows.settle(context, Err("injected fault".into()))?;
                    windows.settle(context, Err("second injected fault".into()))?
                }
                Event::RunnerCommand(command) => {
                    let result = self::command(windows, context, command, &mut control, readback);
                    windows.settle(context, result.map(ControlFlow::Continue))?
                }
                event => {
                    if matches!(event, Event::Quit(_)) {
                        control.cycle = None;
                    }
                    let delivered = matches!(event, Event::AboutToWait);
                    match &event {
                        Event::Focused(focused) => println!("runner focused {focused}"),
                        Event::Ime(ime) => println!("runner ime {}", native::describe(ime)),
                        Event::Occluded(occluded) => println!("runner occluded {occluded}"),
                        Event::Resized => println!("runner resized"),
                        _ => (),
                    }
                    let flow = windows.handle(context, bridges, target, event)?;
                    if delivered {
                        for injected in control.injected.drain(..) {
                            println!("runner injected {injected}");
                        }
                    }
                    name_windows(windows, &mut control, started);
                    report_presents(windows, started, &mut control.windows);
                    let pending = pending_report(windows, &mut control.report);
                    windows.settle(context, pending.map(|()| flow))?
                }
            };
            if let Some(id) = control.cycle
                && !windows.contains(id)
            {
                control.cycle = None;
                if flow.is_break() {
                    windows.reset();
                    flow = ControlFlow::Continue(());
                }
                control.cycles += 1;
                println!("runner cycled {}", control.cycles);
            }
            Ok(flow)
        })
    });
    // winit cannot close a window after its loop ended.
    let alive = windows
        .drivers
        .iter()
        .filter(|(_, d)| d.has_window())
        .count();
    println!("runner windows after the loop {alive}");
    result?;
    println!("runner dropped");
    Ok(())
}

/// The newest window that has not started closing.
fn newest(windows: &mut Windows) -> Option<(WindowId, &mut Open)> {
    windows
        .drivers
        .iter_mut()
        .rev()
        .find_map(|(id, driver)| match &mut driver.state {
            State::Open(open) => Some((*id, &mut **open)),
            _ => None,
        })
}

/// Name each new window for the controller, keep terminal titles off it, and report it; report
/// each window that is gone.
fn name_windows(windows: &mut Windows, control: &mut Control, started: Instant) {
    control.windows.retain(|(id, _)| {
        let open = windows.drivers.iter().any(|(window, _)| window == id);
        if !open {
            println!("runner gone");
        }
        open
    });
    for (id, driver) in &mut windows.drivers {
        let State::Open(open) = &mut driver.state else {
            continue;
        };
        if control.windows.iter().any(|(named, _)| named == id) {
            continue;
        }
        control.windows.push((*id, 0));
        native::name_window(open.window.platform());
        open.window.fixed_title = true;
        println!(
            "runner window {} {}",
            started.elapsed().as_nanos(),
            open.window.refresh().as_nanos()
        );
    }
}

/// The key a person presses to answer the close confirmation: `y` confirms, Return cancels.
fn close_answer(yes: bool) -> Event {
    use sumie_core::{KeyAction, KeyCode, PhysicalKey};
    let (code, symbol) = if yes {
        (KeyCode::KeyY, sumie_macos::Symbol::Character('y'))
    } else {
        (KeyCode::Enter, sumie_macos::Symbol::Enter)
    };
    Event::Key(sumie_macos::Key {
        physical: PhysicalKey::Code(code),
        symbol,
        text: None,
        modifiers: sumie_core::KeyModifiers::default(),
        action: KeyAction::Press,
    })
}

/// Cmd+N, the new-window shortcut.
fn new_window() -> Event {
    use sumie_core::{KeyAction, KeyCode, KeyModifiers, PhysicalKey};
    Event::Key(sumie_macos::Key {
        physical: PhysicalKey::Code(KeyCode::KeyN),
        symbol: sumie_macos::Symbol::Character('n'),
        text: Some("n".into()),
        modifiers: KeyModifiers {
            super_key: true,
            ..KeyModifiers::default()
        },
        action: KeyAction::Press,
    })
}

fn command(
    windows: &mut Windows,
    context: &WindowContext,
    command: Command,
    control: &mut Control,
    readback: bool,
) -> Result<()> {
    match command {
        Command::Ping(sequence) => println!("runner ack {sequence}"),
        Command::RequestQuit(quit) => native::request_quit(context, quit),
        Command::Fail => return Err("injected fault".into()),
        Command::Stall => {
            // A watchdog must exit even when logging cannot acquire stderr.
            let _stderr = std::io::stderr().lock();
            println!("runner stalling");
            thread::sleep(STALL);
        }
        command => {
            let Some((id, open)) = newest(windows) else {
                return Err("the terminal window is not open".into());
            };
            match command {
                Command::Close | Command::Cycle => {
                    control.cycle = (command == Command::Cycle).then_some(id);
                    if !native::perform_close(open.window.platform()) {
                        return Err("the terminal window is missing at close".into());
                    }
                }
                command => open_command(open, context, command, control, readback)?,
            }
        }
    }
    Ok(())
}

/// A command for the open window and its session.
fn open_command(
    open: &mut Open,
    context: &WindowContext,
    command: Command,
    control: &mut Control,
    readback: bool,
) -> Result<()> {
    match command {
        Command::Type(text) => open.window.commit_text(text),
        Command::CloseAnswer(yes) => open.window.queue(close_answer(yes)),
        Command::NewWindow => open.window.queue(new_window()),
        Command::NewWindowTwice => {
            open.window.queue(new_window());
            open.window.queue(new_window());
        }
        Command::NewWindowClose => {
            open.window.queue(new_window());
            open.window.queue(Event::CloseRequested);
        }
        Command::Capture(dir) => {
            if !readback {
                return Err("capture needs SUMIE_MACOS_CI_READBACK".into());
            }
            let app = open.app.as_mut().ok_or("the session has not started")?;
            app.capture_frames(dir);
            println!("runner capture {}", app.gpu().present_count());
        }
        Command::Geometry => print_geometry(open)?,
        Command::Cells(row) => {
            let cells = open
                .app
                .as_ref()
                .and_then(|app| app.snapshot_cells(row.into()));
            println!("runner cells {row} {}", cells.as_deref().unwrap_or("-"));
        }
        Command::Report => {
            if !print_report(open)? {
                control
                    .report
                    .get_or_insert_with(|| Instant::now() + REPORT_WAIT);
            }
        }
        Command::Step(step) => native::step(context, open.window.platform(), step)?,
        Command::Key(key) => println!("runner posted key {}", native::post_key(key)),
        Command::ImeAllowed(enabled) => open.window.set_ime(enabled),
        Command::InjectIme(ime) => {
            control.injected.push(native::describe(&ime));
            open.window.ime(ime);
        }
        Command::SearchThenPreedit(text) => {
            control.injected.push("search".into());
            open.window.search_then_preedit(text);
        }
        Command::Overlay => {
            let preedit = open.app.as_ref().and_then(|app| app.preedit());
            let (length, cursor) = preedit
                .filter(|(text, _)| !text.is_empty())
                .map_or((0, None), |(text, cursor)| (text.len(), cursor));
            let (start, end) = cursor.map_or(("-".into(), "-".into()), |(start, end)| {
                (start.to_string(), end.to_string())
            });
            println!(
                "runner overlay {length} {start} {end} {}",
                open.window.generation()
            );
        }
        Command::InputSource => println!(
            "runner source {}",
            sumie_macos::Platform::input_source().unwrap_or_else(|| "-".into())
        ),
        Command::Mouse(mouse) => {
            let scale = open.window.platform().scale();
            let point = open
                .app
                .as_ref()
                .and_then(|app| app.cell_center(mouse.cell))
                .map(|backing| backing.map(|px| px / scale));
            let posted = point.is_some_and(|point| native::post_mouse(mouse, point));
            println!("runner posted mouse {posted}");
        }
        _ => return Err("unexpected runner controller command".into()),
    }
    Ok(())
}

/// Print the window's device size, then the focused pane's grid origin and cell size, in
/// device pixels.
fn print_geometry(open: &Open) -> Result<()> {
    let [width, height] = open.window.platform().device_size();
    let corners = open
        .app
        .as_ref()
        .and_then(|app| Some([app.cell_center([0, 0])?, app.cell_center([1, 1])?]));
    let Some([first, next]) = corners else {
        return Err("no pane shows for the geometry".into());
    };
    let cell = [next[0] - first[0], next[1] - first[1]];
    println!(
        "runner geometry {width} {height} {} {} {} {}",
        first[0] - cell[0] / 2.0,
        first[1] - cell[1] / 2.0,
        cell[0],
        cell[1],
    );
    Ok(())
}

/// Print the counters and the focused pane's shell state once the session exists; returns
/// whether it did. The OSC 7 URI is last, `-` before the shell reports one.
fn print_report(open: &Open) -> Result<bool> {
    let Some(app) = &open.app else {
        return Ok(false);
    };
    let Some((prompt, pwd)) = app.shell_state()? else {
        return Ok(false);
    };
    let gpu = app.gpu();
    let stats = open.window.stats;
    let [columns, rows] = app.snapshot_grid().unwrap_or_default();
    println!(
        "runner report {} {} {} {} {} {columns} {rows} {} {} {}",
        gpu.present_count(),
        gpu.configures.0,
        gpu.configures.1,
        stats.deferred_configures,
        stats.timeouts,
        u8::from(app.banner().is_some()),
        u8::from(prompt),
        if pwd.is_empty() { "-" } else { &pwd },
    );
    Ok(true)
}

/// Answer a report that waited for the session, or fail once it waited too long.
fn pending_report(windows: &mut Windows, report: &mut Option<Instant>) -> Result<()> {
    let Some(until) = *report else {
        return Ok(());
    };
    if let Some((_, open)) = newest(windows)
        && print_report(open)?
    {
        *report = None;
    } else if Instant::now() >= until {
        return Err(format!("the session did not start within {REPORT_WAIT:?} of a report").into());
    }
    Ok(())
}

/// Print each window's new presents; its first is also a `runner first` line.
fn report_presents(windows: &Windows, started: Instant, counts: &mut [(WindowId, u64)]) {
    for (id, presented) in counts {
        let Some(app) = windows
            .drivers
            .iter()
            .find_map(|(window, driver)| (window == id).then_some(driver))
            .and_then(Driver::app)
        else {
            continue;
        };
        let count = app.gpu().present_count();
        if count != *presented {
            *presented = count;
            let at = started.elapsed().as_nanos();
            if count == 1 {
                println!("runner first {at}");
            }
            println!("runner present {count} {at}");
        }
    }
}
