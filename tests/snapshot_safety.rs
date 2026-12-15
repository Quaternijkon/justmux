#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    fs,
    path::Path,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use justmux::{
    app::{App, AppOptions},
    config::Config,
    snapshot::{self, SnapshotPane, SnapshotSession, SnapshotWindow, WorkspaceSnapshot},
    tmux::{SocketSpec, Tmux, TmuxClient},
};

fn sample(name: &str, session: &str) -> WorkspaceSnapshot {
    WorkspaceSnapshot {
        name: name.into(),
        created_epoch: 1,
        sessions: vec![SnapshotSession {
            name: session.into(),
            path: "/tmp".into(),
            windows: vec![SnapshotWindow {
                name: "shell".into(),
                active: true,
                layout: String::new(),
                synchronized: false,
                panes: vec![SnapshotPane {
                    cwd: "/tmp".into(),
                    title: String::new(),
                    active: true,
                    command: "sh".into(),
                }],
            }],
        }],
    }
}

struct PrivateServer {
    client: TmuxClient,
}
impl PrivateServer {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let socket = format!(
            "jm-snapshot-safe-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        Self {
            client: TmuxClient::new(SocketSpec::Name(socket)).with_config_file("/dev/null"),
        }
    }
}
impl Drop for PrivateServer {
    fn drop(&mut self) {
        let _ = self.client.kill_server();
    }
}

#[test]
fn renamed_snapshot_files_use_the_selected_file_and_reject_stale_actions() {
    let temp = tempfile::tempdir().unwrap();
    let canonical = snapshot::save_snapshot(temp.path(), &sample("dev", "original")).unwrap();
    let imported = temp.path().join("imported.toml");
    fs::write(&imported, sample("dev", "imported").to_toml()).unwrap();
    let listed = snapshot::list_snapshots(temp.path()).unwrap();
    let selected = listed.iter().find(|s| s.path == imported).unwrap();
    assert_ne!(listed[0].display_name(), listed[1].display_name());
    assert_eq!(
        snapshot::load_listed_snapshot(selected).unwrap().sessions[0].name,
        "imported"
    );
    snapshot::delete_listed_snapshot(selected).unwrap();
    assert!(canonical.exists());
    assert!(!imported.exists());
    assert!(
        snapshot::delete_listed_snapshot(selected).is_err(),
        "missing file must not report deletion success"
    );

    let selected = snapshot::list_snapshots(temp.path()).unwrap().remove(0);
    fs::write(&canonical, sample("dev", "changed").to_toml()).unwrap();
    assert!(
        snapshot::load_listed_snapshot(&selected)
            .unwrap_err()
            .contains("changed")
    );
    assert!(snapshot::delete_listed_snapshot(&selected).is_err());
    assert!(
        canonical.exists(),
        "stale deletion must preserve the replacement file"
    );
}

#[test]
fn atomic_save_replaces_a_complete_file_and_cleans_up_after_failure() {
    let temp = tempfile::tempdir().unwrap();
    let path = snapshot::save_snapshot(temp.path(), &sample("dev", "old")).unwrap();
    snapshot::save_snapshot(temp.path(), &sample("dev", "new")).unwrap();
    assert_eq!(
        snapshot::load_snapshot_file(&path).unwrap().sessions[0].name,
        "new"
    );
    let blocked = temp.path().join("blocked.toml");
    fs::create_dir(&blocked).unwrap();
    fs::write(blocked.join("keep"), "keep").unwrap();
    assert!(snapshot::save_snapshot(temp.path(), &sample("blocked", "never")).is_err());
    assert_eq!(fs::read_to_string(blocked.join("keep")).unwrap(), "keep");
    assert!(fs::read_dir(temp.path()).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .ends_with(".tmp")
    }));
}

#[cfg(unix)]
#[test]
fn atomic_save_replaces_a_symlink_without_overwriting_its_target() {
    let temp = tempfile::tempdir().unwrap();
    let outside = temp.path().join("outside.txt");
    fs::write(&outside, "unrelated data").unwrap();
    let destination = temp.path().join("dev.toml");
    std::os::unix::fs::symlink(&outside, &destination).unwrap();
    snapshot::save_snapshot(temp.path(), &sample("dev", "new")).unwrap();
    assert_eq!(fs::read_to_string(outside).unwrap(), "unrelated data");
    assert!(
        !fs::symlink_metadata(&destination)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        snapshot::load_snapshot_file(&destination).unwrap().name,
        "dev"
    );
}

#[test]
fn restore_recovers_saved_active_window_and_preserves_reused_session_focus() {
    let server = PrivateServer::new();
    let client = &server.client;
    let session = client.new_session("work", Path::new("/tmp")).unwrap();
    let first = client.list_windows(Some(&session.id)).unwrap().remove(0);
    client.rename_window(&first.id, "one").unwrap();
    let two = client.new_window(&session.id, Some("two"), None).unwrap();
    client.new_window(&session.id, Some("three"), None).unwrap();
    client.select_window(&session.id, &two.id).unwrap();
    let saved = snapshot::capture_snapshot(client, "active", Some(&session.id)).unwrap();
    // Keep a separate session alive so the restore does not race server teardown.
    // The next restoration reuses a live server as in normal interactive use.
    let _ = client.new_session("keeper", Path::new("/tmp")).unwrap();
    client.kill_session(&session.id).unwrap();
    let restored = snapshot::restore_snapshot(client, &saved).unwrap();
    assert!(restored.warnings.is_empty(), "{:?}", restored.warnings);
    let session = client
        .list_sessions()
        .unwrap()
        .into_iter()
        .find(|s| s.name == "work")
        .unwrap();
    let wins = client.list_windows(Some(&session.id)).unwrap();
    assert_eq!(wins.iter().find(|w| w.active).unwrap().name, "two");
    let one = wins.iter().find(|w| w.name == "one").unwrap();
    client.select_window(&session.id, &one.id).unwrap();
    // A newly restored window marked active must not steal focus in an existing session.
    let mut extended = saved.clone();
    extended.sessions[0].windows[1].name = "two-restored".into();
    let report = snapshot::restore_snapshot(client, &extended).unwrap();
    assert_eq!(report.sessions_reused, 1);
    assert_eq!(report.windows_created, 1);
    let wins = client.list_windows(Some(&session.id)).unwrap();
    assert_eq!(wins.iter().find(|w| w.active).unwrap().name, "one");
}

fn press(app: &mut App<'_>, code: KeyCode) {
    app.handle_event(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)));
}
fn type_text(app: &mut App<'_>, text: &str) {
    for c in text.chars() {
        press(app, KeyCode::Char(c));
    }
}
fn screen(app: &mut App<'_>, width: u16, height: u16) -> String {
    let mut term =
        ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
    term.draw(|frame| app.render(frame)).unwrap();
    term.backend()
        .buffer()
        .content
        .iter()
        .map(|cell| cell.symbol())
        .collect()
}

#[test]
fn snapshot_ui_confirms_selected_file_and_rejects_changed_or_missing_files() {
    const CHILD_ENV: &str = "JUSTMUX_SNAPSHOT_UI_TEST_DIR";
    let Some(dir) = std::env::var_os(CHILD_ENV) else {
        // Give this UI test its own process environment rather than racing any
        // other test that resolves HOME or the snapshot storage directory.
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("home");
        fs::create_dir(&home).unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "snapshot_ui_confirms_selected_file_and_rejects_changed_or_missing_files",
                "--nocapture",
            ])
            .env(CHILD_ENV, temp.path())
            .env(snapshot::SNAPSHOT_DIR_ENV, temp.path())
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env_remove("TMUX")
            .env_remove("TMUX_PANE")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let canonical = snapshot::save_snapshot(&dir, &sample("dev", "canonical")).unwrap();
    let imported = dir.join("imported.toml");
    fs::write(&imported, sample("dev", "selected").to_toml()).unwrap();
    let server = PrivateServer::new();
    let mut app = App::with_config(
        &server.client,
        AppOptions::default(),
        Config::default(),
        None,
    );
    type_text(&mut app, "/snapshot");
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Down); // Equal name/time, deterministic filename ordering.
    assert!(screen(&mut app, 120, 36).contains("imported.toml"));
    press(&mut app, KeyCode::Char('x'));
    assert!(
        canonical.exists() && imported.exists(),
        "opening confirmation must not delete"
    );
    let prompt = screen(&mut app, 120, 36);
    assert!(prompt.contains("Permanently delete"), "{prompt}");
    // Changing the selection cancels the pending deletion.
    press(&mut app, KeyCode::Up);
    press(&mut app, KeyCode::Enter);
    assert!(canonical.exists() && imported.exists());
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Enter);
    assert!(
        server
            .client
            .list_sessions()
            .unwrap()
            .iter()
            .any(|s| s.name == "selected"),
        "restore must load imported.toml rather than dev.toml"
    );
    press(&mut app, KeyCode::Char('x'));
    fs::write(&imported, sample("dev", "replacement").to_toml()).unwrap();
    press(&mut app, KeyCode::Enter);
    assert!(imported.exists());
    assert!(app.status().contains("changed"), "{}", app.status());
    press(&mut app, KeyCode::Char('r'));
    press(&mut app, KeyCode::Char('x'));
    press(&mut app, KeyCode::Enter);
    assert!(
        !imported.exists() && canonical.exists(),
        "confirmation must delete selected path only"
    );
    press(&mut app, KeyCode::Char('x'));
    fs::remove_file(&canonical).unwrap();
    press(&mut app, KeyCode::Enter);
    assert!(
        !app.status().contains("Deleted"),
        "missing file must not be reported as deleted"
    );

    // A duplicate destination requires an explicit answer and is rechecked.
    press(&mut app, KeyCode::Esc);
    let named = snapshot::save_snapshot(&dir, &sample("save-check", "before")).unwrap();
    let before = fs::read(&named).unwrap();
    for answer in ["cancel", "changed", "yes"] {
        type_text(&mut app, "/snapshot save save-check");
        press(&mut app, KeyCode::Enter);
        assert!(screen(&mut app, 120, 36).to_lowercase().contains("yes"));
        if answer == "changed" {
            fs::write(&named, sample("save-check", "external").to_toml()).unwrap();
        }
        if answer != "cancel" {
            type_text(&mut app, "yes");
        }
        press(&mut app, KeyCode::Enter);
        match answer {
            "cancel" => assert_eq!(fs::read(&named).unwrap(), before),
            "changed" => assert_eq!(
                snapshot::load_snapshot_file(&named).unwrap().sessions[0].name,
                "external"
            ),
            _ => assert!(
                snapshot::load_snapshot_file(&named)
                    .unwrap()
                    .sessions
                    .iter()
                    .any(|s| s.name == "selected")
            ),
        }
    }

    // Named restoration and list restoration both expose the full warning text.
    let mut warning = sample("warning", "warnings");
    warning.sessions[0].windows[0].panes[0].cwd =
        dir.join("missing-saved-directory").display().to_string();
    snapshot::save_snapshot(&dir, &warning).unwrap();
    type_text(&mut app, "/snapshot restore warning");
    press(&mut app, KeyCode::Enter);
    let rendered = screen(&mut app, 160, 48);
    assert!(rendered.contains("does not exist"), "{rendered}");
    // The filename can wrap, but every part of the diagnosis stays readable.
    assert!(rendered.contains("missing-saved-directory"), "{rendered}");
    // Reversing direction after reaching the bottom should move immediately.
    for _ in 0..20 {
        press(&mut app, KeyCode::PageDown);
        screen(&mut app, 60, 18);
    }
    let bottom = screen(&mut app, 60, 18);
    press(&mut app, KeyCode::PageUp);
    let previous = screen(&mut app, 60, 18);
    assert_ne!(
        previous, bottom,
        "PageUp must move immediately after hitting the bottom"
    );
}
