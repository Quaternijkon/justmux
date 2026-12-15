#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use justmux::app::{App, AppOptions};
use justmux::tmux::{SocketSpec, Tmux, TmuxClient};
use ratatui::{Terminal, backend::TestBackend};
use tempfile::TempDir;

struct Fixture {
    client: TmuxClient,
    directory: TempDir,
}

fn quoted(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().expect("fixture directory");
        let executable = Command::new("/bin/sh")
            .args(["-c", "command -v tmux"])
            .env_remove("TMUX")
            .env_remove("TMUX_PANE")
            .output()
            .expect("locate tmux");
        assert!(executable.status.success());
        let executable = std::path::PathBuf::from(
            String::from_utf8(executable.stdout)
                .expect("tmux path")
                .trim(),
        );
        let wrapper = directory.path().join("tmux-wrapper");
        let rule = directory.path().join("rule");
        let count = directory.path().join("count");
        fs::write(
            &wrapper,
            format!(
                "#!/bin/sh\nunset TMUX TMUX_PANE\n\
                 for argument do\n\
                   if [ -f {rule} ] && [ \"$argument\" = \"$(cat {rule})\" ]; then\n\
                     count=0\n\
                     [ ! -f {count} ] || count=$(cat {count})\n\
                     count=$((count + 1))\n\
                     echo \"$count\" > {count}\n\
                     if [ \"$argument\" != split-window ] || [ \"$count\" -eq 2 ]; then\n\
                       echo 'injected split failure' >&2\n\
                       exit 1\n\
                     fi\n\
                   fi\n\
                 done\n\
                 exec {executable} \"$@\"\n",
                rule = quoted(&rule),
                count = quoted(&count),
                executable = quoted(&executable),
            ),
        )
        .expect("wrapper");
        fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o700)).expect("chmod");
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("time")
            .as_nanos();
        let client = TmuxClient::new(SocketSpec::Name(format!(
            "jm-split-safety-{}-{stamp}-{seq}",
            std::process::id(),
        )))
        .with_program(wrapper)
        .with_config_file("/dev/null");
        client
            .new_session("safe", directory.path())
            .expect("session");
        Self { client, directory }
    }

    fn fail_on(&self, command: &str) {
        fs::write(self.directory.path().join("rule"), command).expect("failure rule");
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.client.kill_server();
    }
}

fn key(app: &mut App<'_>, code: KeyCode) {
    app.handle_event(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)));
}

fn studio(fixture: &Fixture) -> App<'_> {
    let app = App::new(
        &fixture.client,
        AppOptions {
            initial_command: Some("/split @safe".into()),
        },
    );
    assert!(app.exit().is_none());
    app
}

#[test]
fn split_failure_after_first_mutation_keeps_processes_and_reloads_real_layout() {
    let fixture = Fixture::new();
    let original = fixture.client.list_panes(None).expect("original panes")[0].clone();
    let mut app = studio(&fixture);
    key(&mut app, KeyCode::Char('h'));
    key(&mut app, KeyCode::Char('v'));
    fixture.fail_on("split-window");
    key(&mut app, KeyCode::Enter);
    assert!(app.exit().is_none());
    assert!(app.status().contains("partial changes"), "{}", app.status());
    assert!(app.status().contains("injected split failure"));
    let current = fixture.client.list_panes(None).expect("current panes");
    assert_eq!(current.len(), 2);
    assert!(
        current
            .iter()
            .any(|pane| pane.id == original.id && pane.pid == original.pid)
    );
    let mut terminal = Terminal::new(TestBackend::new(120, 32)).expect("test terminal");
    terminal
        .draw(|frame| app.render(frame))
        .expect("draw recovery");
    let screen = terminal.backend().to_string();
    assert!(screen.contains("#2"), "{screen}");
    assert!(!screen.contains("#3"), "{screen}");
    key(&mut app, KeyCode::Esc);
    assert_eq!(
        fixture
            .client
            .list_panes(None)
            .expect("panes after cancel")
            .len(),
        2
    );
}

#[test]
fn split_ratio_sync_and_focus_failures_are_visible_and_do_not_attach() {
    for (command, draft_keys) in [
        ("resize-pane", vec!['h', 'p']),
        ("set-window-option", vec!['h', 'y']),
        ("select-pane", vec!['h']),
        ("set-window-option", vec!['y']),
    ] {
        let fixture = Fixture::new();
        let mut app = studio(&fixture);
        let draft_keys_count = draft_keys.len();
        for draft_key in draft_keys {
            key(&mut app, KeyCode::Char(draft_key));
        }
        fixture.fail_on(command);
        key(&mut app, KeyCode::Enter);
        assert!(
            app.exit().is_none(),
            "{command} must leave the error visible"
        );
        assert!(
            app.status().contains("injected split failure"),
            "{command} {}",
            app.status()
        );
        let expected = if command == "set-window-option" && draft_keys_count == 1 {
            1
        } else {
            2
        };
        assert_eq!(
            fixture.client.list_panes(None).expect("live panes").len(),
            expected
        );
    }
}

#[test]
fn selected_existing_pane_disappearing_before_apply_does_not_start_mutations() {
    let fixture = Fixture::new();
    let original = fixture.client.list_panes(None).expect("original")[0].clone();
    let extra = fixture
        .client
        .split_pane(&original.id, justmux::tmux::SplitDirection::SideBySide)
        .expect("extra");
    let mut app = studio(&fixture);
    fixture
        .client
        .kill_pane(&extra.id)
        .expect("concurrent pane removal");
    key(&mut app, KeyCode::Enter);
    assert!(app.exit().is_none());
    assert!(app.status().contains("disappeared"), "{}", app.status());
    let current = fixture.client.list_panes(None).expect("live panes");
    assert_eq!(current.len(), 1);
    assert_eq!(current[0].id, original.id);
    assert_eq!(current[0].pid, original.pid);
}

#[test]
fn shared_window_split_keeps_the_selected_link_and_deduplicates_panes() {
    use justmux::app::Exit;
    use justmux::tmux::Target;

    let fixture = Fixture::new();
    let original = fixture.client.list_panes(None).expect("original")[0].clone();
    let other = fixture
        .client
        .new_session("shadow", fixture.directory.path())
        .expect("shadow");
    fixture
        .client
        .link_window(&original.window_id, &other.id)
        .expect("shared link");
    let before = fixture
        .client
        .list_windows(Some(&original.session_id))
        .expect("windows");
    let mut app = studio(&fixture);
    key(&mut app, KeyCode::Char('h'));
    key(&mut app, KeyCode::Enter);
    assert_eq!(
        app.exit(),
        Some(&Exit::Attach(Target::Window(
            original.session_id.clone(),
            original.window_id.clone()
        ))),
        "{}",
        app.status(),
    );
    let windows = fixture
        .client
        .list_windows(Some(&original.session_id))
        .expect("windows after");
    assert_eq!(windows.len(), before.len());
    assert!(
        fixture
            .client
            .list_windows(Some(&other.id))
            .expect("shared windows")
            .iter()
            .any(|window| window.id == original.window_id)
    );
    assert_eq!(
        fixture
            .client
            .list_panes(Some(&original.window_id))
            .expect("panes")
            .len(),
        2
    );
}
