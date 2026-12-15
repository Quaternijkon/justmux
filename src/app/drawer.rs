//! Slash commands share the home composer. In a subview only the input is
//! borrowed; the originating view, including its draft and selection, stays put.
use super::*;
use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use ratatui::widgets::Clear;
use unicode_width::UnicodeWidthStr;

#[derive(Default)]
pub(super) struct DrawerState {
    pub popup: ui::CommandPopupLayout,
    pub field: Rect,
    suspended: Option<(TextInput, String)>,
    pressed: Option<Hit>,
    next: Rect,
    back: Rect,
    step: Option<(CommandKind, String, usize)>,
}

impl DrawerState {
    pub(super) fn clear_step(&mut self) {
        self.step = None;
        self.back = Rect::default();
        self.next = Rect::default();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Hit {
    Row(usize),
    Back,
    Next(Option<Target>),
    Open,
}

impl App<'_> {
    pub(super) fn drawer_active(&self) -> bool {
        self.drawer.suspended.is_some()
            || (self.views.top().is_none()
                && (self.composer.value().trim_start().starts_with('/')
                    || self.active_mention().is_some()))
    }

    pub(super) fn cancel_pointer(&mut self) -> bool {
        let mut changed = self.cancel_button_press();
        changed |= self.drawer.pressed.take().is_some();
        changed |= self.desktop.drag.take().is_some_and(|drag| drag.active);
        self.desktop.dock_prediction = None;
        self.desktop.last_click = None;
        self.desktop.preview_selection = None;
        self.desktop.tooltip_text = None;
        self.desktop.hover = HoverTarget::None;
        changed
    }

    pub(super) fn open_universal_palette(&mut self) {
        self.cancel_pointer();
        if self.views.top().is_some() && self.drawer.suspended.is_none() {
            self.drawer.suspended = Some((
                std::mem::take(&mut self.composer),
                std::mem::take(&mut self.status),
            ));
        }
        self.composer.set_value("/");
        self.status.clear();
        self.palette_selected = 0;
        self.mention_selected = 0;
        self.drawer.popup = Default::default();
    }

    fn dismiss_drawer(&mut self) {
        self.drawer.popup = Default::default();
        self.drawer.pressed = None;
        self.palette_selected = 0;
        self.mention_selected = 0;
        if let Some((input, status)) = self.drawer.suspended.take() {
            self.composer = input;
            self.status = status;
        } else {
            self.composer.set_value("");
            self.status.clear();
        }
    }

    fn drawer_target(&self) -> Option<Resource> {
        let window = match self.views.top() {
            Some(View::Expose(state)) => state.tiles.get(state.selected).map(|t| &t.window),
            Some(View::Actions(res, _)) => return Some(res.clone()),
            Some(View::Split(studio)) => {
                let id = match studio.root.slot_fill(studio.selected_slot)? {
                    SplitSlotFill::Window(w) => w,
                    SplitSlotFill::Pane(p) => {
                        &self.home_panes.iter().find(|pane| &pane.id == p)?.window_id
                    }
                    SplitSlotFill::NewShell => return None,
                };
                studio.window_option(id).map(|opt| &opt.window)
            }
            Some(View::LayoutStudio(layout)) => {
                self.home_windows.iter().find(|w| w.id == layout.window_id)
            }
            _ => None,
        };
        window.cloned().map(Resource::Window)
    }

    fn submit_drawer(&mut self) {
        let mut text = self.composer.value().to_owned();
        let nested = self.drawer.suspended.is_some();
        if let Some(row) = self.palette().get(self.palette_selected) {
            text = format!("/{}", row.command.name);
        } else if let Some((_, _, scope)) = self.active_mention()
            && let Some(candidate) = self.mention_candidates().get(self.mention_selected)
        {
            let res = candidate.resource.clone();
            self.dismiss_drawer();
            self.drawer.clear_step();
            match scope {
                MentionScope::Standalone => self.enter(res.target()),
                MentionScope::Command(kind) => self.execute_command_on_resource(kind, res, None),
            }
            return;
        }
        let Ok(parsed) = commands::parse(text.trim()) else {
            self.execute_text(&text);
            return;
        };
        let kind = parsed.command;
        let plain = parsed.args.is_empty();
        if nested && plain {
            if matches!(
                kind,
                CommandKind::Split
                    | CommandKind::Layout
                    | CommandKind::Rename
                    | CommandKind::Kill
                    | CommandKind::Window
            ) && let Some(resource) = self.drawer_target()
            {
                self.dismiss_drawer();
                self.execute_command_on_resource(kind, resource, None);
                return;
            }
            if matches!(
                kind,
                CommandKind::Resume
                    | CommandKind::List
                    | CommandKind::Rename
                    | CommandKind::Split
                    | CommandKind::Kill
                    | CommandKind::Window
            ) {
                self.composer.set_value(format!("/{} @", kind.name()));
                self.mention_selected = 0;
                self.drawer.popup = Default::default();
                return;
            }
        }
        // Matrix commands open a second, explicit selection step on Home.
        if !nested && plain {
            self.drawer.step = match kind {
                CommandKind::Resume
                | CommandKind::Rename
                | CommandKind::Kill
                | CommandKind::Split
                | CommandKind::Window
                | CommandKind::List => Some((
                    kind,
                    self.composer.value().to_owned(),
                    self.palette_selected,
                )),
                _ => None,
            };
        }
        self.dismiss_drawer();
        self.execute_text(&text);
    }

    pub(super) fn handle_drawer_event(&mut self, event: &Event) -> Option<bool> {
        if self.desktop.inline_rename.is_some()
            || self.desktop.context_menu.is_some()
            || self.preview_search.active
        {
            return None;
        }
        let active = self.drawer_active();
        if let Event::Mouse(mouse) = event {
            if !self.config.mouse || self.desktop.drag.is_some() {
                return None;
            }
            return self.drawer_mouse(*mouse, active);
        }
        if !active {
            if matches!(event, Event::Key(_) | Event::Paste(_)) {
                self.drawer.pressed = None;
            }
            if matches!(event,Event::Key(k) if k.code==KeyCode::Esc && k.kind!=KeyEventKind::Release)
                && self.views.top().is_none()
                && self.composer.value().is_empty()
                && self.drawer.step.take().is_some()
            {
                self.matrix_action = MatrixAction::Open;
                self.status.clear();
                return Some(true);
            }
            return None;
        }
        match event {
            Event::Paste(text) => {
                self.composer
                    .insert_str(&text.replace("\r\n", " ").replace(['\r', '\n', '\t'], " "));
                self.palette_selected = 0;
                self.mention_selected = 0;
                self.drawer.popup = Default::default();
                self.drawer.pressed = None;
                Some(true)
            }
            Event::Key(key) if key.kind != KeyEventKind::Release => {
                self.drawer.pressed = None;
                match key.code {
                    KeyCode::Esc => self.dismiss_drawer(),
                    KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        return None;
                    }
                    KeyCode::Enter => self.submit_drawer(),
                    KeyCode::BackTab => {}
                    _ => {
                        let old = self.composer.value().to_owned();
                        self.composer_key(*key);
                        if self.composer.value() != old {
                            self.drawer.popup = Default::default();
                            if self.drawer.suspended.is_some()
                                && !self.composer.value().starts_with('/')
                            {
                                self.dismiss_drawer();
                            }
                        }
                    }
                }
                Some(true)
            }
            _ => Some(false),
        }
    }

    fn drawer_mouse(&mut self, mouse: MouseEvent, active: bool) -> Option<bool> {
        let point = (mouse.column, mouse.row).into();
        let popup = &self.drawer.popup;
        let hit = if active {
            popup
                .rows
                .iter()
                .find(|(r, _)| r.contains(point))
                .map(|(_, idx)| Hit::Row(*idx))
        } else if self.views.top().is_none() && self.composer.value().is_empty() {
            if self.drawer.next.contains(point) {
                Some(Hit::Next(match self.matrix.selection() {
                    Some(MatrixSelection::Window(s, w)) => {
                        Some(Target::Window(s.id.clone(), w.id.clone()))
                    }
                    Some(MatrixSelection::Session(s) | MatrixSelection::NewWindow(s)) => {
                        Some(Target::Session(s.id.clone()))
                    }
                    _ => None,
                }))
            } else if self.drawer.back.contains(point) {
                Some(Hit::Back)
            } else if self.drawer.field.contains(point) {
                Some(Hit::Open)
            } else {
                None
            }
        } else {
            None
        };
        let mentions = self.active_mention().is_some();
        let selected = if mentions {
            &mut self.mention_selected
        } else {
            &mut self.palette_selected
        };
        match mouse.kind {
            MouseEventKind::Moved | MouseEventKind::Drag(MouseButton::Left)
                if active || self.drawer.pressed.is_some() =>
            {
                if self.drawer.pressed != hit {
                    self.drawer.pressed = None;
                }
                if let Some(Hit::Row(idx)) = hit
                    && *selected != idx
                {
                    *selected = idx;
                    return Some(true);
                }
                Some(false)
            }
            MouseEventKind::Down(MouseButton::Left) if hit.is_some() => {
                if let Some(Hit::Row(idx)) = hit {
                    *selected = idx;
                }
                self.drawer.pressed = hit;
                Some(true)
            }
            MouseEventKind::Up(MouseButton::Left) if self.drawer.pressed.is_some() => {
                if self.drawer.pressed.take() == hit {
                    match hit? {
                        Hit::Row(idx) => {
                            *selected = idx;
                            self.submit_drawer();
                        }
                        Hit::Open => self.open_universal_palette(),
                        Hit::Back => {
                            self.open_universal_palette();
                            if let Some((_, query, row)) = &self.drawer.step {
                                self.composer.set_value(query);
                                self.palette_selected = *row;
                            }
                        }
                        Hit::Next(_) => self.activate_matrix_selection(),
                    }
                }
                Some(true)
            }
            MouseEventKind::Down(_) if active => {
                if !popup.area.contains(point) && !self.drawer.field.contains(point) {
                    self.dismiss_drawer();
                }
                Some(true)
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown if active => {
                let code = if mouse.kind == MouseEventKind::ScrollUp {
                    KeyCode::Up
                } else {
                    KeyCode::Down
                };
                self.composer_key(KeyEvent::from(code));
                Some(true)
            }
            _ if active => Some(false),
            _ => None,
        }
    }

    pub(super) fn render_subview_drawer(&mut self, frame: &mut Frame, area: Rect) {
        if self.drawer.suspended.is_none() || area.is_empty() {
            return;
        }
        let theme = self.theme;
        let input = Rect::new(area.x, area.bottom() - 1, area.width, 1);
        self.drawer.field = input;
        frame.render_widget(Clear, input);
        ui::render_composer_line(
            frame,
            input,
            &self.composer,
            ComposerMode::CommandJump,
            theme.accent,
            false,
            theme,
        );
        let target = self.drawer_target().map(|r| r.label());
        let matches = self.palette();
        let items = matches
            .iter()
            .map(|m| CommandItem {
                name: m.command.name,
                description: commands::description_for(m.command.kind, theme.language),
                alias: m.alias,
                indices: &m.indices,
            })
            .collect::<Vec<_>>();
        self.drawer.popup = if !items.is_empty() {
            ui::render_command_drawer(
                frame,
                input,
                &items,
                self.palette_selected,
                target.as_deref(),
                theme,
            )
        } else if self.active_mention().is_some() {
            let mentions = self.mention_candidates();
            let items = mentions
                .iter()
                .map(|m| ui::MentionItem {
                    token: &m.token,
                    kind_badge: m.kind_badge,
                    detail: &m.detail,
                    indices: &m.indices,
                })
                .collect::<Vec<_>>();
            ui::render_mention_popup(frame, input, &items, self.mention_selected, theme)
        } else {
            Default::default()
        };
    }

    pub(super) fn render_target_step(&mut self, frame: &mut Frame) {
        self.drawer.next = Rect::default();
        self.drawer.back = Rect::default();
        let Some((kind, _, _)) = self.drawer.step else {
            return;
        };
        if !matches!(
            (kind, self.matrix_action),
            (CommandKind::Split, MatrixAction::Split)
                | (CommandKind::Rename, MatrixAction::Rename(_))
                | (CommandKind::Kill, MatrixAction::Kill(_))
                | (CommandKind::Resume, MatrixAction::Open)
                | (CommandKind::Window, MatrixAction::Window)
                | (CommandKind::List, MatrixAction::Inspect)
        ) {
            self.drawer.clear_step();
            return;
        }
        let field = self.drawer.field;
        if !self.composer.value().is_empty()
            || field.width < 23
            || field.height == 0
            || self.composer_mode != ComposerMode::CommandJump
        {
            return;
        }
        let theme = self.theme;
        let command = format!(" /{} ", kind.name());
        let go = if theme.ascii {
            "[Enter]"
        } else {
            match kind {
                CommandKind::Resume => theme.tr("[Enter] Open", "[Enter] 进入"),
                CommandKind::Split => theme.tr("[Enter] Arrange", "[Enter] 排布"),
                CommandKind::Kill => theme.tr("[Enter] Review", "[Enter] 核对"),
                _ => theme.tr("[Enter] Next", "[Enter] 下一步"),
            }
        };
        let width = go.width() as u16;
        let line = Rect::new(
            field.x + 1,
            field.y + field.height / 2,
            field.width.saturating_sub(2),
            1,
        );
        let name = match self.matrix.selection() {
            Some(MatrixSelection::Session(s)) => s.name.clone(),
            Some(MatrixSelection::Window(_, w)) => format!("{}:{}", w.session_name, w.name),
            Some(MatrixSelection::NewWindow(_)) => theme.tr("New window", "新建窗口").to_owned(),
            _ => theme.tr("New session", "新建会话").to_owned(),
        };
        frame.render_widget(Clear, line);
        self.drawer.back = Rect::new(
            line.x,
            line.y,
            (command.width() as u16).min(line.width.saturating_sub(width)),
            1,
        );
        self.drawer.next = Rect::new(line.right() - width, line.y, width, 1);
        let label = Rect::new(
            self.drawer.back.right(),
            line.y,
            self.drawer.next.x.saturating_sub(self.drawer.back.right()),
            1,
        );
        let hint = if label.width < 26 || theme.ascii {
            " > "
        } else {
            theme.tr("  › Choose target · ", "  › 选择目标 · ")
        };
        frame.render_widget(
            Paragraph::new(command).style(theme.selected_style()),
            self.drawer.back,
        );
        frame.render_widget(
            Paragraph::new(format!("{hint}{name}")).style(theme.style(theme.text)),
            label,
        );
        frame.render_widget(
            Paragraph::new(go).style(theme.style(theme.accent)),
            self.drawer.next,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tmux::{SocketSpec, TmuxClient};
    use ratatui::{Terminal, backend::TestBackend};

    fn workspace(run: impl FnOnce(&mut App<'_>)) {
        let tmp = tempfile::Builder::new()
            .prefix("jm-draw-")
            .tempdir_in("/tmp")
            .unwrap();
        let tmux = TmuxClient::new(SocketSpec::Path(tmp.path().join("tmux.sock")))
            .with_config_file("/dev/null");
        struct Cleanup<'a>(&'a TmuxClient);
        impl Drop for Cleanup<'_> {
            fn drop(&mut self) {
                let _ = self.0.kill_server();
            }
        }
        let _cleanup = Cleanup(&tmux);
        let session = tmux.new_session("studio", tmp.path()).unwrap();
        let first = tmux.list_windows(None).unwrap().remove(0);
        tmux.rename_window(&first.id, "editor").unwrap();
        tmux.new_window(&session.id, Some("build"), None).unwrap();
        let mut app = App::with_config(
            &tmux,
            AppOptions::default(),
            Config {
                mouse: true,
                ..Default::default()
            },
            None,
        );
        app.matrix.select_window(&session.id, &first.id);
        app.refresh_home_preview();
        run(&mut app)
    }

    fn draw(app: &mut App<'_>) {
        let mut term = Terminal::new(TestBackend::new(120, 34)).unwrap();
        term.draw(|f| app.render(f)).unwrap();
    }
    fn key(app: &mut App<'_>, k: KeyCode) {
        app.handle_event(Event::Key(KeyEvent::from(k)));
    }
    fn type_text(app: &mut App<'_>, s: &str) {
        for c in s.chars() {
            key(app, KeyCode::Char(c))
        }
    }
    fn pointer(app: &mut App<'_>, rect: Rect, kind: MouseEventKind) {
        assert!(!rect.is_empty());
        app.handle_event(Event::Mouse(MouseEvent {
            kind,
            column: rect.x,
            row: rect.y,
            modifiers: KeyModifiers::NONE,
        }));
    }
    fn click(app: &mut App<'_>, rect: Rect) {
        pointer(app, rect, MouseEventKind::Down(MouseButton::Left));
        pointer(app, rect, MouseEventKind::Up(MouseButton::Left));
    }

    #[test]
    fn command_hit_tracks_hover_and_commits_only_on_matching_release() {
        workspace(|app| {
            draw(app);
            click(app, app.drawer.field);
            draw(app);
            let i = app
                .palette()
                .iter()
                .position(|r| r.command.kind == CommandKind::Split)
                .unwrap();
            let (row, _) = app.drawer.popup.rows[i];
            let previous = app.matrix.selected_target_info();
            pointer(app, row, MouseEventKind::Moved);
            assert_eq!(app.palette_selected, i);
            draw(app);
            assert_eq!(app.drawer.popup.rows[i].0, row);
            pointer(app, row, MouseEventKind::Down(MouseButton::Left));
            app.handle_event(Event::FocusLost);
            pointer(app, row, MouseEventKind::Up(MouseButton::Left));
            assert_eq!(app.composer.value(), "/");
            pointer(app, row, MouseEventKind::Down(MouseButton::Left));
            pointer(
                app,
                app.drawer.popup.rows[0].0,
                MouseEventKind::Drag(MouseButton::Left),
            );
            pointer(app, row, MouseEventKind::Up(MouseButton::Left));
            assert!(app.drawer_active());
            assert_eq!(app.matrix.selected_target_info(), previous);
            click(app, row);
            assert_eq!(app.matrix_action, MatrixAction::Split);
            draw(app);
            click(app, app.drawer.back);
            assert_eq!(app.palette_selected, i);
            key(app, KeyCode::Enter);
            draw(app);
            click(app, app.drawer.next);
            assert!(matches!(app.views.top(), Some(View::Split(_))));
            assert_eq!(app.tmux.list_windows(None).unwrap().len(), 2);
        });
    }

    #[test]
    fn nested_commands_preserve_layout_focus_and_anchor() {
        workspace(|app| {
            type_text(app, "/分屏");
            key(app, KeyCode::Enter);
            key(app, KeyCode::Enter);
            type_text(app, "hp");
            let draft = |app: &App<'_>| match app.views.top() {
                Some(View::Split(studio)) => (
                    studio.root.clone(),
                    studio.selected_slot,
                    studio.window_cursor,
                ),
                _ => panic!("expected split draft"),
            };
            let before = draft(app);
            type_text(app, "/改名");
            draw(app);
            assert!(app.drawer_active());
            key(app, KeyCode::Esc);
            assert_eq!(draft(app), before);
            type_text(app, "/expose");
            key(app, KeyCode::Enter);
            key(app, KeyCode::Right);
            let Some(View::Expose(wall)) = app.views.top() else {
                panic!("missing expose")
            };
            let selected = wall.tiles[wall.selected].window.id.clone();
            type_text(app, "/split");
            key(app, KeyCode::Enter);
            let Some(View::Split(nested)) = app.views.top() else {
                panic!("missing nested split")
            };
            assert_eq!(nested.anchor_window_id.as_ref(), Some(&selected));
            key(app, KeyCode::Esc);
            key(app, KeyCode::Esc);
            assert_eq!(draft(app), before);
            assert_eq!(app.tmux.list_windows(None).unwrap().len(), 2);
        });
    }

    #[test]
    fn outside_click_dismisses_without_hitting_menubar_and_mention_click_uses_target() {
        workspace(|app| {
            type_text(app, "/");
            draw(app);
            let menu = app
                .desktop
                .menubar_hits
                .iter()
                .find(|(_, id)| *id == ui::MenubarItem::TabExpose)
                .unwrap()
                .0;
            click(app, menu);
            assert!(app.views.top().is_none());
            assert!(!app.drawer_active());
            type_text(app, "/split @studio:1");
            let idx = app
                .mention_candidates()
                .iter()
                .position(|c| matches!(&c.resource,Resource::Window(w) if w.name=="build"))
                .unwrap();
            draw(app);
            click(app, app.drawer.popup.rows[idx].0);
            let Some(View::Split(studio)) = app.views.top() else {
                panic!("expected split")
            };
            let window = app.home_windows.iter().find(|w| w.name == "build").unwrap();
            assert_eq!(studio.anchor_window_id.as_ref(), Some(&window.id));
        });
    }
}
