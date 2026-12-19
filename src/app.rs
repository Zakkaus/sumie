mod animation;
pub(crate) use animation::Wake;
mod directory;
mod first_run;
pub(crate) use first_run::write_starter;
mod frame_log;
mod frame_steps;
pub(crate) use frame_steps::App;
mod highlights;
mod lifetime;
mod links;
#[cfg(target_os = "linux")]
pub(crate) mod new_window;
mod notices;
mod pane_input;
mod pane_layout;
mod scroll;
mod search;
mod tabs;
mod viewer;
mod window_events;

use std::time::{Duration, Instant};

use sumie_config::Language;
use sumie_core::{
    CellPosition, CellRange, Pane, PaneCommand, PaneEffect, Selection, SelectionPoint, WindowTabs,
    mouse::{SelectStep, SelectionUnit},
    notify::{Gate, Progress},
    splits::{Layout, Rect, SplitTree},
};
use sumie_render::{SurfaceError, SurfaceFrame};
use sumie_vt::{GridAnchor, Snapshot};

use crate::{
    Result, capture,
    gpu::Gpu,
    input,
    pane::LocalPane,
    platform::{PaneWatches, WindowOps},
    view::{FontSettings, PaneFocus, View},
};

const FRAME_RETRY_DELAY: Duration = Duration::from_millis(50);
const PASTE_NOTICE_TIME: Duration = Duration::from_secs(3);

pub(crate) enum DrawTarget<'a> {
    Gpu(&'a mut Gpu),
    #[cfg(test)]
    Frame(SurfaceFrame),
}

impl<'a> From<&'a mut Gpu> for DrawTarget<'a> {
    fn from(gpu: &'a mut Gpu) -> Self {
        Self::Gpu(gpu)
    }
}

#[cfg(test)]
impl<'a> From<&'a mut SurfaceFrame> for DrawTarget<'a> {
    fn from(frame: &'a mut SurfaceFrame) -> Self {
        Self::Frame(*frame)
    }
}

impl DrawTarget<'_> {
    fn with_gpu<T>(&mut self, without_surface: T, f: impl FnOnce(&mut Gpu) -> T) -> T {
        match self {
            Self::Gpu(gpu) => {
                drop(without_surface);
                f(gpu)
            }
            #[cfg(test)]
            Self::Frame(_) => without_surface,
        }
    }
}

pub(crate) struct Session {
    tabs: WindowTabs<PaneTab>,
    routing: input::Routing,
    view: View,
    frame_retry: Option<Instant>,
    cursor_hidden: bool,
    spawn: tabs::PaneHost,
    next_id: u64,
    home: std::path::PathBuf,
    host: String,
    shell: String,
    closing: Vec<(u64, sumie_pty::Pty)>,
    pointer: tabs::BarPointer,
    pane_pointer: pane_input::Pointer,
    link_pointer: links::Pointer,
    clock: scroll::FrameClock,
    smooth_scroll: bool,
    wheel_lines: u8,
    notices: Gate,
    frame_log: frame_log::FrameLog,
    confirmation: Option<(window_events::Confirmation, &'static str)>,
    confirmation_presented: bool,
    paste_notice: Option<(u64, Instant)>,
}

struct PaneTab {
    tree: SplitTree,
    layout: Layout,
    layout_revision: u64,
    panes: Vec<PaneState>,
    activity: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Launch {
    Shell,
    Settings,
}

struct PaneState {
    id: u64,
    rect: Rect,
    launch: Launch,
    cell: [u32; 2],
    viewport_px: [u16; 2],
    exited: bool,
    drain_deadline: Option<Instant>,
    text_recipient: Option<u64>,
    search: Option<search::Bar>,
    viewer: Option<viewer::Viewer>,
    selection: Selection,
    selection_pins: Option<SelectionPins>,
    selected_text: String,
    pane: LocalPane,
    directory: directory::Directory,
    title: String,
    snapshot: Option<Snapshot>,
    snapshot_dirty: bool,
    snapshot_pace: tabs::SnapshotPace,
    frame_dirty: bool,
    activity_after: Option<Instant>,
    hover: links::Hover,
    scroll: scroll::PaneScroll,
    /// The latest OSC 9;4 report and when it arrived.
    progress: Option<(Progress, Instant)>,
}

impl Session {
    /// The first shell starts in `cwd` while it exists, otherwise in `$HOME`.
    fn new(
        (scale, logical, device): (u32, [u32; 2], [u32; 2]),
        cwd: Option<&std::path::Path>,
        watches: &mut impl PaneWatches,
        spawn: tabs::PaneHost,
        host: String,
        config: &sumie_config::Config,
    ) -> Result<Self> {
        let font = FontSettings::from_config(config.font.clone())?;
        let mut view = View::new(
            scale,
            logical,
            device,
            font,
            &config.colors,
            config.window.padding(),
        )?;
        view.set_padding_color(config.window.padding_color());
        let home = std::env::home_dir().ok_or("no home directory for login shell")?;
        let mut first = spawn.open(
            (0, view.content_rect()),
            &view,
            config,
            cwd.filter(|cwd| cwd.is_dir()).unwrap_or(&home),
            Launch::Shell,
            watches,
        )?;
        first.text_recipient = Some(0);
        let mut routing = input::Routing::default();
        routing.set_bindings(&config.keybinds);
        Ok(Self {
            tabs: WindowTabs::new(PaneTab::new(first)),
            routing,
            next_id: 1,
            view,
            frame_retry: None,
            cursor_hidden: false,
            spawn,
            home,
            host,
            shell: directory::shell_name(),
            closing: Vec::new(),
            pointer: tabs::BarPointer::default(),
            pane_pointer: pane_input::Pointer::default(),
            link_pointer: links::Pointer::default(),
            clock: scroll::FrameClock::new(),
            smooth_scroll: config.scroll.smooth(),
            wheel_lines: config.scroll.wheel_lines(),
            notices: Gate::default(),
            frame_log: frame_log::FrameLog::from_env(),
            confirmation: None,
            confirmation_presented: false,
            paste_notice: None,
        })
    }

    fn resize_grid(&mut self) -> Result<()> {
        self.link_pointer.clear_link();
        for tab in self.tabs.as_mut_slice() {
            tab.resize_grid(&self.view)?;
        }
        self.active_mut().frame_dirty = true;
        Ok(())
    }

    fn zoom(&mut self, action: sumie_core::FontZoom) -> Result<()> {
        match self.view.zoom(action) {
            Ok(true) => self.resize_grid(),
            Ok(false) => Ok(()),
            Err(error) => {
                tracing::warn!(%error, "could not zoom terminal font");
                Ok(())
            }
        }
    }
}

impl PaneState {
    fn copy_selection(&mut self, window: &mut impl WindowOps, on_release: bool) -> Result<()> {
        if let Some(text) = self.selected_text()? {
            window.write_clipboard(text, on_release);
        }
        Ok(())
    }

    fn selected_text(&mut self) -> Result<Option<String>> {
        self.update_snapshot()?;
        if let Some(range) = self.selection.range()
            && let PaneEffect::Copied(text) = self.pane.command(PaneCommand::Copy(range))?
        {
            return Ok(Some(text));
        }
        Ok(None)
    }

    /// Returns true only on release of a completed selection that the platform copies.
    fn select(&mut self, step: SelectStep, hit: CellPosition) -> Result<bool> {
        self.update_snapshot()?;
        let old = self.selection.range();
        let rows = &self
            .snapshot
            .as_ref()
            .expect("current pointer snapshot")
            .rows;
        // The press of a drag can have scrolled out of the view.
        let visible = |point: SelectionPoint| -> Result<CellPosition> {
            Ok(CellPosition {
                row: u16::try_from(point.row.clamp(0, i64::try_from(rows.len())? - 1))?,
                column: point.column,
            })
        };
        let resolve = |from, toward, unit| -> Result<Option<CellRange>> {
            let (from, toward) = (visible(from)?, visible(toward)?);
            let native = self.pane.terminal.selection_group(from, toward, unit)?;
            if native.is_some() || unit == SelectionUnit::Word {
                return Ok(native);
            }
            let row = &rows[usize::from(from.row)];
            let mut range = CellRange::group(from, row[usize::from(from.column)].width);
            if unit == SelectionUnit::Line {
                range.start.column = 0;
                range.end.column = u16::try_from(row.len() - 1)?;
            }
            Ok(Some(range))
        };
        match step {
            SelectStep::Begin(unit) => {
                let group = if unit == SelectionUnit::Cell {
                    None
                } else {
                    resolve(hit.into(), hit.into(), unit)?
                };
                self.selection
                    .press(hit, group, unit != SelectionUnit::Cell);
            }
            SelectStep::DragFrom(origin) => {
                self.selection.press(origin, None, false);
                self.selection.drag(hit, |from, toward| {
                    resolve(from, toward, SelectionUnit::Cell)
                })?;
            }
            SelectStep::Drag(unit) | SelectStep::Finish { unit, .. } => {
                self.selection
                    .drag(hit, |from, toward| resolve(from, toward, unit))?;
            }
            SelectStep::Clear => self.clear_selection(),
        }
        let range = self.selection.range();
        self.frame_dirty |= old != range;
        match range {
            // A gesture also drops a selection hidden on the other screen.
            None => {
                self.selection_pins = None;
                self.selected_text.clear();
            }
            Some(range) if old != Some(range) => {
                self.selection_pins = Some(self.pin_selection(range)?);
                self.pane
                    .terminal
                    .write_selection_text(range, &mut self.selected_text)?;
            }
            Some(_) => (),
        }
        let SelectStep::Finish { copy, .. } = step else {
            return Ok(false);
        };
        Ok(self.selection.release().is_some() && copy)
    }

    fn pin_selection(&self, range: CellRange) -> Result<SelectionPins> {
        let terminal = &self.pane.terminal;
        let top = i64::from(terminal.viewport_top()?);
        let track = |point: SelectionPoint| -> Result<GridAnchor> {
            let row = u32::try_from(top + point.row)?;
            Ok(terminal.track_cell(row, point.column)?)
        };
        Ok(SelectionPins {
            start: track(range.start)?,
            end: track(range.end)?,
            alternate: terminal.alternate_screen()?,
        })
    }

    fn clear_selection(&mut self) {
        self.selection = Selection::default();
        self.selection_pins = None;
        self.selected_text.clear();
    }
}

/// Selection endpoints that Ghostty moves with their text through scrolling and history
/// eviction, and the screen they were made on.
struct SelectionPins {
    start: GridAnchor,
    end: GridAnchor,
    alternate: bool,
}

impl Session {
    fn show_paste_notice(&mut self, pane: u64) {
        self.paste_notice = Some((pane, Instant::now() + PASTE_NOTICE_TIME));
        self.active_mut().frame_dirty = true;
    }

    fn has_paste_notice(&self) -> bool {
        let active = self.active();
        self.paste_notice.is_some_and(|(id, _)| id == active.id) && active.viewer.is_none()
    }

    fn rebuild(
        &mut self,
        gpu: Option<&mut Gpu>,
        banner: Option<&str>,
        focused: bool,
        language: Language,
    ) -> Result<()> {
        let tab = self.tabs.active().unwrap();
        let active = tab.focused();
        active.prepare_search_view(&mut self.view, language)?;
        let background = active.snapshot.as_ref().unwrap().background;
        self.view.compose_frame(|view| {
            view.begin_frame(tab.layout.dividers.iter().map(|d| d.rect), background);
            for &(id, rect) in &tab.layout.panes {
                let pane = tab.get(id);
                let focus = PaneFocus {
                    id,
                    dirty: pane.frame_dirty,
                    active: id == active.id,
                    window_focused: focused,
                    viewer: pane.viewer.as_ref().map(|viewer| &viewer.placement),
                    scroll: pane.scroll.offset(),
                };
                view.build_pane(
                    rect,
                    pane.snapshot.as_ref().expect("visible pane snapshot"),
                    pane.selection.range(),
                    pane.hover.highlight(),
                    if focus.active { banner } else { None },
                    focus,
                );
            }
        });
        self.draw_tab_strip();
        if let Some(gpu) = gpu {
            gpu.upload_atlas(&self.view.atlas());
            self.view.atlas_uploaded();
        }
        Ok(())
    }

    fn present_pointer_hits(&mut self, frame: SurfaceFrame) {
        if !matches!(frame, SurfaceFrame::Presented { .. }) {
            return;
        }
        self.show_scroll();
        self.view.frame_presented();
        let tab = self.tabs.active().unwrap();
        if !self.pane_pointer.layout_is_presented(tab) {
            self.pane_pointer.present_layout(tab);
        }
    }

    fn present_frame<W: WindowOps>(&mut self, window: &mut W, dirty: bool, cursor_hidden: bool) {
        if dirty {
            let active = self.active();
            if let Some(rect) = self.view.ime_rectangle(
                active.snapshot.as_ref().unwrap().cursor,
                active.rect,
                W::logical_rect,
            ) {
                window.set_cursor_rectangle(rect);
            }
        }
        self.confirmation_presented = self.confirmation.is_some();
        self.cursor_hidden = cursor_hidden;
    }

    fn draw<'a, W: WindowOps>(
        &mut self,
        gpu: impl Into<DrawTarget<'a>>,
        window: &mut W,
        options: &capture::Options,
        banner: Option<&str>,
        focused: bool,
        language: Language,
    ) -> Result<bool> {
        self.frame_retry = None;
        let tab = self.tabs.active_mut().unwrap();
        let active = tab.focused_mut();
        let mode = !self.view.preedit.is_empty() && active.pane.terminal.grapheme_clustering()?;
        active.frame_dirty |= self.view.preedit_graphemes != mode;
        self.view.preedit_graphemes = mode;
        let cursor_hidden = window.cursor_hidden(active.id);
        let dirty = self.view.input_bell_dirty()
            || !self.pane_pointer.layout_is_presented(tab)
            || tab
                .layout
                .panes
                .iter()
                .any(|&(id, _)| tab.get(id).frame_dirty)
            || self.scroll_pending();
        if !dirty
            && self.cursor_hidden == cursor_hidden
            && !self.view.thumbnail_hover_dirty()
            && !window.background_commit_needed()
        {
            return Ok(false);
        }
        let (mut gpu, injected) = match gpu.into() {
            DrawTarget::Gpu(gpu) => (Some(gpu), None::<SurfaceFrame>),
            #[cfg(test)]
            DrawTarget::Frame(frame) => (None, Some(frame)),
        };
        if dirty {
            self.rebuild(gpu.as_deref_mut(), banner, focused, language)?;
        }
        let tab = self.tabs.active().unwrap();
        let panes = tab.layout.panes.iter();
        self.frame_log
            .painted(|| panes.filter(|&&(id, _)| tab.get(id).frame_dirty).count());
        let next = gpu.as_ref().map(|gpu| gpu.present_count() + 1);
        let final_frame = options.frames.is_some_and(|count| next == Some(count));
        let capture = next.is_some_and(|next| options.capture_path(next).is_some());
        let sources =
            |id| Some(&tab.get(id).pane.terminal as &dyn sumie_core::graphics::ImageSource);
        let submitted = || self.frame_log.mark(frame_log::Stage::Submitted);
        let frame = if let Some(gpu) = gpu.as_deref_mut() {
            let draw = self.view.frame(cursor_hidden, sources);
            gpu.draw(window, &draw, capture, submitted)
        } else {
            Ok((injected.unwrap(), None))
        };
        if let Ok((frame, _)) = &frame {
            self.present_pointer_hits(*frame);
        }
        match frame {
            Ok((SurfaceFrame::Presented { suboptimal }, readback)) => {
                self.present_frame(window, dirty, cursor_hidden);
                let Some(gpu) = gpu else {
                    return Ok(false);
                };
                self.view.images_presented(gpu.presented_images());
                self.frame_log
                    .presented(self.view.repainted_panes().filter(|_| dirty));
                self.panes_presented(gpu, window, banner.is_some())?;
                gpu.log_present();
                if suboptimal {
                    gpu.resize(self.view.device);
                }
                if let (Some(readback), Some(path)) =
                    (readback, options.capture_path(gpu.present_count()))
                {
                    readback?.write(gpu.device(), &path)?;
                }
                return Ok(final_frame);
            }
            Ok((SurfaceFrame::Suspended, _)) => return Ok(false),
            Ok((SurfaceFrame::Timeout, _)) if window.hold_after_timeout() => return Ok(false),
            Ok((SurfaceFrame::Timeout | SurfaceFrame::Occluded, _)) => (),
            Err(SurfaceError::Outdated) => gpu.unwrap().resize(self.view.device),
            Err(error) => return Err(error.into()),
        }
        self.frame_retry = Some(Instant::now() + FRAME_RETRY_DELAY);
        Ok(false)
    }
}
