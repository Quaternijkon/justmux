#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use justmux::app::{App, AppOptions, Exit};
use justmux::tmux::{SocketSpec, SplitDirection, Target, Tmux, TmuxClient, Window};
use ratatui::{Terminal, backend::TestBackend};

struct Server {
    client: TmuxClient,
    _directory: tempfile::TempDir,
}

impl Server {
    fn new() -> Self {
        let directory = tempfile::Builder::new()
            .prefix("jm-assist-")
            .tempdir_in("/tmp")
            .unwrap();
        let client = TmuxClient::new(SocketSpec::Path(directory.path().join("tmux.sock")))
            .with_config_file("/dev/null");
        client.new_session("assist", Path::new("/tmp")).unwrap();
        let window = client.list_windows(None).unwrap().remove(0);
        client.rename_window(&window.id, "editor-anchor").unwrap();
        Self {
            client,
            _directory: directory,
        }
    }

    fn source(&self) -> Window {
        let session = self.client.list_sessions().unwrap().remove(0);
        self.client
            .new_window(&session.id, Some("build-task"), None)
            .unwrap()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.client.kill_server();
    }
}

fn key(app: &mut App<'_>, code: KeyCode) {
    app.handle_event(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)));
}

fn render(app: &mut App<'_>, width: u16, height: u16) -> Terminal<TestBackend> {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| app.render(frame)).unwrap();
    terminal
}

fn click_text(app: &mut App<'_>, text: &str) {
    let terminal = render(app, 144, 40);
    let buffer = terminal.backend().buffer();
    let position = (0..buffer.area.height)
        .find_map(|y| {
            let row: String = (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect();
            row.find(text)
                .map(|byte| (row[..byte].chars().count() as u16 + 1, y))
        })
        .unwrap_or_else(|| panic!("Missing {text}\n{}", terminal.backend()));
    for kind in [
        MouseEventKind::Down(MouseButton::Left),
        MouseEventKind::Up(MouseButton::Left),
    ] {
        app.handle_event(Event::Mouse(MouseEvent {
            kind,
            column: position.0,
            row: position.1,
            modifiers: KeyModifiers::NONE,
        }));
    }
}

fn studio(server: &Server) -> App<'_> {
    App::new(
        &server.client,
        AppOptions {
            initial_command: Some("/split @assist:0".into()),
        },
    )
}

#[test]
fn candidate_click_adds_adjacent_draft_and_cancel_preserves_both_windows() {
    let server = Server::new();
    let source = server.source();
    let before = server.client.list_panes(None).unwrap();
    let mut app = studio(&server);
    click_text(&mut app, "build-task");
    assert!(app.exit().is_none());
    let screen = render(&mut app, 144, 40).backend().to_string();
    assert!(screen.contains("#2"), "{screen}");
    assert!(screen.contains("editor-anchor"), "{screen}");
    assert!(screen.contains("source window closes"), "{screen}");
    assert!(screen.contains("focuses #2"), "{screen}");
    assert_eq!(server.client.list_panes(None).unwrap(), before);
    key(&mut app, KeyCode::Esc);
    assert_eq!(server.client.list_panes(None).unwrap(), before);
    assert!(
        server
            .client
            .list_windows(None)
            .unwrap()
            .iter()
            .any(|window| window.id == source.id)
    );
}

#[test]
fn keyboard_candidate_preview_keeps_anchor_and_space_stages_without_applying() {
    let server = Server::new();
    server.source();
    let mut app = studio(&server);
    key(&mut app, KeyCode::Down);
    let screen = render(&mut app, 144, 40).backend().to_string();
    assert!(screen.contains("Candidate preview"), "{screen}");
    assert!(screen.contains("editor-anchor"), "{screen}");
    key(&mut app, KeyCode::Char(' '));
    let screen = render(&mut app, 144, 40).backend().to_string();
    assert!(screen.contains("#2"), "{screen}");
    assert!(app.exit().is_none());
    assert_eq!(server.client.list_windows(None).unwrap().len(), 2);
    assert!(
        server
            .client
            .list_panes(None)
            .unwrap()
            .iter()
            .all(|pane| pane.index == 0)
    );
    for (width, height) in [(40, 10), (70, 16)] {
        let terminal = render(&mut app, width, height);
        let text = terminal.backend().to_string();
        assert!(
            text.contains("#2") && text.contains("Enter"),
            "{width}x{height}\n{text}"
        );
    }
}

#[test]
fn multi_pane_candidate_requires_explicit_choice_and_moves_only_chosen_process() {
    let server = Server::new();
    let source = server.source();
    let original = server
        .client
        .list_panes(Some(&source.id))
        .unwrap()
        .remove(0);
    server
        .client
        .rename_pane_title(&original.id, "builder-explicit")
        .unwrap();
    let chosen = server
        .client
        .split_pane(&original.id, SplitDirection::SideBySide)
        .unwrap();
    server
        .client
        .rename_pane_title(&chosen.id, "logs-explicit")
        .unwrap();
    let mut app = studio(&server);
    click_text(&mut app, "build-task");
    let screen = render(&mut app, 144, 40).backend().to_string();
    assert!(screen.contains("Choose source pane"), "{screen}");
    key(&mut app, KeyCode::Esc);
    let screen = render(&mut app, 144, 40).backend().to_string();
    assert!(!screen.contains("Choose source pane"), "{screen}");
    assert_eq!(server.client.list_panes(Some(&source.id)).unwrap().len(), 2);
    click_text(&mut app, "build-task");
    click_text(&mut app, "logs-explicit");
    assert!(app.exit().is_none());
    assert_eq!(server.client.list_panes(Some(&source.id)).unwrap().len(), 2);
    let screen = render(&mut app, 144, 40).backend().to_string();
    assert!(screen.contains("logs-explicit"), "{screen}");
    assert!(screen.contains("other source panes stay"), "{screen}");
    key(&mut app, KeyCode::Enter);
    let Some(Exit::Attach(Target::Window(_, destination))) = app.exit() else {
        panic!("{}", app.status());
    };
    let moved = server.client.list_panes(Some(destination)).unwrap();
    assert!(
        moved
            .iter()
            .any(|pane| pane.id == chosen.id && pane.pid == chosen.pid)
    );
    assert!(
        moved
            .iter()
            .find(|pane| pane.id == chosen.id)
            .unwrap()
            .active
    );
    let remaining = server.client.list_panes(Some(&source.id)).unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, original.id);
    assert_eq!(remaining[0].pid, original.pid);
}
