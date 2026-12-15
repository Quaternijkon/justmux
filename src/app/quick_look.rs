//! Read-only window previews. Looking around never selects a tmux window or pane.

use std::time::{Duration, Instant};

use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind};
use ratatui::{
    Frame,
    layout::Rect,
    style::Modifier,
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
};

use super::{App, MatrixSelection, Target, View, wrap_step};
use crate::{
    terminal::ScreenMode,
    tmux::{Pane, Window},
    ui::{self, ComposerMode},
};

const HOVER_DELAY: Duration = Duration::from_millis(420);
const REFRESH_INTERVAL: Duration = Duration::from_millis(400);
const DOUBLE_CLICK: Duration = Duration::from_millis(350);

#[derive(Debug)]
struct PaneFrame {
    pane: Pane,
    lines: Vec<String>,
}

#[derive(Debug)]
struct Look {
    windows: Vec<Window>,
    selected: usize,
    panes: Vec<PaneFrame>,
    error: Option<String>,
    captured: Instant,
    hits: Vec<(Rect, usize)>,
    preview: Rect,
    click: Option<(usize, Instant)>,
}

#[derive(Debug)]
struct HoverLook {
    target: Window,
    anchor: Rect,
    since: Instant,
    look: Option<Look>,
}

#[derive(Debug, Default)]
pub(super) struct QuickLookState {
    modal: Option<Look>,
    hover: Option<HoverLook>,
}

impl Look {
    fn new(windows: Vec<Window>, selected: usize) -> Self {
        Self {
            windows,
            selected,
            panes: Vec::new(),
            error: None,
            captured: Instant::now(),
            hits: Vec::new(),
            preview: Rect::default(),
            click: None,
        }
    }

    fn capture(&mut self, tmux: &dyn crate::tmux::Tmux) {
        self.captured = Instant::now();
        let Some(window) = self.windows.get(self.selected).cloned() else {
            return;
        };
        let result: crate::tmux::TmuxResult<(Window, Vec<PaneFrame>)> = (|| {
            // tmux may resolve a missing session:@id through another link. Check
            // the explicit session's rows before reading and before entering.
            let windows = tmux.list_windows(Some(&window.session_id))?;
            let current = windows
                .into_iter()
                .find(|w| w.id == window.id)
                .ok_or(crate::tmux::TmuxError::WindowNotFound)?;
            let panes = tmux.list_panes(Some(&window.id))?;
            let mut frames = Vec::with_capacity(panes.len());
            for mut pane in panes {
                if current.zoomed {
                    if !pane.active {
                        continue;
                    }
                    pane.left = 0;
                    pane.top = 0;
                }
                let lines = tmux.capture_pane(&Target::Pane(pane.id.clone()), 200)?;
                frames.push(PaneFrame { pane, lines });
            }
            Ok((current, frames))
        })();
        match result {
            Ok((current, panes)) => {
                self.windows[self.selected] = current;
                self.panes = panes;
                self.error = None;
            }
            Err(error) => {
                self.panes.clear();
                self.error = Some(error.to_string());
            }
        }
    }

    fn choose(&mut self, index: usize, tmux: &dyn crate::tmux::Tmux) {
        self.selected = index.min(self.windows.len().saturating_sub(1));
        self.click = None;
        self.capture(tmux);
    }
}

impl App<'_> {
    pub(super) fn quick_look_active(&self) -> bool {
        self.quick_look.modal.is_some()
    }

    fn quick_look_context(&self) -> bool {
        self.desktop.pip_target.is_none()
            && self.desktop.context_menu.is_none()
            && self.desktop.inline_rename.is_none()
            && self.desktop.drag.is_none()
            && !self.preview_search.active
            && !self.drawer_active()
            && match self.views.top() {
                None => self.composer.value().is_empty(),
                Some(View::Expose(_)) => true,
                _ => false,
            }
    }

    fn quick_look_target(&self) -> Option<Window> {
        match self.views.top() {
            Some(View::Expose(state)) => state.tiles.get(state.selected).map(|t| t.window.clone()),
            None if self.composer_mode == ComposerMode::LiveRadar => {
                let session = self.home_sessions.get(self.radar_selected)?;
                self.home_windows
                    .iter()
                    .find(|w| w.session_id == session.id && w.active)
                    .or_else(|| {
                        self.home_windows
                            .iter()
                            .find(|w| w.session_id == session.id)
                    })
                    .cloned()
            }
            None => self.matrix.preview_window().map(|(_, w)| w.clone()),
            _ => None,
        }
    }

    pub(super) fn handle_quick_look_event(&mut self, event: &Event) -> Option<bool> {
        if let Some(mut look) = self.quick_look.modal.take() {
            let mut enter = false;
            let mut close = false;
            let mut changed = false;
            match event {
                Event::Key(key) if key.kind != KeyEventKind::Release => match key.code {
                    KeyCode::Esc | KeyCode::Char(' ') => close = true,
                    KeyCode::Enter => enter = true,
                    KeyCode::Left | KeyCode::Up | KeyCode::BackTab => {
                        let next = wrap_step(look.selected, look.windows.len(), -1);
                        look.choose(next, self.tmux);
                        changed = true;
                    }
                    KeyCode::Right | KeyCode::Down | KeyCode::Tab => {
                        let next = wrap_step(look.selected, look.windows.len(), 1);
                        look.choose(next, self.tmux);
                        changed = true;
                    }
                    KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        close = true;
                        self.exit = Some(super::Exit::Quit);
                    }
                    _ => {}
                },
                Event::Mouse(mouse) if self.config.mouse => match mouse.kind {
                    MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                        let delta = if mouse.kind == MouseEventKind::ScrollUp {
                            -1
                        } else {
                            1
                        };
                        let next = wrap_step(look.selected, look.windows.len(), delta);
                        look.choose(next, self.tmux);
                        changed = true;
                    }
                    MouseEventKind::Down(MouseButton::Left) => {
                        let point = (mouse.column, mouse.row).into();
                        if let Some((_, index)) =
                            look.hits.iter().find(|(rect, _)| rect.contains(point))
                        {
                            let index = *index;
                            let double = look.click.is_some_and(|(old, at)| {
                                old == index && at.elapsed() <= DOUBLE_CLICK
                            });
                            if look.selected != index {
                                look.choose(index, self.tmux);
                            }
                            look.click = Some((index, Instant::now()));
                            enter = double;
                            changed = true;
                        } else if look.preview.contains(point) {
                            enter = look.click.is_some_and(|(old, at)| {
                                old == look.selected && at.elapsed() <= DOUBLE_CLICK
                            });
                            look.click = Some((look.selected, Instant::now()));
                        }
                    }
                    _ => {}
                },
                Event::Resize(_, _) => changed = true,
                _ => {}
            }
            if enter {
                let window = look.windows.get(look.selected).cloned();
                // Recheck before handing off. A vanished link must not enter a
                // differently linked window through tmux's fallback resolution.
                if let Some(window) = window {
                    match self.tmux.list_windows(Some(&window.session_id)) {
                        Ok(windows) if windows.iter().any(|w| w.id == window.id) => {
                            self.quick_look.hover = None;
                            self.enter(Target::Window(window.session_id, window.id));
                            return Some(true);
                        }
                        _ => {
                            look.capture(self.tmux);
                            changed = true;
                        }
                    }
                }
            }
            if !close {
                self.quick_look.modal = Some(look);
            }
            return Some(changed || close);
        }
        if !self.quick_look_context() {
            self.quick_look.hover = None;
            return None;
        }
        if let Event::Key(key) = event
            && key.kind != KeyEventKind::Release
            && key.code == KeyCode::Char(' ')
            && key.modifiers.is_empty()
            && let Some(target) = self.quick_look_target()
        {
            let windows = self.home_windows.clone();
            let selected = windows
                .iter()
                .position(|w| w.id == target.id && w.session_id == target.session_id)?;
            let mut look = Look::new(windows, selected);
            look.capture(self.tmux);
            self.quick_look.modal = Some(look);
            self.quick_look.hover = None;
            return Some(true);
        }
        if let Event::Mouse(mouse) = event
            && self.config.mouse
            && self.config.screen_mode == ScreenMode::Fullscreen
            && mouse.kind == MouseEventKind::Moved
            && self.views.top().is_none()
            && self.composer_mode == ComposerMode::CommandJump
        {
            let candidate = self
                .matrix_hits
                .iter()
                .find(|hit| hit.rect.contains((mouse.column, mouse.row).into()))
                .and_then(|hit| match self.matrix.resolve_hit(&hit.target) {
                    Some(MatrixSelection::Window(_, window)) => Some((window.clone(), hit.rect)),
                    _ => None,
                });
            if let Some((target, anchor)) = candidate {
                if self.quick_look.hover.as_ref().is_some_and(|h| {
                    h.target.id == target.id && h.target.session_id == target.session_id
                }) {
                    return None;
                }
                self.quick_look.hover = Some(HoverLook {
                    target,
                    anchor,
                    since: Instant::now(),
                    look: None,
                });
            } else {
                self.quick_look.hover = None;
            }
        } else {
            self.quick_look.hover = None;
        }
        None
    }

    pub(super) fn quick_look_poll_interval(&self) -> Option<Duration> {
        if self.quick_look.modal.is_some() {
            return self.config.live_stream.then_some(REFRESH_INTERVAL);
        }
        let hover = self.quick_look.hover.as_ref()?;
        if hover.look.is_none() {
            Some(HOVER_DELAY.saturating_sub(hover.since.elapsed()))
        } else {
            self.config.live_stream.then_some(REFRESH_INTERVAL)
        }
    }

    pub(super) fn tick_quick_look(&mut self) -> bool {
        if let Some(look) = self.quick_look.modal.as_mut() {
            if self.config.live_stream && look.captured.elapsed() >= REFRESH_INTERVAL {
                look.capture(self.tmux);
                return true;
            }
            return false;
        }
        if !self.quick_look_context() {
            return self
                .quick_look
                .hover
                .take()
                .is_some_and(|h| h.look.is_some());
        }
        if let Some(hover) = self.quick_look.hover.as_mut() {
            if hover.look.is_none() && hover.since.elapsed() >= HOVER_DELAY {
                let mut look = Look::new(vec![hover.target.clone()], 0);
                look.capture(self.tmux);
                hover.look = Some(look);
                return true;
            }
            if let Some(look) = &mut hover.look
                && self.config.live_stream
                && look.captured.elapsed() >= REFRESH_INTERVAL
            {
                look.capture(self.tmux);
                return true;
            }
        }
        false
    }

    pub(super) fn render_quick_look(&mut self, frame: &mut Frame<'_>) -> bool {
        let area = frame.area();
        if let Some(look) = &mut self.quick_look.modal {
            render_look(frame, area, look, self.theme, true);
            return true;
        }
        if let Some(hover) = &mut self.quick_look.hover
            && let Some(look) = &mut hover.look
        {
            let width = area.width.saturating_sub(4).min(64);
            let height = area.height.saturating_sub(4).min(18);
            if width < 18 || height < 5 {
                return false;
            }
            let x = hover.anchor.right().min(area.right().saturating_sub(width));
            let y = hover
                .anchor
                .bottom()
                .min(area.bottom().saturating_sub(height));
            render_look(
                frame,
                Rect::new(x, y, width, height),
                look,
                self.theme,
                false,
            );
            return true;
        }
        false
    }
}

fn render_look(frame: &mut Frame<'_>, area: Rect, look: &mut Look, theme: ui::Theme, modal: bool) {
    if area.width < 3 || area.height < 3 {
        return;
    }
    frame.render_widget(Clear, area);
    let Some(window) = look.windows.get(look.selected) else {
        return;
    };
    let mut label_theme = theme;
    if theme.ascii {
        label_theme.language = ui::Language::En;
    }
    let title = theme.adapt(&format!(
        " {}:{} {} · {} ",
        window.session_name,
        window.index,
        window.name,
        label_theme.tr("Quick Look · Read only", "速览 · 只读")
    ));
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(theme.style(theme.accent))
        .title(title);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let strip_height = u16::from(modal && inner.height >= 5);
    let footer_height = u16::from(inner.height >= 3);
    look.preview = Rect::new(
        inner.x,
        inner.y + strip_height,
        inner.width,
        inner.height.saturating_sub(strip_height + footer_height),
    );
    look.hits.clear();
    if strip_height > 0 {
        let slot_width = 18_u16.min(inner.width.max(1));
        let count = (inner.width / slot_width).max(1) as usize;
        let first = look
            .selected
            .saturating_sub(count / 2)
            .min(look.windows.len().saturating_sub(count));
        for (slot, index) in (first..look.windows.len()).take(count).enumerate() {
            let window = &look.windows[index];
            let rect = Rect::new(inner.x + slot as u16 * slot_width, inner.y, slot_width, 1);
            let style = if index == look.selected {
                theme.style(theme.accent).add_modifier(Modifier::REVERSED)
            } else {
                theme.style(theme.muted)
            };
            frame.render_widget(
                Paragraph::new(format!(
                    " {}:{} {} ",
                    window.session_name, window.index, window.name
                ))
                .style(style),
                rect,
            );
            look.hits.push((rect, index));
        }
    }
    let body = look.preview;
    if let Some(error) = &look.error {
        frame.render_widget(
            Paragraph::new(error.as_str()).style(theme.style(theme.error)),
            body,
        );
    } else {
        let width = look
            .panes
            .iter()
            .map(|p| p.pane.left.saturating_add(p.pane.width))
            .max()
            .unwrap_or(1)
            .max(1);
        let height = look
            .panes
            .iter()
            .map(|p| p.pane.top.saturating_add(p.pane.height))
            .max()
            .unwrap_or(1)
            .max(1);
        for captured in &look.panes {
            let pane = &captured.pane;
            let x = (u64::from(pane.left) * u64::from(body.width) / u64::from(width)) as u16;
            let y = (u64::from(pane.top) * u64::from(body.height) / u64::from(height)) as u16;
            let right = ((u64::from(pane.left.saturating_add(pane.width)) * u64::from(body.width))
                .div_ceil(u64::from(width))) as u16;
            let bottom = ((u64::from(pane.top.saturating_add(pane.height))
                * u64::from(body.height))
            .div_ceil(u64::from(height))) as u16;
            let rect = Rect::new(
                body.x + x,
                body.y + y,
                right.saturating_sub(x).min(body.width.saturating_sub(x)),
                bottom.saturating_sub(y).min(body.height.saturating_sub(y)),
            );
            if rect.is_empty() {
                continue;
            }
            let content = if look.panes.len() > 1 && rect.width >= 5 && rect.height >= 3 {
                let block = Block::default()
                    .borders(Borders::ALL)
                    .border_style(theme.style(if pane.active {
                        theme.accent
                    } else {
                        theme.muted
                    }))
                    .title(format!(" {} {} ", pane.id, pane.current_command));
                let content = block.inner(rect);
                frame.render_widget(block, rect);
                content
            } else {
                rect
            };
            let lines = captured
                .lines
                .iter()
                .rev()
                .take(content.height as usize)
                .collect::<Vec<_>>();
            let lines = lines
                .into_iter()
                .rev()
                .map(|line| ui::parse_ansi_preview_line(line, content.width as usize, theme))
                .collect::<Vec<_>>();
            frame.render_widget(Paragraph::new(lines), content);
        }
    }
    if footer_height > 0 {
        let text = if modal {
            label_theme.tr(
                "← → / Scroll Windows · Enter / Double click Open · Space / Esc Back",
                "← → / 滚轮切换 · Enter / 双击进入 · 空格 / Esc 返回",
            )
        } else {
            label_theme.tr(
                "Hover preview · Space for Quick Look",
                "悬停预览 · 空格速览选中窗口",
            )
        };
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                theme.adapt(text),
                theme.style(theme.muted),
            ))),
            Rect::new(inner.x, inner.bottom().saturating_sub(1), inner.width, 1),
        );
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use crate::{
        app::{AppOptions, Exit},
        config::Config,
        tmux::{SocketSpec, Tmux, TmuxClient},
    };
    use crossterm::event::{KeyEvent, MouseEvent};
    use ratatui::{Terminal, backend::TestBackend};
    use std::{
        path::Path,
        sync::atomic::{AtomicU64, Ordering},
    };

    struct Server(TmuxClient);
    impl Server {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let name = format!(
                "jm-quick-look-{}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            );
            Self(TmuxClient::new(SocketSpec::Name(name)).with_config_file("/dev/null"))
        }
    }
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.kill_server();
        }
    }
    fn key(app: &mut App<'_>, code: KeyCode) {
        app.handle_event(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)));
    }
    fn draw(app: &mut App<'_>) -> String {
        let mut term = Terminal::new(TestBackend::new(100, 30)).unwrap();
        term.draw(|frame| app.render(frame)).unwrap();
        term.backend().to_string()
    }
    fn setup(server: &Server) -> (crate::tmux::Session, Vec<Window>) {
        let session = server.0.new_session("quick", Path::new("/tmp")).unwrap();
        server
            .0
            .new_window(&session.id, Some("second"), None)
            .unwrap();
        let windows = server.0.list_windows(Some(&session.id)).unwrap();
        (session, windows)
    }

    #[test]
    fn quick_look_is_read_only_and_returns_to_original_selection() {
        let server = Server::new();
        let (session, windows) = setup(&server);
        let original = server.0.list_windows(Some(&session.id)).unwrap();
        let mut app = App::with_config(
            &server.0,
            AppOptions::default(),
            Config {
                live_stream: false,
                ..Config::default()
            },
            None,
        );
        let before = app.matrix.preview_window().map(|(_, w)| w.id.clone());
        key(&mut app, KeyCode::Char(' '));
        assert!(app.quick_look_active());
        let output = draw(&mut app);
        assert!(output.contains("Quick Look"), "{output}");
        assert!(app.quick_look.modal.as_ref().unwrap().hits.len() >= 2);
        key(&mut app, KeyCode::Right);
        assert_eq!(app.quick_look.modal.as_ref().unwrap().selected, 1);
        key(&mut app, KeyCode::Esc);
        assert!(!app.quick_look_active());
        assert_eq!(
            app.matrix.preview_window().map(|(_, w)| w.id.clone()),
            before
        );
        assert!(app.exit().is_none());
        assert_eq!(server.0.list_windows(Some(&session.id)).unwrap(), original);
        key(&mut app, KeyCode::Char(' '));
        key(&mut app, KeyCode::Right);
        key(&mut app, KeyCode::Enter);
        assert_eq!(
            app.exit(),
            Some(&Exit::Attach(Target::Window(
                session.id,
                windows[1].id.clone()
            )))
        );
    }

    #[test]
    fn quick_look_clicks_enter_explicit_target_and_text_context_is_preserved() {
        let server = Server::new();
        let (_, windows) = setup(&server);
        let mut app = App::with_config(&server.0, AppOptions::default(), Config::default(), None);
        app.composer.set_value("some ");
        key(&mut app, KeyCode::Char(' '));
        assert!(!app.quick_look_active());
        assert_eq!(app.composer.value(), "some  ");
        app.composer.set_value("");
        app.preview_search.active = true;
        assert!(
            app.handle_quick_look_event(&Event::Key(KeyEvent::new(
                KeyCode::Char(' '),
                KeyModifiers::NONE
            )))
            .is_none()
        );
        app.preview_search.active = false;
        app.views.push(View::DualForm(
            super::super::controller::DualForm::new_session_in(
                Path::new("/tmp").to_path_buf(),
                None,
            ),
        ));
        key(&mut app, KeyCode::Char(' '));
        assert!(!app.quick_look_active());
        app.views.pop();
        app.refresh_home_data();
        key(&mut app, KeyCode::Char(' '));
        assert!(app.handle_event(Event::Resize(40, 10)));
        assert!(app.quick_look_active());
        draw(&mut app);
        let hit = app.quick_look.modal.as_ref().unwrap().hits[1].0;
        let click = Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: hit.x,
            row: hit.y,
            modifiers: KeyModifiers::NONE,
        });
        assert!(app.handle_event(click.clone()));
        assert!(app.exit().is_none());
        assert!(app.handle_event(click));
        assert_eq!(
            app.exit(),
            Some(&Exit::Attach(Target::Window(
                windows[1].session_id.clone(),
                windows[1].id.clone()
            )))
        );
    }

    #[test]
    fn hover_preview_is_delayed_without_selection_changes_and_panes_render_together() {
        let server = Server::new();
        let (_, windows) = setup(&server);
        let pane = server.0.list_panes(Some(&windows[0].id)).unwrap().remove(0);
        let split = server
            .0
            .split_pane(&pane.id, crate::tmux::SplitDirection::SideBySide)
            .unwrap();
        let mut app = App::with_config(&server.0, AppOptions::default(), Config::default(), None);
        draw(&mut app);
        let before = app.matrix.preview_window().map(|(_, w)| w.id.clone());
        let hit = app.matrix_hits.iter().find(|hit| matches!(app.matrix.resolve_hit(&hit.target), Some(MatrixSelection::Window(_,w)) if w.id==windows[0].id)).unwrap().rect;
        app.handle_event(Event::Mouse(MouseEvent {
            kind: MouseEventKind::Moved,
            column: hit.x,
            row: hit.y,
            modifiers: KeyModifiers::NONE,
        }));
        assert!(app.quick_look.hover.as_ref().unwrap().look.is_none());
        assert!(!app.tick_quick_look());
        app.quick_look.hover.as_mut().unwrap().since -= HOVER_DELAY;
        assert!(app.tick_quick_look());
        assert_eq!(
            app.quick_look
                .hover
                .as_ref()
                .unwrap()
                .look
                .as_ref()
                .unwrap()
                .panes
                .len(),
            2
        );
        assert_eq!(
            app.matrix.preview_window().map(|(_, w)| w.id.clone()),
            before
        );
        assert!(draw(&mut app).contains("Hover preview"));
        key(&mut app, KeyCode::Char(' '));
        assert!(app.quick_look_active());
        let _ = split;
    }
    #[test]
    fn vanished_target_stays_in_quick_look_and_ansi_content_is_styled() {
        let server = Server::new();
        let (_, windows) = setup(&server);
        let mut app = App::with_config(
            &server.0,
            AppOptions::default(),
            Config {
                no_color: false,
                ..Config::default()
            },
            None,
        );
        key(&mut app, KeyCode::Char(' '));
        let look = app.quick_look.modal.as_mut().unwrap();
        look.panes[0].lines = vec!["\x1b[31mRED_OUTPUT\x1b[0m".into()];
        let mut term = Terminal::new(TestBackend::new(100, 30)).unwrap();
        term.draw(|frame| app.render(frame)).unwrap();
        let buffer = term.backend().buffer();
        let red = buffer
            .content()
            .iter()
            .find(|cell| cell.symbol() == "R" && cell.fg == ratatui::style::Color::Red);
        assert!(red.is_some(), "ANSI output should keep its color");
        key(&mut app, KeyCode::Right);
        server.0.kill_window(&windows[1].id).unwrap();
        key(&mut app, KeyCode::Enter);
        assert!(app.quick_look_active());
        assert!(app.exit().is_none());
        assert!(app.quick_look.modal.as_ref().unwrap().error.is_some());
        key(&mut app, KeyCode::Char(' '));
        assert!(!app.quick_look_active());
    }
}
