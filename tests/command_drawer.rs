#![allow(clippy::expect_used)]

use justmux::ui::{
    CommandItem, CommandPopupLayout, Language, TextInput, Theme, WorkspaceHomeSpec,
    render_command_drawer, render_workspace_home,
};
use ratatui::{Terminal, backend::TestBackend, layout::Rect};

fn commands(language: Language) -> Vec<CommandItem<'static>> {
    justmux::commands::registry()
        .iter()
        .map(|command| CommandItem {
            name: command.name,
            description: justmux::commands::description_for(command.kind, language),
            alias: None,
            indices: &[],
        })
        .collect()
}

#[test]
fn drawer_hit_rows_match_visible_commands_and_keep_a_stable_page() {
    let items = commands(Language::En);
    for (width, height) in [(24, 6), (40, 10), (70, 16), (120, 32)] {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("terminal");
        for selected in [0, items.len() / 2, items.len() - 1] {
            let mut layout = CommandPopupLayout::default();
            terminal
                .draw(|frame| {
                    layout = render_command_drawer(
                        frame,
                        Rect::new(0, height - 2, width, 1),
                        &items,
                        selected,
                        Some("dev:codex"),
                        Theme::default(),
                    );
                })
                .expect("drawer");
            assert!(layout.area.bottom() <= height - 2);
            assert!(layout.area.width <= width);
            assert!(layout.rows.iter().any(|(_, index)| *index == selected));
            for (row, index) in &layout.rows {
                assert!(layout.area.contains((row.x, row.y).into()));
                assert!(row.right() <= layout.area.right());
                let before = layout.rows.clone();
                let mut after = CommandPopupLayout::default();
                terminal
                    .draw(|frame| {
                        after = render_command_drawer(
                            frame,
                            Rect::new(0, height - 2, width, 1),
                            &items,
                            *index,
                            Some("dev:codex"),
                            Theme::default(),
                        );
                    })
                    .expect("hover row");
                assert_eq!(
                    before, after.rows,
                    "hover moved the page at {width}x{height}"
                );
            }
        }
    }
}

#[test]
fn selected_split_and_layout_show_result_and_target_in_english_and_chinese() {
    for language in [Language::En, Language::Zh] {
        let items = commands(language);
        let theme = Theme {
            language,
            ..Theme::default()
        };
        let mut terminal = Terminal::new(TestBackend::new(116, 24)).expect("terminal");
        for name in ["split", "layout"] {
            let selected = items
                .iter()
                .position(|item| item.name == name)
                .expect("command");
            terminal
                .draw(|frame| {
                    render_command_drawer(
                        frame,
                        Rect::new(0, 22, 116, 1),
                        &items,
                        selected,
                        Some("dev:codex"),
                        theme,
                    );
                })
                .expect("drawer");
            let output = terminal.backend().to_string();
            assert!(output.contains("dev:codex"));
            assert!(output.contains(if language == Language::Zh {
                "命令面板"
            } else {
                "Commands"
            }));
            assert!(output.contains("→"));
            assert!(output.contains(if language == Language::Zh {
                "Enter 打开"
            } else {
                "Enter Open"
            }));
        }
    }
}

#[test]
fn ascii_drawer_uses_ascii_labels_and_diagrams_even_for_chinese_candidates() {
    let items = commands(Language::Zh);
    let selected = items
        .iter()
        .position(|item| item.name == "split")
        .expect("split");
    let mut terminal = Terminal::new(TestBackend::new(116, 24)).expect("terminal");
    for no_color in [false, true] {
        terminal
            .draw(|frame| {
                render_command_drawer(
                    frame,
                    Rect::new(0, 22, 116, 1),
                    &items,
                    selected,
                    Some("dev"),
                    Theme {
                        language: Language::Zh,
                        ascii: true,
                        no_color,
                        ..Theme::default()
                    },
                );
            })
            .expect("drawer");
        assert!(terminal.backend().to_string().is_ascii());
        assert!(
            terminal
                .backend()
                .to_string()
                .contains("| terminal | -> | A  | B  |")
        );
        if no_color {
            assert!(
                terminal
                    .backend()
                    .buffer()
                    .content()
                    .iter()
                    .all(|cell| cell.fg == ratatui::style::Color::Reset
                        && cell.bg == ratatui::style::Color::Reset)
            );
        }
    }
}

#[test]
fn home_returns_composer_geometry_when_closed_and_command_rows_when_open() {
    let mut terminal = Terminal::new(TestBackend::new(70, 16)).expect("terminal");
    let items = commands(Language::En);
    for open in [false, true] {
        terminal
            .draw(|frame| {
                let result = render_workspace_home(
                    frame,
                    frame.area(),
                    &TextInput::new(if open { "/" } else { "" }),
                    WorkspaceHomeSpec {
                        popup: if open { &items } else { &[] },
                        ..WorkspaceHomeSpec::default()
                    },
                    Theme::default(),
                    |_, _| {},
                );
                assert!(result.composer_area.width > 0);
                assert_eq!(result.command_popup.rows.is_empty(), !open);
            })
            .expect("home");
    }
}
