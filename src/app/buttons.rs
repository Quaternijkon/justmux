//! Button presses commit on release so moving away can cancel an action.
use std::{mem::Discriminant, path::PathBuf};

use ratatui::layout::Rect;

use super::SplitToolbarAction;
use super::{App, MatrixAction, MatrixHitTarget, MatrixSelection, ResourceAction, Target, View};
use crate::ui::{ControllerAction, HomeQuickAction, MenubarItem, PreviewAction, TileControl};

#[derive(Debug, Clone, PartialEq, Eq)]
enum ButtonId {
    Menubar(MenubarItem),
    Preview(PreviewAction),
    Controller(ControllerAction),
    Quick(HomeQuickAction),
    MatrixTab(MatrixAction),
    Create(MatrixHitTarget),
    Split(SplitToolbarAction),
    Expose(Target, TileControl),
    Menu(String, usize, String),
    ResourceAction(Target, ResourceAction),
    Config(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ButtonPress {
    rect: Rect,
    id: ButtonId,
    view: Option<Discriminant<View>>,
    target: Option<Target>,
    selected_item: Option<String>,
    snapshot_path: Option<PathBuf>,
    activate: bool,
}

impl ButtonPress {
    fn same_target(&self, other: &Self) -> bool {
        self.rect == other.rect
            && self.id == other.id
            && self.view == other.view
            && self.target == other.target
            && self.selected_item == other.selected_item
            && self.snapshot_path == other.snapshot_path
    }
}

impl App<'_> {
    pub(super) fn cancel_button_press(&mut self) -> bool {
        self.desktop.pressed_button.take().is_some()
    }

    pub(super) fn arm_button_at(&mut self, col: u16, row: u16) -> bool {
        let Some(mut pressed) = self.button_at(col, row) else {
            self.desktop.pressed_button = None;
            return false;
        };
        // Menu and setting rows still focus on Down. A first click on another
        // row selects it, while activating the selected row waits for Up.
        if let Some(list) = self.subview_list_rect {
            match (&pressed.id, self.views.0.last_mut()) {
                (ButtonId::ResourceAction(..), Some(View::Actions(_, selected)))
                | (ButtonId::Config(_), Some(View::Config { selected })) => {
                    let clicked = Self::list_scroll_offset(*selected, list.height)
                        + usize::from(row.saturating_sub(list.y));
                    pressed.activate = clicked == *selected;
                    *selected = clicked;
                }
                _ => {}
            }
        }
        if matches!(pressed.id, ButtonId::Config(_)) && !pressed.activate {
            self.config_note = None;
        }
        self.desktop.pressed_button = Some(pressed);
        self.desktop.drag = None;
        true
    }

    pub(super) fn cancel_button_if_moved(&mut self, col: u16, row: u16) -> bool {
        if self.desktop.pressed_button.is_some()
            && !self.button_at(col, row).as_ref().is_some_and(|current| {
                self.desktop
                    .pressed_button
                    .as_ref()
                    .is_some_and(|pressed| pressed.same_target(current))
            })
        {
            return self.cancel_button_press();
        }
        false
    }

    /// `Some` consumes a release belonging to a button, including cancellation.
    pub(super) fn release_button_at(&mut self, col: u16, row: u16) -> Option<bool> {
        let pressed = self.desktop.pressed_button.take()?;
        Some(
            if pressed.activate
                && self
                    .button_at(col, row)
                    .as_ref()
                    .is_some_and(|current| pressed.same_target(current))
            {
                self.handle_mouse_left_down(col, row)
            } else {
                true
            },
        )
    }

    fn button_at(&self, col: u16, row: u16) -> Option<ButtonPress> {
        let pt = (col, row).into();
        if self.desktop.inline_rename.is_some() {
            return None;
        }
        let hit = if let Some(menu) = self.desktop.context_menu.as_ref() {
            if let Some((rect, index)) = self
                .desktop
                .overlay_layout
                .menu_item_hits
                .iter()
                .find(|(r, _)| r.contains(pt))
            {
                let entry = menu.items.get(*index)?;
                Some((
                    *rect,
                    ButtonId::Menu(menu.title.clone(), *index, format!("{:?}", entry.action)),
                ))
            } else if menu.from_menubar {
                self.desktop
                    .menubar_hits
                    .iter()
                    .find(|(r, _)| r.contains(pt))
                    .map(|(rect, item)| (*rect, ButtonId::Menubar(*item)))
            } else {
                None
            }
        } else if let Some((rect, item)) = self
            .desktop
            .menubar_hits
            .iter()
            .find(|(r, _)| r.contains(pt))
        {
            Some((*rect, ButtonId::Menubar(*item)))
        } else if self.desktop.sash_hits.iter().any(|(r, _)| r.contains(pt)) {
            None
        } else if let Some((rect, action)) = self
            .preview_action_hits
            .iter()
            .find(|(r, _)| r.contains(pt))
        {
            Some((*rect, ButtonId::Preview(*action)))
        } else if self
            .desktop
            .preview_layout
            .scrollbar_track_rect
            .is_some_and(|r| r.contains(pt))
            || self
                .desktop
                .preview_layout
                .content_rect
                .is_some_and(|r| r.contains(pt))
        {
            None
        } else if let Some((rect, action)) =
            self.controller_hits.iter().find(|(r, _)| r.contains(pt))
        {
            Some((*rect, ButtonId::Controller(*action)))
        } else {
            match self.views.top() {
                None => self
                    .quick_action_hits
                    .iter()
                    .find(|(r, _)| r.contains(pt))
                    .map(|(r, a)| (*r, ButtonId::Quick(*a)))
                    .or_else(|| {
                        self.tab_hits
                            .iter()
                            .find(|(r, _)| r.contains(pt))
                            .map(|(r, a)| (*r, ButtonId::MatrixTab(*a)))
                    })
                    .or_else(|| {
                        self.matrix_hits
                            .iter()
                            .find(|hit| {
                                hit.rect.contains(pt)
                                    && matches!(
                                        hit.target,
                                        MatrixHitTarget::NewWindow(_) | MatrixHitTarget::NewSession
                                    )
                            })
                            .map(|hit| (hit.rect, ButtonId::Create(hit.target.clone())))
                    }),
                Some(View::Expose(state)) => self.desktop.expose_hits.iter().find_map(|hit| {
                    let (rect, control) = hit.control_hits.iter().find(|(r, _)| r.contains(pt))?;
                    let tile = state.tiles.get(hit.tile_index)?;
                    Some((
                        *rect,
                        ButtonId::Expose(
                            Target::Window(tile.window.session_id.clone(), tile.window.id.clone()),
                            *control,
                        ),
                    ))
                }),
                Some(View::Split(studio)) => studio
                    .toolbar_hits
                    .iter()
                    .find(|(r, _)| r.contains(pt))
                    .map(|(r, a)| (*r, ButtonId::Split(*a))),
                Some(View::Actions(resource, selected)) => {
                    let rect = self.subview_list_rect.filter(|r| r.contains(pt))?;
                    let index = Self::list_scroll_offset(*selected, rect.height)
                        + usize::from(row - rect.y);
                    let action = self.resource_actions(resource).get(index)?.1;
                    Some((
                        Rect::new(rect.x, row, rect.width, 1),
                        ButtonId::ResourceAction(resource.target(), action),
                    ))
                }
                Some(View::Config { selected }) => {
                    let rect = self.subview_list_rect.filter(|r| r.contains(pt))?;
                    let index = Self::list_scroll_offset(*selected, rect.height)
                        + usize::from(row - rect.y);
                    (index < super::CONFIG_ITEM_COUNT).then_some((
                        Rect::new(rect.x, row, rect.width, 1),
                        ButtonId::Config(index),
                    ))
                }
                _ => None,
            }
        }?;
        let (selected_item, snapshot_path) = match self.views.top() {
            Some(View::Clients(state)) => (
                state.clients.get(state.selected).map(|c| c.name.clone()),
                None,
            ),
            Some(View::Buffers(state)) => (
                state.buffers.get(state.selected).map(|b| b.name.clone()),
                None,
            ),
            Some(View::Snapshots(state)) => (
                Some(format!("{}", state.pending_delete.is_some())),
                state.snapshots.get(state.selected).map(|s| s.path.clone()),
            ),
            Some(View::Split(studio)) => (
                Some(format!(
                    "{}:{:?}:{}:{:?}:{:?}",
                    studio.anchor_session_id,
                    studio.anchor_window_id,
                    studio.selected_slot,
                    studio.root,
                    studio.sync_panes
                )),
                None,
            ),
            _ => (None, None),
        };
        let target = match self.views.top() {
            Some(View::LayoutStudio(state)) => Some(Target::Pane(state.pane_id.clone())),
            Some(View::Actions(resource, _)) => Some(resource.target()),
            _ => self
                .focused_or_active_pane()
                .map(|p| Target::Pane(p.id))
                .or_else(|| self.preview_target.clone()),
        };
        // A create row's underlying session can move to another column after a refresh.
        let selected_item = if let ButtonId::Create(ref matrix_hit) = hit.1 {
            match self.matrix.resolve_hit(matrix_hit) {
                Some(MatrixSelection::NewWindow(session)) => Some(session.id.to_string()),
                Some(MatrixSelection::NewSession) => Some("new-session".into()),
                _ => return None,
            }
        } else {
            selected_item
        };
        Some(ButtonPress {
            rect: hit.0,
            id: hit.1,
            view: self.views.top().map(std::mem::discriminant),
            target,
            selected_item,
            snapshot_path,
            activate: true,
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use crate::{
        app::AppOptions,
        config::Config,
        tmux::{SocketSpec, Tmux, TmuxClient},
    };
    use crossterm::event::{
        Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
    };
    use ratatui::{Terminal, backend::TestBackend};

    struct Fixture {
        _directory: tempfile::TempDir,
        client: TmuxClient,
    }

    impl Fixture {
        fn new() -> Self {
            let directory = tempfile::tempdir().unwrap();
            let socket = directory.path().join("tmux.sock");
            let output = std::process::Command::new("tmux")
                .arg("-S")
                .arg(&socket)
                .args([
                    "-f",
                    "/dev/null",
                    "new-session",
                    "-d",
                    "-s",
                    "buttons",
                    "-x",
                    "120",
                    "-y",
                    "32",
                    "/bin/sleep",
                    "180",
                ])
                .env_remove("TMUX")
                .env_remove("TMUX_PANE")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            Self {
                _directory: directory,
                client: TmuxClient::new(SocketSpec::Path(socket)).with_config_file("/dev/null"),
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = self.client.kill_server();
        }
    }

    fn draw(app: &mut App<'_>) {
        let mut terminal = Terminal::new(TestBackend::new(120, 32)).unwrap();
        terminal.draw(|frame| app.render(frame)).unwrap();
    }

    fn mouse(app: &mut App<'_>, kind: MouseEventKind, x: u16, y: u16) {
        app.handle_event(Event::Mouse(MouseEvent {
            kind,
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        }));
    }

    fn down(app: &mut App<'_>, rect: Rect) {
        mouse(app, MouseEventKind::Down(MouseButton::Left), rect.x, rect.y);
    }
    fn up(app: &mut App<'_>, rect: Rect) {
        mouse(app, MouseEventKind::Up(MouseButton::Left), rect.x, rect.y);
    }

    #[test]
    fn menubar_buttons_commit_on_release_and_cancel_when_pointer_leaves() {
        let fixture = Fixture::new();
        let mut app = App::with_config(
            &fixture.client,
            AppOptions::default(),
            Config::default(),
            None,
        );
        draw(&mut app);
        let rect = app
            .desktop
            .menubar_hits
            .iter()
            .find(|(_, item)| *item == MenubarItem::LanguageToggle)
            .unwrap()
            .0;
        let language = app.theme.language;
        down(&mut app, rect);
        assert_eq!(app.theme.language, language);
        up(&mut app, rect);
        assert_ne!(app.theme.language, language);
        let language = app.theme.language;
        draw(&mut app);
        let rect = app
            .desktop
            .menubar_hits
            .iter()
            .find(|(_, item)| *item == MenubarItem::LanguageToggle)
            .unwrap()
            .0;
        for motion in [
            MouseEventKind::Moved,
            MouseEventKind::Drag(MouseButton::Left),
        ] {
            down(&mut app, rect);
            mouse(&mut app, motion, 0, 0);
            mouse(&mut app, motion, rect.x, rect.y);
            up(&mut app, rect);
            assert_eq!(app.theme.language, language);
        }
        down(&mut app, rect);
        mouse(&mut app, MouseEventKind::Up(MouseButton::Left), 0, 0);
        assert_eq!(app.theme.language, language);
        down(&mut app, rect);
        assert!(app.cancel_button_press());
        up(&mut app, rect);
        assert_eq!(app.theme.language, language);
        down(&mut app, rect);
        app.handle_event(Event::FocusLost);
        up(&mut app, rect);
        assert_eq!(app.theme.language, language);
        down(&mut app, rect);
        app.handle_event(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
        up(&mut app, rect);
        assert_eq!(app.theme.language, language);
        assert!(app.exit().is_none());
    }

    #[test]
    fn preview_controller_split_and_context_menu_buttons_wait_for_release() {
        let fixture = Fixture::new();
        let mut app = App::with_config(
            &fixture.client,
            AppOptions::default(),
            Config::default(),
            None,
        );
        draw(&mut app);
        let search = app
            .preview_action_hits
            .iter()
            .find(|(_, action)| *action == PreviewAction::Search)
            .unwrap()
            .0;
        down(&mut app, search);
        assert!(!app.preview_search.active);
        up(&mut app, search);
        assert!(app.preview_search.active);
        app.handle_event(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
        app.open_layout_studio(None);
        draw(&mut app);
        let sync = app
            .controller_hits
            .iter()
            .find(|(_, action)| *action == ControllerAction::ToggleSync)
            .unwrap()
            .0;
        let window = fixture.client.list_windows(None).unwrap()[0].clone();
        down(&mut app, sync);
        assert!(!fixture.client.list_windows(None).unwrap()[0].synchronized);
        up(&mut app, sync);
        assert!(fixture.client.list_windows(None).unwrap()[0].synchronized);
        draw(&mut app);
        down(&mut app, sync);
        mouse(&mut app, MouseEventKind::Moved, 0, 0);
        up(&mut app, sync);
        assert!(fixture.client.list_windows(None).unwrap()[0].synchronized);
        fixture
            .client
            .set_synchronize_panes(&window.id, false)
            .unwrap();
        app.open_split_from_menubar();
        draw(&mut app);
        let (split, before) = match app.views.top().unwrap() {
            View::Split(studio) => (
                studio
                    .toolbar_hits
                    .iter()
                    .find(|(_, action)| *action == SplitToolbarAction::SplitHorizontal)
                    .unwrap()
                    .0,
                studio.root.leaf_count(),
            ),
            _ => panic!("split studio missing"),
        };
        down(&mut app, split);
        assert!(
            matches!(app.views.top(), Some(View::Split(studio)) if studio.root.leaf_count() == before)
        );
        up(&mut app, split);
        assert!(
            matches!(app.views.top(), Some(View::Split(studio)) if studio.root.leaf_count() == before + 1)
        );
        app.views = super::super::ViewStack::default();
        app.open_background_context_menu((12, 5));
        draw(&mut app);
        let new = app.desktop.overlay_layout.menu_item_hits[0].0;
        down(&mut app, new);
        mouse(&mut app, MouseEventKind::Moved, 0, 0);
        up(&mut app, new);
        assert!(app.desktop.context_menu.is_some());
        assert!(app.views.top().is_none());
        down(&mut app, new);
        assert!(app.desktop.context_menu.is_some());
        assert!(app.views.top().is_none());
        up(&mut app, new);
        assert!(app.desktop.context_menu.is_none());
        assert!(matches!(app.views.top(), Some(View::DualForm(_))));
    }

    #[test]
    fn expose_controls_and_home_quick_actions_commit_on_release() {
        let fixture = Fixture::new();
        let mut app = App::with_config(
            &fixture.client,
            AppOptions::default(),
            Config::default(),
            None,
        );
        draw(&mut app);
        let quick = app
            .quick_action_hits
            .iter()
            .find(|(_, action)| *action == HomeQuickAction::Layout)
            .unwrap()
            .0;
        down(&mut app, quick);
        assert!(app.views.top().is_none());
        up(&mut app, quick);
        assert!(matches!(app.views.top(), Some(View::LayoutStudio(_))));
        app.open_expose_view();
        draw(&mut app);
        let close = app.desktop.expose_hits[0]
            .control_hits
            .iter()
            .find(|(_, control)| *control == TileControl::Close)
            .unwrap()
            .0;
        down(&mut app, close);
        assert!(matches!(app.views.top(), Some(View::Expose(_))));
        mouse(&mut app, MouseEventKind::Moved, 0, 0);
        up(&mut app, close);
        assert!(matches!(app.views.top(), Some(View::Expose(_))));
        down(&mut app, close);
        up(&mut app, close);
        assert!(matches!(app.views.top(), Some(View::Confirm(_))));
        assert_eq!(fixture.client.list_windows(None).unwrap().len(), 1);
    }

    #[test]
    fn setting_rows_focus_on_down_and_only_change_when_selected_row_is_released() {
        let fixture = Fixture::new();
        let mut app = App::with_config(
            &fixture.client,
            AppOptions::default(),
            Config::default(),
            None,
        );
        app.views.push(View::Config { selected: 0 });
        draw(&mut app);
        let list = app.subview_list_rect.unwrap();
        let row = Rect::new(list.x, list.y + 1, list.width, 1);
        let original = app.config.clone();
        down(&mut app, row);
        assert!(matches!(
            app.views.top(),
            Some(View::Config { selected: 1 })
        ));
        assert_eq!(app.config, original);
        up(&mut app, row);
        assert_eq!(app.config, original);
        draw(&mut app);
        down(&mut app, row);
        assert_eq!(app.config, original);
        up(&mut app, row);
        assert_ne!(app.config, original);
    }
}
