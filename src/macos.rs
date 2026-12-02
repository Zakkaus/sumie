//! Runs the terminal driver in the `AppKit` window, or, with `macos-ci`, a runner scenario.

use sumie_macos::Platform;

use crate::{Result, capture, frame_window::FrameWindow};

mod driver;
pub(crate) mod login;
mod pasteboard;
mod reload;
mod reveal;
#[cfg(feature = "macos-ci")]
mod runner;
mod sources;
mod surface;
mod window;
pub(crate) use pasteboard::{CHILD_ARG as PASTEBOARD_ARG, run_child as run_pasteboard};
pub(crate) use reload::{CHILD_ARG as CONFIG_WATCH_ARG, watch_child as run_config_watch};

impl FrameWindow for Platform {
    fn frame_slot_available(&self) -> bool {
        !self.device_size().contains(&0)
    }

    fn arm_frame_callback(&mut self) {
        self.before_present();
    }
}

pub(crate) fn run(options: capture::Options) -> Result<()> {
    #[cfg(feature = "macos-ci")]
    exit_on_panic();
    #[cfg(feature = "macos-ci")]
    if let Some(mode) = runner::Mode::from_env()? {
        return runner::run(mode, options);
    }
    driver::run(options)
}

/// A check build exits 101 after reporting a panic, instead of aborting: a panic in an `AppKit`
/// callback cannot unwind, and the abort would leave a crash dialog on the desktop that runs
/// the checks.
#[cfg(feature = "macos-ci")]
fn exit_on_panic() {
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        report(info);
        std::process::exit(101);
    }));
}
