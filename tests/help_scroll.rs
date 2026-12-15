#![allow(clippy::expect_used)]

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind};
use justmux::{
    app::{App, AppOptions},
    config::Config,
    tmux::{SocketSpec, TmuxClient},
    ui::Language,
};
use ratatui::{Terminal, backend::TestBackend};
use unicode_width::UnicodeWidthStr;

fn press(app: &mut App<'_>, code: KeyCode) {
    app.handle_event(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)));
}

fn draw(app: &mut App<'_>, terminal: &mut Terminal<TestBackend>) -> String {
    terminal
        .draw(|frame| app.render(frame))
        .expect("render help");
    let buffer = terminal.backend().buffer();
    let mut output = String::new();
    for y in buffer.area.y..buffer.area.bottom() {
        let mut x = buffer.area.x;
        while x < buffer.area.right() {
            let symbol = buffer[(x, y)].symbol();
            output.push_str(symbol);
            x += symbol.width().max(1) as u16;
        }
        output.push('\n');
    }
    output
}

fn compact(value: &str) -> String {
    value.chars().filter(|ch| !ch.is_whitespace()).collect()
}

#[test]
fn complete_help_can_be_read_at_small_and_wide_sizes_in_both_languages() {
    for (width, height) in [(40, 10), (70, 16), (120, 32)] {
        for language in [Language::En, Language::Zh] {
            // No tmux process is invoked, even if a user has a running server.
            let tmux = TmuxClient::new(SocketSpec::Name(format!(
                "jm-help-reading-{}",
                std::process::id()
            )))
            .with_program("/nonexistent-justmux-help-test-tmux");
            let mut app = App::with_config(
                &tmux,
                AppOptions {
                    initial_command: Some("help".into()),
                },
                Config {
                    language,
                    ..Config::default()
                },
                None,
            );
            let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("terminal");
            let mut pages = Vec::new();
            for _ in 0..150 {
                pages.push(compact(&draw(&mut app, &mut terminal)));
                press(&mut app, KeyCode::Down);
            }
            for command in [
                "/resume",
                "/new",
                "/window",
                "/rename",
                "/kill",
                "/snapshot",
                "/list",
                "/exit",
                "/kill-server",
                "/quit",
                "/pane",
                "/split",
                "/layout",
                "/expose",
                "/buffers",
                "/popup",
                "/clients",
                "/theme",
                "/config",
                "/help",
            ] {
                assert!(
                    pages.iter().any(|page| page.contains(command)),
                    "missing {command} at {width}x{height} {language:?}"
                );
            }
            let descriptions = if language == Language::Zh {
                [
                    "检查、缩放、拆出并关闭窗格",
                    "管理客户端与修复虚线框",
                    "设置与保存config.toml",
                ]
            } else {
                [
                    "inspect,zoom,break,close",
                    "clients&fixdottedborder",
                    "settings&saveconfig.toml",
                ]
            };
            for description in descriptions {
                assert!(
                    pages.iter().any(|page| page.contains(description)),
                    "missing description {description} at {width}x{height} {language:?}"
                );
            }
            assert!(pages.iter().any(|page| page.contains("Shift+Tab")));
        }
    }
}

#[test]
fn help_keyboard_and_wheel_scroll_clamp_and_escape_returns_home() {
    let tmux = TmuxClient::new(SocketSpec::Name(format!(
        "jm-help-keys-{}",
        std::process::id()
    )))
    .with_program("/nonexistent-justmux-help-test-tmux");
    let mut app = App::new(
        &tmux,
        AppOptions {
            initial_command: Some("help".into()),
        },
    );
    let mut terminal = Terminal::new(TestBackend::new(40, 10)).expect("terminal");
    let initial = draw(&mut app, &mut terminal);
    press(&mut app, KeyCode::Up);
    assert_eq!(initial, draw(&mut app, &mut terminal));
    press(&mut app, KeyCode::PageDown);
    let second = draw(&mut app, &mut terminal);
    assert_ne!(initial, second);
    press(&mut app, KeyCode::PageUp);
    assert_eq!(initial, draw(&mut app, &mut terminal));
    app.handle_event(Event::Mouse(MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: 5,
        row: 5,
        modifiers: KeyModifiers::NONE,
    }));
    assert_ne!(initial, draw(&mut app, &mut terminal));
    app.handle_event(Event::Mouse(MouseEvent {
        kind: MouseEventKind::ScrollUp,
        column: 5,
        row: 5,
        modifiers: KeyModifiers::NONE,
    }));
    assert_eq!(initial, draw(&mut app, &mut terminal));
    press(&mut app, KeyCode::End);
    let last = draw(&mut app, &mut terminal);
    press(&mut app, KeyCode::PageDown);
    assert_eq!(last, draw(&mut app, &mut terminal));
    press(&mut app, KeyCode::Home);
    assert_eq!(initial, draw(&mut app, &mut terminal));
    press(&mut app, KeyCode::Esc);
    assert!(app.exit().is_none());
    assert_ne!(initial, draw(&mut app, &mut terminal));
    press(&mut app, KeyCode::Char('?'));
    assert_eq!(initial, draw(&mut app, &mut terminal));
}
