#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    path::Path,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use justmux::{
    app::{App, AppOptions},
    config::Config,
    tmux::{Session, SocketSpec, Tmux, TmuxClient, Window},
};
use ratatui::{Terminal, backend::TestBackend};

struct Server {
    socket: String,
    client: TmuxClient,
}

impl Server {
    fn new() -> Self {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let socket = format!("jm-window-links-{}-{stamp}-{seq}", std::process::id());
        Self {
            client: TmuxClient::new(SocketSpec::Name(socket.clone())).with_config_file("/dev/null"),
            socket,
        }
    }
    fn session(&self, name: &str) -> Session {
        self.client.new_session(name, Path::new("/tmp")).unwrap()
    }
    fn shared(&self, first: &Session, second: &Session) -> Window {
        let window = self
            .client
            .new_window(&first.id, Some("shared"), None)
            .unwrap();
        self.client
            .link_window_link(&first.id, &window.id, &second.id)
            .unwrap();
        window
    }
    fn has(&self, session: &Session, window: &Window) -> bool {
        self.client
            .list_windows(Some(&session.id))
            .unwrap()
            .iter()
            .any(|w| w.id == window.id)
    }
    fn command(&self, args: &[&str]) {
        let output = Command::new("tmux")
            .args(["-L", &self.socket, "-f", "/dev/null"])
            .args(args)
            .env_remove("TMUX")
            .env_remove("TMUX_PANE")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        let _ = Command::new("tmux")
            .args(["-L", &self.socket, "kill-server"])
            .env_remove("TMUX")
            .env_remove("TMUX_PANE")
            .output();
    }
}
fn key(app: &mut App<'_>, code: KeyCode) {
    app.handle_event(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)));
}
fn text(app: &mut App<'_>, value: &str) {
    for ch in value.chars() {
        key(app, KeyCode::Char(ch));
    }
}
fn app(server: &Server) -> App<'_> {
    App::with_config(
        &server.client,
        AppOptions::default(),
        Config::default(),
        None,
    )
}
fn screen(app: &mut App<'_>) -> String {
    let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
    terminal.draw(|frame| app.render(frame)).unwrap();
    terminal.backend().to_string()
}
fn open_close(app: &mut App<'_>) {
    text(app, "/kill");
    key(app, KeyCode::Enter);
    text(app, "shared");
    key(app, KeyCode::Enter);
}

#[test]
fn shared_move_and_swap_use_the_selected_session_link() {
    let server = Server::new();
    let a = server.session("a");
    let b = server.session("b");
    let c = server.session("c");
    let shared = server.shared(&a, &b);
    server
        .client
        .move_window_link(&a.id, &shared.id, &c.id)
        .unwrap();
    assert!(!server.has(&a, &shared));
    assert!(server.has(&b, &shared));
    assert!(server.has(&c, &shared));
    let neighbor = server
        .client
        .new_window(&c.id, Some("neighbor"), None)
        .unwrap();
    let before_b = server.client.list_windows(Some(&b.id)).unwrap();
    let c_shared = server
        .client
        .list_windows(Some(&c.id))
        .unwrap()
        .into_iter()
        .find(|w| w.id == shared.id)
        .unwrap();
    server
        .client
        .swap_window_links(&c.id, &shared.id, &c.id, &neighbor.id)
        .unwrap();
    let after_c = server.client.list_windows(Some(&c.id)).unwrap();
    assert_eq!(
        after_c.iter().find(|w| w.id == shared.id).unwrap().index,
        neighbor.index
    );
    assert_eq!(
        after_c.iter().find(|w| w.id == neighbor.id).unwrap().index,
        c_shared.index
    );
    assert_eq!(server.client.list_windows(Some(&b.id)).unwrap(), before_b);
}

#[test]
fn stale_source_links_fail_and_unlink_never_terminates_the_last_window_link() {
    let server = Server::new();
    let a = server.session("a");
    let b = server.session("b");
    let c = server.session("c");
    let shared = server.shared(&a, &b);
    server.client.unlink_window_link(&a.id, &shared.id).unwrap();
    assert!(server.has(&b, &shared));
    let before = server.client.list_windows(None).unwrap();
    assert!(
        server
            .client
            .move_window_link(&a.id, &shared.id, &c.id)
            .is_err()
    );
    assert!(
        server
            .client
            .link_window_link(&a.id, &shared.id, &c.id)
            .is_err()
    );
    assert!(server.client.kill_window_link(&a.id, &shared.id).is_err());
    let neighbor = server.client.list_windows(Some(&c.id)).unwrap().remove(0);
    assert!(
        server
            .client
            .swap_window_links(&a.id, &shared.id, &c.id, &neighbor.id)
            .is_err()
    );
    assert!(
        server
            .client
            .swap_window_links(&c.id, &neighbor.id, &a.id, &shared.id)
            .is_err()
    );
    assert!(server.client.unlink_window_link(&b.id, &shared.id).is_err());
    assert_eq!(server.client.list_windows(None).unwrap(), before);
    assert!(
        !server
            .client
            .list_panes(Some(&shared.id))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn shared_close_discloses_all_links_and_rechecks_them_before_killing() {
    let server = Server::new();
    let a = server.session("a");
    let b = server.session("b");
    let c = server.session("c");
    let shared = server.shared(&a, &b);
    let mut first = app(&server);
    open_close(&mut first);
    let confirm = screen(&mut first);
    assert!(
        confirm.contains("a:1") && confirm.contains("b:1"),
        "{confirm}"
    );
    text(&mut first, "y");
    key(&mut first, KeyCode::Enter);
    assert!(server.has(&a, &shared) && server.has(&b, &shared));

    let mut changed = app(&server);
    open_close(&mut changed);
    server
        .client
        .link_window_link(&a.id, &shared.id, &c.id)
        .unwrap();
    text(&mut changed, "yes");
    key(&mut changed, KeyCode::Enter);
    assert!(
        changed.status().contains("Window links changed"),
        "{}",
        changed.status()
    );
    assert!(server.has(&a, &shared) && server.has(&b, &shared) && server.has(&c, &shared));

    let mut confirmed = app(&server);
    open_close(&mut confirmed);
    text(&mut confirmed, "yes");
    key(&mut confirmed, KeyCode::Enter);
    assert!(!server.has(&a, &shared) && !server.has(&b, &shared) && !server.has(&c, &shared));
}

#[test]
fn shared_window_action_can_remove_only_one_link_and_preserve_its_process() {
    let server = Server::new();
    let a = server.session("a");
    let b = server.session("b");
    let shared = server.shared(&a, &b);
    let before = server.client.list_panes(Some(&shared.id)).unwrap();
    let mut app = app(&server);
    text(&mut app, "/window");
    key(&mut app, KeyCode::Enter);
    text(&mut app, "shared");
    key(&mut app, KeyCode::Enter);
    let actions = screen(&mut app);
    assert!(
        actions.contains("Remove only this session's link"),
        "{actions}"
    );
    key(&mut app, KeyCode::Up);
    key(&mut app, KeyCode::Up);
    key(&mut app, KeyCode::Enter);
    let confirmation = screen(&mut app);
    assert!(
        confirmation.contains("processes keep running"),
        "{confirmation}"
    );
    text(&mut app, "yes");
    key(&mut app, KeyCode::Enter);
    let links = server
        .client
        .list_windows(None)
        .unwrap()
        .into_iter()
        .filter(|w| w.id == shared.id)
        .count();
    assert_eq!(links, 1);
    let after = server.client.list_panes(Some(&shared.id)).unwrap();
    assert_eq!(after[0].id, before[0].id);
    assert_eq!(after[0].pid, before[0].pid);
    // The surviving link still points to the original running pane.
    server.command(&[
        "has-session",
        "-t",
        if server.has(&a, &shared) {
            a.id.as_str()
        } else {
            b.id.as_str()
        },
    ]);
}

#[test]
fn dragging_a_shared_window_moves_the_selected_column_link() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let server = Server::new();
    let a = server.session("sourceA");
    let b = server.session("linkedB");
    let c = server.session("targetC");
    let shared = server.shared(&a, &b);
    let mut app = app(&server);
    let mut terminal = Terminal::new(TestBackend::new(160, 42)).unwrap();
    terminal.draw(|frame| app.render(frame)).unwrap();
    let find = |needle: &str, min_y: u16, min_x: u16, max_x: u16| {
        let buffer = terminal.backend().buffer();
        for y in min_y..42 {
            for x in min_x..max_x {
                let row: String = (x..max_x).map(|col| buffer[(col, y)].symbol()).collect();
                if row.starts_with(needle) {
                    return (x, y);
                }
            }
        }
        panic!("missing {needle} in {}", terminal.backend());
    };
    let matrix_y = find("[f Search]", 0, 0, 160).1 + 2;
    let source_header = find("sourceA", matrix_y, 0, 160);
    let target_header = find("targetC", matrix_y, 0, 160);
    let shared_cell = find(
        "shared",
        source_header.1 + 1,
        source_header.0.saturating_sub(3),
        (source_header.0 + 40).min(160),
    );
    for (kind, (column, row)) in [
        (MouseEventKind::Down(MouseButton::Left), shared_cell),
        (MouseEventKind::Drag(MouseButton::Left), target_header),
        (MouseEventKind::Up(MouseButton::Left), target_header),
    ] {
        app.handle_event(Event::Mouse(MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        }));
    }
    assert!(
        !server.has(&a, &shared),
        "the source column's link must move"
    );
    assert!(server.has(&b, &shared), "the other shared link must remain");
    assert!(
        server.has(&c, &shared),
        "the target session receives the link"
    );
}
