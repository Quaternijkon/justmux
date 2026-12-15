#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use justmux::{
    app::{App, AppOptions, Exit},
    tmux::{SocketSpec, Tmux, TmuxClient},
};
use ratatui::{Terminal, backend::TestBackend};

struct PrivateServer {
    socket: String,
    client: TmuxClient,
}

impl PrivateServer {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let socket = format!("jm-zh-{}-{stamp}-{seq}", std::process::id());
        let client =
            TmuxClient::new(SocketSpec::Name(socket.clone())).with_config_file("/dev/null");
        Self { socket, client }
    }

    fn session(&self, name: &str) -> justmux::tmux::Session {
        let output = Command::new("tmux")
            .args([
                "-L",
                &self.socket,
                "-f",
                "/dev/null",
                "new-session",
                "-d",
                "-s",
                name,
                "-c",
                "/tmp",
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
        self.client
            .list_sessions()
            .unwrap()
            .into_iter()
            .find(|session| session.name == name)
            .unwrap()
    }
}

impl Drop for PrivateServer {
    fn drop(&mut self) {
        let _ = Command::new("tmux")
            .args(["-L", &self.socket, "-f", "/dev/null", "kill-server"])
            .env_remove("TMUX")
            .env_remove("TMUX_PANE")
            .output();
    }
}

fn key(app: &mut App<'_>, key: KeyCode) {
    app.handle_event(Event::Key(KeyEvent::new(key, KeyModifiers::NONE)));
}

fn text(app: &mut App<'_>, value: &str) {
    for character in value.chars() {
        key(app, KeyCode::Char(character));
    }
}

fn screen(app: &mut App<'_>) -> String {
    let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
    terminal.draw(|frame| app.render(frame)).unwrap();
    terminal.backend().to_string()
}

#[test]
fn chinese_palette_completes_canonical_commands_and_keeps_kill_confirmation() {
    let server = PrivateServer::new();
    let session = server.session("project");
    let mut app = App::new(&server.client, AppOptions::default());
    text(&mut app, "/改名");
    let output = screen(&mut app);
    assert!(output.contains("/rename /改名"), "{output}");
    key(&mut app, KeyCode::Tab);
    let output = screen(&mut app);
    assert!(output.contains("/rename "), "{output}");
    text(&mut app, "@project renamed");
    key(&mut app, KeyCode::Enter);
    assert_eq!(server.client.list_sessions().unwrap()[0].name, "renamed");

    text(&mut app, "/关闭 @renamed");
    key(&mut app, KeyCode::Enter);
    assert!(server.client.has_session(&session.id).unwrap());
    assert!(screen(&mut app).contains("yes"));
    key(&mut app, KeyCode::Enter);
    assert!(server.client.has_session(&session.id).unwrap());
    assert!(app.status().contains("Cancelled"));

    text(&mut app, "/退出");
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.exit(), Some(&Exit::Quit));
    assert!(server.client.has_session(&session.id).unwrap());
}

#[test]
fn bare_chinese_session_names_still_attach_instead_of_running_commands() {
    let server = PrivateServer::new();
    for name in ["退出", "快照", "改名", "分屏"] {
        let session = server.session(name);
        let mut app = App::new(&server.client, AppOptions::default());
        text(&mut app, name);
        key(&mut app, KeyCode::Enter);
        match app.exit() {
            Some(Exit::Attach(
                justmux::tmux::Target::Session(id) | justmux::tmux::Target::Window(id, _),
            )) => assert_eq!(id, &session.id, "{name}"),
            other => panic!("expected attachment to Chinese session {name}, got {other:?}"),
        }
    }
}
