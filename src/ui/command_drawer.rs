//! Responsive command selection and an explanation of the highlighted action.

use super::*;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CommandPopupLayout {
    pub area: Rect,
    /// Visible command rows paired with indices into the original candidate list.
    pub rows: Vec<(Rect, usize)>,
}

pub fn render_command_popup(
    frame: &mut Frame<'_>,
    anchor: Rect,
    items: &[CommandItem<'_>],
    selected: usize,
    theme: Theme,
) -> CommandPopupLayout {
    render_command_drawer(frame, anchor, items, selected, None, theme)
}

pub fn render_command_drawer(
    frame: &mut Frame<'_>,
    anchor: Rect,
    items: &[CommandItem<'_>],
    selected: usize,
    target: Option<&str>,
    theme: Theme,
) -> CommandPopupLayout {
    let normalized: Vec<_> = items
        .iter()
        .map(|item| CommandItem {
            name: item.name,
            description: if theme.ascii && !item.description.is_ascii() {
                registry()
                    .iter()
                    .chain(MERGED_COMMANDS.iter())
                    .find(|command| command.name == item.name)
                    .map_or("Open command", |command| {
                        crate::commands::description_for(command.kind, Language::En)
                    })
            } else {
                item.description
            },
            alias: item.alias.filter(|alias| !theme.ascii || alias.is_ascii()),
            indices: item.indices,
        })
        .collect();
    let items = normalized.as_slice();
    let theme = if theme.ascii {
        Theme {
            language: Language::En,
            ..theme
        }
    } else {
        theme
    };
    let bounds = frame.area();
    let available = anchor.y.min(bounds.bottom()).saturating_sub(bounds.y);
    let x = anchor.x.max(bounds.x);
    let width = anchor.width.min(bounds.right().saturating_sub(x)).min(116);
    if available == 0 || width == 0 || items.is_empty() {
        return CommandPopupLayout::default();
    }
    let selected = selected.min(items.len() - 1);
    let side_preview = width >= 96 && available >= 9;
    let below_preview = !side_preview && width >= 38 && available >= 15;
    let detail_height = if below_preview { 4 } else { 0 };
    let requested =
        (items.len().min(12) as u16 + 2 + detail_height).max(if side_preview { 11 } else { 0 });
    let height = requested.min(available).min(18);
    let area = Rect::new(
        x,
        anchor.y.min(bounds.bottom()).saturating_sub(height),
        width,
        height,
    );
    frame.render_widget(Clear, area);
    let surface = theme.pill_bg();
    if let Some(bg) = surface.filter(|_| !theme.no_color) {
        frame.render_widget(Paragraph::new("").style(Style::default().bg(bg)), area);
    }
    let header_height = u16::from(height >= 2);
    let footer_height = u16::from(height >= 3 && (available >= 15 || width < 68));
    let content = Rect::new(
        area.x,
        area.y + header_height,
        area.width,
        area.height.saturating_sub(header_height + footer_height),
    );
    let list_width = if side_preview {
        (width * 55 / 100).max(48)
    } else {
        width
    };
    let list_height = content
        .height
        .saturating_sub(detail_height)
        .max(1)
        .min(content.height);
    let list = Rect::new(content.x, content.y, list_width, list_height);
    let visible = usize::from(list.height);
    let first = selected / visible.max(1) * visible.max(1);
    let last = (first + visible).min(items.len());
    let name_width = items
        .iter()
        .map(command_label_width)
        .max()
        .unwrap_or(13)
        .max(11)
        + 2;
    let mut rows = Vec::new();
    for (index, item) in items.iter().enumerate().take(last).skip(first) {
        let row = Rect::new(list.x, list.y + (index - first) as u16, list.width, 1);
        frame.render_widget(
            Paragraph::new(command_row(
                item,
                index == selected,
                name_width,
                row.width,
                theme,
            ))
            .style(if index == selected {
                theme.selected_style()
            } else {
                theme.style(theme.text)
            }),
            row,
        );
        rows.push((row, index));
    }
    if header_height > 0 {
        render_header(
            frame,
            Rect::new(area.x, area.y, width, 1),
            first,
            last,
            items.len(),
            theme,
        );
    }
    if side_preview {
        let divider_x = area.x + list_width;
        for y in content.y..content.bottom() {
            frame.render_widget(
                Paragraph::new(if theme.ascii { "|" } else { "│" }).style(theme.style(theme.muted)),
                Rect::new(divider_x, y, 1, 1),
            );
        }
        let detail = Rect::new(
            divider_x + 2,
            content.y,
            width.saturating_sub(list_width + 3),
            content.height,
        );
        render_command_detail(frame, detail, &items[selected], target, theme);
    } else if below_preview {
        let detail = Rect::new(
            content.x,
            list.bottom(),
            width,
            content.height.saturating_sub(list.height),
        );
        render_command_detail(frame, detail, &items[selected], target, theme);
    }
    if footer_height > 0 {
        let footer = Rect::new(area.x, area.bottom() - 1, width, 1);
        let hint = if theme.ascii {
            "Up/Down Select | Tab Complete | Enter Open | Esc Back"
        } else {
            theme.tr(
                "↑↓ Select · Tab Complete · Enter Open · Esc Back",
                "↑↓ 选择 · Tab 补全 · Enter 打开 · Esc 返回",
            )
        };
        let compact = if theme.ascii {
            "Up/Down  Tab  Enter  Esc"
        } else {
            "↑↓  Tab  Enter  Esc"
        };
        frame.render_widget(
            Paragraph::new(styled_key_hint_line(
                if hint.width() <= usize::from(width) {
                    hint
                } else {
                    compact
                },
                theme.style(theme.muted),
                theme,
            )),
            footer,
        );
    }
    CommandPopupLayout { area, rows }
}

fn command_label_width(item: &CommandItem<'_>) -> usize {
    1 + item.name.width() + item.alias.map_or(0, |alias| 2 + alias.width())
}

fn command_row<'a>(
    item: &CommandItem<'a>,
    selected: bool,
    name_width: usize,
    width: u16,
    theme: Theme,
) -> Line<'a> {
    let style = if selected {
        theme.selected_style()
    } else {
        theme.style(theme.text)
    };
    let matched = if selected {
        style.add_modifier(Modifier::UNDERLINED)
    } else {
        theme
            .style(theme.accent)
            .add_modifier(Modifier::UNDERLINED | Modifier::BOLD)
    };
    let mut spans = vec![Span::styled("/", style)];
    if let Some(alias) = item.alias {
        spans.push(Span::styled(item.name.to_owned(), style));
        spans.push(Span::styled(" /", style));
        spans.extend(highlighted_spans_with_match(
            alias,
            item.indices,
            style,
            matched,
        ));
    } else {
        spans.extend(highlighted_spans_with_match(
            item.name,
            item.indices,
            style,
            matched,
        ));
    }
    spans.push(Span::styled(
        " ".repeat(name_width.saturating_sub(command_label_width(item))),
        style,
    ));
    let available = usize::from(width).saturating_sub(name_width);
    let description_style = theme.style(if selected { theme.text } else { theme.muted });
    let (group, group_color) = command_group_badge(item.name, theme);
    let badge = format!(" {group} ");
    if width >= 68 && available > badge.width() + 2 {
        let description = truncate_to_width(
            &theme.adapt(item.description),
            available - badge.width() - 1,
        );
        let gap = available.saturating_sub(description.width() + badge.width());
        spans.push(Span::styled(description, description_style));
        spans.push(Span::styled(" ".repeat(gap), style));
        spans.push(pill_span(badge, group_color, theme.pill_bg(), theme, false));
    } else {
        spans.push(Span::styled(
            truncate_to_width(&theme.adapt(item.description), available),
            description_style,
        ));
    }
    Line::from(spans)
}

fn render_header(
    frame: &mut Frame<'_>,
    area: Rect,
    first: usize,
    last: usize,
    count: usize,
    theme: Theme,
) {
    let label = if theme.ascii {
        "Commands"
    } else {
        theme.tr("✦ Commands", "✦ 命令面板")
    };
    let count = format!(" {}-{} / {} ", first + 1, last, count);
    let navigation = if area.width >= 68 {
        if theme.ascii {
            "  Up/Down Tab Enter Esc"
        } else {
            "  ↑↓ Tab Enter Esc"
        }
    } else {
        ""
    };
    let rule = if theme.ascii { "-" } else { "─" };
    let filler = usize::from(area.width)
        .saturating_sub(label.width() + count.width() + navigation.width() + 1);
    let line = Line::from(vec![
        Span::styled(
            format!("{label}{navigation} "),
            theme.style(theme.accent).add_modifier(Modifier::BOLD),
        ),
        Span::styled(rule.repeat(filler), theme.style(theme.muted)),
        Span::styled(count, theme.style(theme.muted)),
    ]);
    frame.render_widget(Paragraph::new(line), area);
}

fn render_command_detail(
    frame: &mut Frame<'_>,
    area: Rect,
    item: &CommandItem<'_>,
    target: Option<&str>,
    theme: Theme,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let info = command_effect(item.name, theme);
    let color = if matches!(item.name, "kill" | "kill-server") {
        theme.warning
    } else {
        theme.secondary
    };
    let title = format!("/{}  {}", item.name, info.0);
    let mut lines = vec![Line::from(Span::styled(
        theme.adapt(&title),
        theme.style(color).add_modifier(Modifier::BOLD),
    ))];
    if area.height >= 4
        && let Some(target) = target.filter(|target| !target.is_empty())
    {
        lines.push(Line::from(Span::styled(
            theme.adapt(&format!(
                "{} {}",
                if theme.ascii {
                    "Target"
                } else {
                    theme.tr("Target", "目标")
                },
                single_line(target)
            )),
            theme.style(theme.muted),
        )));
    }
    if area.height >= 5 {
        lines.push(Line::from(Span::styled(
            theme.adapt(item.description),
            theme.style(theme.text),
        )));
    }
    if area.height >= 9 && matches!(item.name, "split" | "layout") {
        for &diagram_line in command_diagram(item.name, theme) {
            lines.push(Line::from(Span::styled(
                diagram_line,
                theme.style(theme.accent),
            )));
        }
    } else {
        lines.push(Line::from(Span::styled(info.1, theme.style(theme.accent))));
    }
    if area.height >= 4 {
        lines.push(Line::from(Span::styled(info.2, theme.style(theme.muted))));
    }
    let lines = lines
        .into_iter()
        .map(|line| {
            let spans = line
                .spans
                .into_iter()
                .map(|span| {
                    Span::styled(
                        truncate_to_width(&span.content, usize::from(area.width)),
                        span.style,
                    )
                })
                .collect::<Vec<_>>();
            Line::from(spans)
        })
        .collect::<Vec<_>>();
    frame.render_widget(Paragraph::new(lines), area);
}

fn command_diagram(name: &str, theme: Theme) -> &'static [&'static str] {
    match (name, theme.ascii) {
        ("split", true) => &[
            "+----------+    +----+----+",
            "| terminal | -> | A  | B  |",
            "+----------+    +----+----+",
        ],
        ("split", false) if theme.language.is_zh() => &[
            "┌──────────┐    ┌────┬────┐",
            "│  终端    │ →  │ A  │ B  │",
            "└──────────┘    └────┴────┘",
        ],
        ("split", false) => &[
            "┌──────────┐    ┌────┬────┐",
            "│ terminal │ →  │ A  │ B  │",
            "└──────────┘    └────┴────┘",
        ],
        ("layout", true) => &[
            "+----+----+    +---------+",
            "| A  | B  | -> |    A    |",
            "+----+----+    +---------+",
            "               |    B    |",
            "               +---------+",
        ],
        _ => &[
            "┌────┬────┐    ┌─────────┐",
            "│ A  │ B  │ →  │    A    │",
            "└────┴────┘    ├─────────┤",
            "               │    B    │",
            "               └─────────┘",
        ],
    }
}

fn command_effect(name: &str, theme: Theme) -> (&'static str, &'static str, &'static str) {
    let zh = theme.language.is_zh() && !theme.ascii;
    match (name, zh) {
        ("split", true) => (
            "安排分屏",
            "[ 终端 ] → [ A │ B ]",
            "选择目标 → 排布格子 → Enter 应用",
        ),
        ("split", false) => (
            "Arrange panes",
            "[ terminal ] -> [ A | B ]",
            "Choose a window, arrange, then apply",
        ),
        ("layout", true) => (
            "调整现有布局",
            "[ A │ B ] → [ A / B ]",
            "选择预设或方向键调整大小",
        ),
        ("layout", false) => (
            "Adjust existing panes",
            "[ A | B ] -> [ A / B ]",
            "Choose a preset or resize with arrows",
        ),
        ("resume", true) => (
            "进入终端",
            "[ 会话 ] → [ 窗口 ] → 终端",
            "选择已有窗口并连接",
        ),
        ("resume", false) => (
            "Enter terminal",
            "[ session ] -> [ window ] -> terminal",
            "Choose an existing window and connect",
        ),
        ("new", true) => (
            "新建终端",
            "[ 名称 + 目录 ] → [ 新会话 ]",
            "填写名称和工作目录",
        ),
        ("new", false) => (
            "Create a terminal",
            "[ name + directory ] -> [ new session ]",
            "Choose a name and working directory",
        ),
        ("rename", true) => (
            "修改名称",
            "[ 原名称 ] → [ 新名称 ]",
            "选择目标后输入新名字",
        ),
        ("rename", false) => (
            "Change a name",
            "[ old name ] -> [ new name ]",
            "Choose a target, then enter its new name",
        ),
        ("kill" | "kill-server", true) => (
            "确认后关闭",
            "[ 目标 ] → yes 确认 → 关闭",
            "会先显示影响范围，Esc 可取消",
        ),
        ("kill" | "kill-server", false) => (
            "Close after confirmation",
            "[ target ] -> yes -> close",
            "Review affected items, Esc cancels",
        ),
        ("pane", true) => (
            "操作单个窗格",
            "[ A │ B ] → 缩放 / 拆出 / 关闭",
            "先选择窗格，再选择操作",
        ),
        ("pane", false) => (
            "Manage a pane",
            "[ A | B ] -> zoom / break / close",
            "Choose a pane, then choose an action",
        ),
        ("window", true) => (
            "管理窗口",
            "[ 会话 A ] ↔ [ 窗口 ] ↔ [ 会话 B ]",
            "新建、移动、链接或重命名",
        ),
        ("window", false) => (
            "Manage windows",
            "[ session A ] <-> [ window ] <-> [ B ]",
            "Create, move, link, or rename",
        ),
        ("snapshot", true) => (
            "保存或恢复布局",
            "[ 会话 + 窗格 + 目录 ] ↔ [ 快照 ]",
            "恢复目录与布局，运行中的进程不会保存",
        ),
        ("snapshot", false) => (
            "Save or restore a layout",
            "[ sessions + panes + paths ] <-> [ file ]",
            "Running processes need to be restarted",
        ),
        ("expose", true) => (
            "预览所有窗口",
            "[ A ] [ B ] [ C ]",
            "浏览实时画面，选择窗口进入",
        ),
        ("expose", false) => (
            "Preview every window",
            "[ A ] [ B ] [ C ]",
            "Browse live output and choose a window",
        ),
        ("clients", true) => (
            "管理连接终端",
            "[ 电脑 ] [ 手机 ] → 选择分离",
            "查看尺寸，解除其他客户端的尺寸限制",
        ),
        ("clients", false) => (
            "Manage attached terminals",
            "[ laptop ] [ phone ] -> detach",
            "Inspect sizes and release size locks",
        ),
        ("buffers", true) => (
            "复制与粘贴",
            "[ 缓冲区 ] → [ 目标窗格 ]",
            "浏览内容后粘贴到选定终端",
        ),
        ("buffers", false) => (
            "Copy and paste",
            "[ buffer ] -> [ target pane ]",
            "Review contents before pasting",
        ),
        ("popup", true) => (
            "打开临时终端",
            "[ 当前终端 ] + [ 临时浮窗 ]",
            "打开 tmux 原生浮动终端",
        ),
        ("popup", false) => (
            "Open a temporary terminal",
            "[ terminal ] + [ floating shell ]",
            "Opens a native tmux popup",
        ),
        ("theme", true) => (
            "预览配色",
            "[ 当前主题 ] → [ 实时预览 ]",
            "Enter 应用，Esc 恢复，s 保存",
        ),
        ("theme", false) => (
            "Preview colors",
            "[ current theme ] -> [ live preview ]",
            "Enter applies, Esc reverts, s saves",
        ),
        ("config", true) => (
            "调整偏好",
            "[ 设置项 ] → [ 调整 ] → s 保存",
            "查看每项说明并保存到配置文件",
        ),
        ("config", false) => (
            "Adjust preferences",
            "[ option ] -> [ change ] -> s Save",
            "Read each setting and save your choices",
        ),
        ("exit", true) => ("分离当前连接", "[ 当前客户端 ] → 分离", "后台会话继续运行"),
        ("exit", false) => (
            "Detach this client",
            "[ this client ] -> detach",
            "The session keeps running",
        ),
        ("quit", true) => (
            "退出 JustMux",
            "[ JustMux ] → [ 原终端 ]",
            "后台 tmux 会话继续运行",
        ),
        ("quit", false) => (
            "Leave JustMux",
            "[ JustMux ] -> [ terminal ]",
            "tmux sessions keep running",
        ),
        ("help", true) => (
            "查看操作指南",
            "[ 命令 ] + [ 快捷键 ]",
            "上下或翻页阅读，Esc 返回",
        ),
        ("help", false) => (
            "Read the guide",
            "[ commands ] + [ keyboard shortcuts ]",
            "Scroll with arrows or PageUp/PageDown",
        ),
        (_, true) => ("打开操作", "[ 选择 ] → [ 下一步 ]", "Enter 打开，Esc 返回"),
        (_, false) => (
            "Open an action",
            "[ selection ] -> [ next step ]",
            "Enter opens, Esc returns",
        ),
    }
}
