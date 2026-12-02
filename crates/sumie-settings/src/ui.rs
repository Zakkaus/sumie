use crate::{
    input::{Key, Line as Input},
    model::{Mode, Model},
    value::OptionInfo,
};
use ratatui_core::{
    layout::{
        Constraint::{Fill, Length},
        Layout, Margin, Position, Rect,
    },
    style::{Color, Style, Stylize},
    terminal::Frame,
    text::{Line, Span},
};
use ratatui_widgets::{
    block::Block,
    borders::{BorderType, Borders},
    paragraph::{Paragraph, Wrap},
};
use sumie_config::{Kind, Value};
use unicode_segmentation::UnicodeSegmentation as _;
use unicode_width::UnicodeWidthStr as _;

#[derive(Default)]
pub(crate) struct View {
    list: Rect,
    tabs: Vec<(usize, Rect)>,
    first: usize,
}

impl View {
    pub(crate) fn page(&self) -> usize {
        usize::from(self.list.height / 2).max(1)
    }
    pub(crate) fn key(&self, model: &mut Model, key: Key) -> bool {
        let Key::Click { column, row } = key else {
            return key != Key::Interrupt && model.key(key, self.page());
        };
        let (Ok(x), Ok(y)) = (column.try_into(), row.try_into()) else {
            return true;
        };
        let pos = Position::new(x, y);
        if let Some((tab, _)) = self.tabs.iter().find(|(_, r)| r.contains(pos)) {
            model.click_tab(*tab);
        } else if self.list.contains(pos) {
            let index = self.first + usize::from((y - self.list.y) / 2);
            if index < model.visible().len() {
                model.click_option(index);
            }
        }
        true
    }

    pub(crate) fn draw(&mut self, model: &Model, frame: &mut Frame<'_>) {
        let area = frame.area();
        let theme = Theme::new(model);
        frame.buffer_mut().set_style(area, theme.base);
        let panel = area.centered(
            Length(area.width.saturating_sub(2).min(80)),
            Length(area.height.saturating_sub(2).min(22)),
        );
        frame.render_widget(
            Line::from(format!("sumie · {}", model.main.display())).dim(),
            area,
        );
        self.tabs.clear();
        self.list = Rect::default();
        if panel.height < 4 || panel.width < 6 {
            return;
        }
        let inside = panel.inner(Margin::new(1, 1));
        let [header, body] = Layout::vertical([Length(1), Fill(1)]).areas(inside);
        let (list, info, border) = if inside.width >= 62 {
            let [list, info] =
                Layout::horizontal([Length(inside.width * 3 / 8), Fill(1)]).areas(body);
            (list, info, Borders::LEFT)
        } else {
            let [list, info] =
                Layout::vertical([Length(body.height.div_ceil(2)), Fill(1)]).areas(body);
            (list, info, Borders::TOP)
        };
        self.list = Rect {
            height: list.height / 2 * 2,
            ..list
        };
        let page_size = self.page();
        let max_offset = model.visible().len().saturating_sub(page_size);
        self.first = self
            .first
            .clamp(
                (model.selected + 1).saturating_sub(page_size),
                model.selected,
            )
            .min(max_offset);
        self.border(model, frame, panel, theme);
        let tabs = Rect::new(header.x, panel.y, header.width, 1);
        self.header(model, frame, tabs, theme);
        frame.render_widget(
            Block::new()
                .borders(Borders::BOTTOM)
                .border_style(theme.border)
                .title_bottom(model.locale.text("ui.tabs")),
            header,
        );
        let divider = Block::new().borders(border).border_style(theme.border);
        let description = divider.inner(info).inner(Margin::new(1, 0));
        frame.render_widget(divider, info);
        if model.visible().is_empty() {
            frame.render_widget(model.locale.text("ui.no-results"), list);
        }
        for (row, &i) in (0..self.list.height / 2).zip(model.visible().iter().skip(self.first)) {
            let entry = Rect {
                y: list.y + row * 2,
                height: 2,
                ..list
            };
            let focused = self.first + usize::from(row) == model.selected;
            draw_entry(frame, entry, model, &model.options[i], focused, theme);
        }
        if let Some(i) = model.current() {
            describe(
                frame,
                description,
                model,
                &model.options[i],
                theme,
                self.list.width,
            );
        }
    }

    fn border(&self, model: &Model, frame: &mut Frame<'_>, panel: Rect, theme: Theme) {
        let pages = model.visible().len().div_ceil(self.page()).max(1);
        let page = format!("{}/{pages}", model.selected / self.page() + 1);
        let page = model.locale.text("ui.page").replace("{page}", &page);
        let keys = model.locale.text(match model.mode {
            Mode::Edit(_) => "ui.edit-keys",
            Mode::Search { .. } => "ui.search-keys",
            Mode::Record => "ui.record-keys",
            Mode::Browse => "ui.keys",
        });
        let mut block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(theme.border)
            .title_bottom(Line::from(page.as_str()).bold());
        if keys.width() + page.width() + 2 <= usize::from(panel.width) {
            block = block.title_bottom(Line::from(keys).right_aligned().dim());
        } else if matches!(model.mode, Mode::Browse) {
            block = block.title_bottom(Line::from(model.locale.text("ui.exit")).right_aligned());
        }
        frame.render_widget(block, panel);
    }

    fn header(&mut self, model: &Model, frame: &mut Frame<'_>, area: Rect, theme: Theme) {
        if let Mode::Search { line, .. } = &model.mode {
            let label = model.locale.text("search.prompt");
            frame.render_widget(Line::from(label).style(theme.accent), area);
            let [_, query] =
                Layout::horizontal([Length(cells(label.width())), Fill(1)]).areas(area);
            edit_line(frame, query, line);
            return;
        }
        let mut x = area.x;
        let active = &model.tabs[model.tab];
        let active_width = cells(model.locale.text(&active.label).width() + 2);
        for (i, tab) in model.tabs.iter().enumerate() {
            let label = model.locale.text(&tab.label);
            let title = if i == model.tab {
                format!("[{label}]")
            } else {
                format!("{}{label}", i + 1)
            };
            let width = cells(title.width()).max((area.width / 5).saturating_sub(2));
            let room = area.right() - x;
            if width + if i < model.tab { active_width + 2 } else { 0 } > room && i != model.tab {
                continue;
            }
            let rect = Rect::new(x, area.y, width.min(room), 1);
            let style = if i == model.tab {
                theme.accent.bold()
            } else {
                theme.base
            };
            frame.render_widget(Line::styled(title, style).centered(), rect);
            self.tabs.push((i, rect));
            x = (rect.right() + 2).min(area.right());
        }
    }
}

fn cells(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}

#[derive(Clone, Copy)]
struct Theme {
    base: Style,
    border: Style,
    accent: Style,
    focus: Style,
}
impl Theme {
    fn new(model: &Model) -> Self {
        let color = |[r, g, b]: [u8; 3]| Color::Rgb(r, g, b);
        let bg = model.colors.background();
        let fg = model.colors.foreground();
        let palette = model.colors.palette();
        let selection = std::array::from_fn(|i| palette[1][i].midpoint(bg[i]));
        let base = Style::new().fg(color(fg)).bg(color(bg));
        Self {
            base,
            border: base.fg(color(palette[1])),
            accent: base.fg(color(palette[9])),
            focus: base.bg(color(selection)),
        }
    }
}

fn draw_entry(
    frame: &mut Frame<'_>,
    area: Rect,
    m: &Model,
    o: &OptionInfo,
    focused: bool,
    t: Theme,
) {
    let [name, value] = Layout::vertical([Length(1); 2]).areas(area);
    if focused {
        frame.buffer_mut().set_style(area, t.focus);
    }
    let current = m.value(o);
    let mut title = Line::default();
    if m.changed(o) {
        title.push_span(Span::styled("* ", Style::new().fg(t.accent.fg.unwrap())));
    }
    if matches!(m.mode, Mode::Search { .. }) {
        let tab = &m.tabs[o.info.category as usize];
        title.push_span(format!("{} › ", m.locale.text(&tab.label)));
    }
    title.push_span(o.label(m.locale).bold());
    if focused
        && let Kind::Choice(choices) = &o.info.kind
        && let Some(i) = choices
            .iter()
            .position(|c| Some(c.value.as_str()) == current.and_then(Value::as_str))
    {
        title.push_span(format!(" {}/{}", i + 1, choices.len()));
    }
    frame.render_widget(title.centered(), name);
    if focused && let Mode::Edit(line) = &m.mode {
        edit_line(frame, value, line);
        return;
    }
    if focused && matches!(m.mode, Mode::Record) {
        let prompt = m.locale.text("ui.record-keys");
        frame.render_widget(Line::from(prompt).centered(), value);
        return;
    }
    let adjustable = matches!(
        o.info.kind,
        Kind::Choice(_) | Kind::Bool | Kind::Integer { .. } | Kind::Number { .. }
    );
    let mut field = value;
    if focused && adjustable {
        frame.render_widget(Line::from("←").bold(), value);
        frame.render_widget(Line::from("→").right_aligned().bold(), value);
        field = value.inner(Margin::new(2, 0));
    }
    frame.render_widget(Line::from(o.display(m.locale, current)).centered(), field);
}

fn edit_line(frame: &mut Frame<'_>, area: Rect, line: &Input) {
    if area.is_empty() {
        return;
    }
    let mut start = line.cursor;
    let mut width = 0;
    for g in line.text[..line.cursor].graphemes(true).rev() {
        if width + g.width() >= usize::from(area.width) {
            break;
        }
        width += g.width();
        start -= g.len();
    }
    frame.render_widget(Line::from(&line.text[start..]).underlined(), area);
    frame.set_cursor_position((area.x + cells(width), area.y));
}

fn describe(frame: &mut Frame<'_>, area: Rect, m: &Model, o: &OptionInfo, t: Theme, width: u16) {
    let l = m.locale;
    let help = o.help(l);
    let mut lines = Vec::new();
    if let Some(notice) = m.notice() {
        lines.push(Line::from(notice).style(t.accent));
    }
    let cut = help
        .match_indices(['。', '.'])
        .find(|(i, p)| *p == "。" || help[i + 1..].starts_with(' '))
        .map_or(help.len(), |(i, p)| i + p.len());
    lines.push(Line::from(&help[..cut]).bold());
    if cut < help.len() {
        lines.push(Line::from(help[cut..].trim_start()));
    }
    let current = o.display(l, m.value(o));
    if current.width() > usize::from(width.saturating_sub(4)) {
        lines.push(Line::from(current));
    }
    lines.extend([
        Line::default(),
        Line::from(
            l.text("ui.default")
                .replace("{value}", &o.display(l, m.default(o))),
        ),
        Line::from(l.text("ui.allowed").replace("{value}", &o.allowed(l))),
        Line::default(),
        Line::from(format!("sumie.toml › {}", o.info.path)).dim(),
    ]);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), area);
}
