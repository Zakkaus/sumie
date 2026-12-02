//! The window's readiness watches, delegated to the bridge.

use std::os::fd::BorrowedFd;

use super::MacWindow;
use crate::{
    Result,
    platform::{ExitWatches, PaneWatches, Ready},
};

impl ExitWatches for MacWindow {
    fn take_exit_ready(&mut self, id: u64) -> bool {
        self.watches.take_exit_ready(id)
    }

    fn unregister(&mut self, id: u64) {
        self.watches.unregister(id);
    }
}

impl PaneWatches for MacWindow {
    fn register_pane(
        &mut self,
        id: u64,
        output: BorrowedFd<'_>,
        exit: BorrowedFd<'_>,
    ) -> Result<()> {
        self.watches.register_pane(id, output, exit)
    }

    fn take_ready(&mut self, id: u64) -> Ready {
        self.watches.take_ready(id)
    }

    fn watch_input(&mut self, id: u64, fd: Option<BorrowedFd<'_>>) -> Result<()> {
        self.watches.watch_input(id, fd)
    }

    fn stop_output(&mut self, id: u64) {
        self.watches.stop_output(id);
    }

    fn stop_exit(&mut self, id: u64) {
        self.watches.stop_exit(id);
    }

    fn watch_blink(&mut self, id: u64, enabled: bool) -> Result<()> {
        self.watches.watch_blink(id, enabled)
    }

    fn reset_blink(&mut self, id: u64) {
        self.watches.reset_blink(id);
    }

    fn cursor_hidden(&self, id: u64) -> bool {
        self.watches.cursor_hidden(id)
    }

    fn retire_pane(&mut self, id: u64) {
        self.watches.retire_pane(id);
    }
}
