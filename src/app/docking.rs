//! Read-only layout predictions for desktop drag gestures.
use super::{App, DragKind, DragState, ExposeState, dock_zone_to_split};
use crate::{
    app::{SplitSlotFill, SplitStudio, View, split::SplitPaneInfo},
    tmux::{Pane, PaneId, Target, Window},
    ui::{DockZone, ToastKind},
};
use ratatui::layout::Rect;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};

#[derive(Debug, Clone)]
pub(in crate::app) struct DockPrediction {
    key: String,
    pub rect: Rect,
    pub draft: Result<SplitStudio, String>,
}

impl App<'_> {
    /// Build once per destination/edge. Pointer motion within one edge reuses the
    /// same terminal capture and draft without making tmux layout changes.
    pub(super) fn update_dock_prediction(&mut self, drag: &mut DragState) {
        let Some((rect, zone)) = drag
            .dock_target
            .filter(|(_, zone)| *zone != DockZone::Center)
        else {
            self.desktop.dock_prediction = None;
            return;
        };
        let key = format!("{:?}:{zone:?}:{rect:?}", drag.kind);
        if self
            .desktop
            .dock_prediction
            .as_ref()
            .is_some_and(|p| p.key == key)
        {
            return;
        }
        let draft = match &drag.kind {
            DragKind::SplitSlot { slot_id, .. } => {
                let target = drag.split_dock_slot.map(|(id, _)| id);
                match (self.views.top(), target) {
                    (Some(View::Split(studio)), Some(target)) => {
                        let mut proposed = studio.clone();
                        proposed.pane_choice = None;
                        let fill = proposed.root.slot_fill(*slot_id).cloned();
                        let (direction, before) = dock_zone_to_split(zone);
                        match fill {
                            Some(fill)
                                if proposed.root.remove_slot(*slot_id).is_some()
                                    && proposed.root.split_slot_ordered(
                                        target,
                                        direction,
                                        before,
                                        proposed.next_slot_id,
                                        fill.clone(),
                                    ) =>
                            {
                                proposed.selected_slot = proposed.next_slot_id;
                                proposed.next_slot_id += 1;
                                proposed.sync_cursor_to_selected_slot();
                                Ok(proposed)
                            }
                            _ => Err(self
                                .theme
                                .tr(
                                    "This edge exceeds the 2×2 layout. Drop in the center to swap.",
                                    "此方向超出 2×2 布局，拖到中央可交换。",
                                )
                                .into()),
                        }
                    }
                    _ => Err(self
                        .theme
                        .tr("No split destination", "没有可用的分屏目标")
                        .into()),
                }
            }
            DragKind::MatrixWindow {
                window,
                pane_id,
                previous_preview_pane,
                ..
            } => {
                let source = pane_id
                    .as_ref()
                    .and_then(|id| self.home_panes.iter().find(|p| &p.id == id))
                    .cloned()
                    .or_else(|| self.representative_pane_for_window(&window.id));
                let target = previous_preview_pane
                    .as_ref()
                    .and_then(|id| self.home_panes.iter().find(|p| &p.id == id))
                    .cloned();
                self.predict_windows(window, source, target, zone)
            }
            DragKind::ExposeTile {
                window, pane_id, ..
            } => {
                let source = pane_id
                    .as_ref()
                    .and_then(|id| self.home_panes.iter().find(|p| &p.id == id))
                    .cloned()
                    .or_else(|| self.representative_pane_for_window(&window.id));
                let target = match (self.views.top(), drag.expose_dock_tile) {
                    (Some(View::Expose(ExposeState { tiles, .. })), Some((index, _))) => tiles
                        .get(index)
                        .and_then(|t| {
                            self.home_panes
                                .iter()
                                .find(|p| {
                                    p.window_id == t.window.id
                                        && p.session_id == t.window.session_id
                                        && p.active
                                })
                                .or_else(|| {
                                    self.home_panes.iter().find(|p| {
                                        p.window_id == t.window.id
                                            && p.session_id == t.window.session_id
                                    })
                                })
                        })
                        .cloned(),
                    _ => None,
                };
                self.predict_windows(window, source, target, zone)
            }
            _ => return,
        };
        drag.hover_detail = match &draft {
            Ok(_) => self
                .theme
                .tr(
                    "Release to edit · Enter applies · Esc cancels",
                    "松开编辑布局 · Enter 应用 · Esc 取消",
                )
                .into(),
            Err(message) => message.clone(),
        };
        self.desktop.dock_prediction = Some(DockPrediction { key, rect, draft });
    }

    fn predict_windows(
        &self,
        source_window: &Window,
        source: Option<Pane>,
        target: Option<Pane>,
        zone: DockZone,
    ) -> Result<SplitStudio, String> {
        let source = source.ok_or_else(|| {
            self.theme
                .tr("Source pane is unavailable", "源窗格已不可用")
                .to_owned()
        })?;
        let target = target.ok_or_else(|| {
            self.theme
                .tr(
                    "Select a different destination window first",
                    "请先选择另一个目标窗口",
                )
                .to_owned()
        })?;
        if source.window_id == target.window_id {
            return Err(self
                .theme
                .tr(
                    "Choose another window to split with",
                    "请选择另一个窗口进行分屏",
                )
                .into());
        }
        let mut source_ids = HashSet::new();
        let count = self
            .home_panes
            .iter()
            .filter(|p| p.window_id == source_window.id && source_ids.insert(p.id.clone()))
            .count();
        if count != 1 {
            return Err(self
                .theme
                .tr(
                    "Window has multiple panes. Open Split and choose a pane first.",
                    "此窗口有多个窗格，请打开分屏并先选择具体窗格。",
                )
                .into());
        }
        let destination = self
            .home_windows
            .iter()
            .find(|w| w.id == target.window_id && w.session_id == target.session_id)
            .ok_or_else(|| {
                self.theme
                    .tr("Destination window is unavailable", "目标窗口已不可用")
                    .to_owned()
            })?;
        let mut seen = HashSet::new();
        let panes: Vec<_> = self
            .home_panes
            .iter()
            .filter(|p| p.window_id == target.window_id && seen.insert(p.id.clone()))
            .cloned()
            .collect();
        let options = self.collect_split_window_options(
            &destination.session_id,
            Some(&destination.id),
            Some(&target),
        );
        let mut pane_previews = HashMap::new();
        if self.config.live_preview {
            for pane in panes.iter().chain(std::iter::once(&source)) {
                let cached = self.cached_pane_lines(&pane.id);
                let lines = cached.unwrap_or_else(|| {
                    self.tmux
                        .capture_pane(&Target::Pane(pane.id.clone()), super::PREVIEW_CAPTURE_LINES)
                        .unwrap_or_default()
                });
                pane_previews.insert(pane.id.clone(), lines);
            }
        }
        let mut draft = SplitStudio::from_existing_window(
            destination.session_id.clone(),
            destination.id.clone(),
            PathBuf::from(&target.current_path),
            destination.synchronized,
            &panes,
            Some(&target.id),
            options,
            HashMap::new(),
            pane_previews,
        );
        // A geometry that cannot be represented must never hide destination panes.
        if draft.root.leaf_count() != panes.len()
            || !draft
                .root
                .leaves()
                .iter()
                .all(|(_, f)| matches!(f, SplitSlotFill::Pane(_)))
        {
            return Err(self
                .theme
                .tr(
                    "This destination layout cannot be previewed safely in 2×2",
                    "目标布局无法在 2×2 中完整预览",
                )
                .into());
        }
        let target_slot = draft
            .root
            .find_slot_with_pane(&target.id)
            .ok_or_else(|| "Destination pane is unavailable".to_owned())?;
        let (direction, before) = dock_zone_to_split(zone);
        if !draft.root.split_slot_ordered(
            target_slot,
            direction,
            before,
            draft.next_slot_id,
            SplitSlotFill::Pane(source.id.clone()),
        ) {
            return Err(self
                .theme
                .tr("This edge exceeds the 2×2 layout", "此方向超出 2×2 布局")
                .into());
        }
        draft.editing_existing_panes.push(SplitPaneInfo {
            id: source.id,
            window_id: source.window_id,
            index: source.index,
            title: source.title,
            command: source.current_command,
            path: source.current_path,
        });
        draft.selected_slot = draft.next_slot_id;
        draft.next_slot_id += 1;
        draft.sync_cursor_to_selected_slot();
        Ok(draft)
    }

    fn cached_pane_lines(&self, id: &PaneId) -> Option<Vec<String>> {
        if self.preview_target.as_ref() == Some(&Target::Pane(id.clone())) {
            return self
                .cached_preview
                .as_ref()
                .map(|(_, _, lines)| lines.clone());
        }
        if let Some(View::Expose(state)) = self.views.top() {
            return state
                .tiles
                .iter()
                .find(|t| t.active_pane_id.as_ref() == Some(id))
                .map(|t| t.preview_lines.clone());
        }
        None
    }

    /// Return whether this release belongs to a predicted edge operation.
    pub(super) fn finish_dock_prediction(&mut self, drag: &DragState, point: (u16, u16)) -> bool {
        let Some((rect, zone)) = drag.dock_target else {
            self.desktop.dock_prediction = None;
            return false;
        };
        if zone == DockZone::Center {
            self.desktop.dock_prediction = None;
            return false;
        }
        if !rect.contains(point.into()) {
            self.desktop.dock_prediction = None;
            return true;
        }
        let Some(prediction) = self.desktop.dock_prediction.take() else {
            return true;
        };
        match prediction.draft {
            Ok(draft) => {
                if matches!(drag.kind, DragKind::SplitSlot { .. })
                    && matches!(self.views.top(), Some(View::Split(_)))
                {
                    self.views.pop();
                }
                self.desktop.pip_target = None;
                self.desktop.last_click = None;
                self.views.push(View::Split(draft));
                self.push_toast(
                    ToastKind::Info,
                    self.theme.tr(
                        "Layout draft ready. Enter applies · Esc cancels.",
                        "布局草稿已就绪，Enter 应用，Esc 取消。",
                    ),
                );
            }
            Err(message) => self.push_toast(ToastKind::Warning, message),
        }
        true
    }

    pub(super) fn render_dock_prediction(&self, frame: &mut ratatui::Frame<'_>) {
        if self.desktop.drag.is_none() {
            return;
        }
        let Some(prediction) = &self.desktop.dock_prediction else {
            return;
        };
        let canvas = prediction
            .draft
            .as_ref()
            .ok()
            .map(|studio| self.build_split_canvas_node(studio, &studio.root));
        // A small Exposé tile cannot show two terminal bodies after borders.
        // Expand only the prediction, retaining the original drop hit region.
        let area = frame.area();
        let preview_area = if prediction.rect.width < 38 || prediction.rect.height < 12 {
            let width = area.width.min(90);
            let height = area.height.saturating_sub(2).min(22);
            Rect::new(
                area.x + area.width.saturating_sub(width) / 2,
                area.y + area.height.saturating_sub(height) / 2,
                width,
                height,
            )
        } else {
            prediction.rect
        };
        crate::ui::render_predictive_dock(
            frame,
            preview_area,
            canvas.as_ref(),
            prediction.draft.as_ref().err().map(String::as_str),
            self.theme,
        );
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use crate::{
        app::AppOptions,
        config::Config,
        tmux::{SocketSpec, SplitDirection, Tmux, TmuxClient},
    };
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    use ratatui::{Terminal, backend::TestBackend};

    struct Server {
        client: TmuxClient,
        _dir: tempfile::TempDir,
    }
    impl Server {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let client = TmuxClient::new(SocketSpec::Path(dir.path().join("socket")))
                .with_config_file("/dev/null");
            client.new_session("docking", dir.path()).unwrap();
            Self { client, _dir: dir }
        }
        fn window(&self, name: &str) -> Window {
            let session = self.client.list_sessions().unwrap().remove(0);
            self.client
                .new_window(&session.id, Some(name), Some(self._dir.path()))
                .unwrap()
        }
        fn pane(&self, window: &Window) -> Pane {
            self.client.list_panes(Some(&window.id)).unwrap().remove(0)
        }
        fn state(&self) -> Vec<(PaneId, crate::tmux::WindowId, Option<u32>)> {
            self.client
                .list_panes(None)
                .unwrap()
                .into_iter()
                .map(|p| (p.id, p.window_id, p.pid))
                .collect()
        }
    }
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.client.kill_server();
        }
    }
    fn drag(source: &Window, pane: &Pane, target: &Pane) -> DragState {
        DragState {
            origin: (1, 1),
            cursor: (3, 3),
            active: true,
            kind: DragKind::MatrixWindow {
                window: source.clone(),
                pane_id: Some(pane.id.clone()),
                previous_preview_pane: Some(target.id.clone()),
                label: source.name.clone(),
            },
            hover_detail: String::new(),
            dock_target: Some((Rect::new(0, 0, 100, 20), DockZone::Right)),
            split_dock_slot: None,
            expose_dock_tile: None,
        }
    }
    #[test]
    fn edge_prediction_and_release_keep_tmux_unchanged_until_enter() {
        let server = Server::new();
        let target = server.window("target");
        let source = server.window("source");
        let source_pane = server.pane(&source);
        let target_pane = server.pane(&target);
        let before = server.state();
        let mut app = App::with_config(
            &server.client,
            AppOptions::default(),
            Config::default(),
            None,
        );
        let mut gesture = drag(&source, &source_pane, &target_pane);
        app.update_dock_prediction(&mut gesture);
        assert!(app.desktop.dock_prediction.as_ref().unwrap().draft.is_ok());
        assert_eq!(server.state(), before);
        assert!(app.finish_dock_prediction(&gesture, (99, 8)));
        let Some(View::Split(studio)) = app.views.top() else {
            panic!("editable draft")
        };
        assert_eq!(studio.root.leaf_count(), 2);
        assert!(studio.root.find_slot_with_pane(&source_pane.id).is_some());
        assert!(studio.root.find_slot_with_pane(&target_pane.id).is_some());
        assert_eq!(server.state(), before);
        app.handle_event(Event::Key(KeyEvent::new(
            KeyCode::Enter,
            KeyModifiers::NONE,
        )));
        assert_eq!(server.client.list_panes(Some(&target.id)).unwrap().len(), 2);
        let live = server.state();
        assert!(
            live.iter()
                .any(|(id, _, pid)| id == &source_pane.id && pid == &source_pane.pid)
        );
        assert!(
            live.iter()
                .any(|(id, _, pid)| id == &target_pane.id && pid == &target_pane.pid)
        );
    }
    #[test]
    fn multi_pane_destination_preserved_and_multi_pane_source_requires_explicit_choice() {
        let server = Server::new();
        let target = server.window("target");
        let source = server.window("source");
        let source_pane = server.pane(&source);
        let target_pane = server.pane(&target);
        server
            .client
            .split_pane(&target_pane.id, SplitDirection::Stacked)
            .unwrap();
        let before = server.state();
        let mut app = App::new(&server.client, AppOptions::default());
        let mut gesture = drag(&source, &source_pane, &target_pane);
        app.update_dock_prediction(&mut gesture);
        let draft = app
            .desktop
            .dock_prediction
            .as_ref()
            .unwrap()
            .draft
            .as_ref()
            .unwrap();
        assert_eq!(draft.root.leaf_count(), 3);
        for p in server.client.list_panes(Some(&target.id)).unwrap() {
            assert!(draft.root.find_slot_with_pane(&p.id).is_some());
        }
        assert_eq!(server.state(), before);
        server
            .client
            .split_pane(&source_pane.id, SplitDirection::SideBySide)
            .unwrap();
        app.refresh_home_data();
        app.desktop.dock_prediction = None;
        app.update_dock_prediction(&mut gesture);
        assert!(app.desktop.dock_prediction.as_ref().unwrap().draft.is_err());
        let before = server.state();
        app.finish_dock_prediction(&gesture, (99, 8));
        assert_eq!(server.state(), before);
        assert!(!matches!(app.views.top(), Some(View::Split(_))));
    }
    #[test]
    fn predicted_layout_renders_both_cached_ansi_panes_and_off_target_release_cancels() {
        let server = Server::new();
        let target = server.window("target");
        let source = server.window("source");
        let source_pane = server.pane(&source);
        let target_pane = server.pane(&target);
        let mut app = App::new(&server.client, AppOptions::default());
        let mut gesture = drag(&source, &source_pane, &target_pane);
        app.update_dock_prediction(&mut gesture);
        let prediction = app.desktop.dock_prediction.as_mut().unwrap();
        let draft = prediction.draft.as_mut().unwrap();
        draft.pane_previews.insert(
            source_pane.id.clone(),
            vec!["\x1b[31mSOURCE CONTENT\x1b[0m".into()],
        );
        draft.pane_previews.insert(
            target_pane.id.clone(),
            vec!["\x1b[32mTARGET CONTENT\x1b[0m".into()],
        );
        app.desktop.drag = Some(gesture.clone());
        let mut term = Terminal::new(TestBackend::new(110, 24)).unwrap();
        term.draw(|f| app.render_dock_prediction(f)).unwrap();
        let text = term.backend().to_string();
        assert!(
            text.contains("SOURCE CONTENT") && text.contains("TARGET CONTENT"),
            "{text}"
        );
        let before = server.state();
        assert!(app.finish_dock_prediction(&gesture, (104, 22)));
        assert_eq!(server.state(), before);
        assert!(app.desktop.dock_prediction.is_none());
    }
}

#[cfg(test)]
mod gesture_tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use crate::{
        app::AppOptions,
        tmux::{SocketSpec, Tmux, TmuxClient},
        ui::DockZone,
    };

    #[test]
    fn expose_edge_release_enters_draft_and_split_redrag_only_changes_draft() {
        let dir = tempfile::tempdir().unwrap();
        let tmux = TmuxClient::new(SocketSpec::Path(dir.path().join("sock")))
            .with_config_file("/dev/null");
        struct Cleanup(TmuxClient);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = self.0.kill_server();
            }
        }
        let _cleanup = Cleanup(tmux.clone());
        let session = tmux.new_session("predict", dir.path()).unwrap();
        let first = tmux.list_windows(Some(&session.id)).unwrap().remove(0);
        let source = tmux.new_window(&session.id, Some("source"), None).unwrap();
        let src = tmux.list_panes(Some(&source.id)).unwrap().remove(0);
        let mut app = App::new(&tmux, AppOptions::default());
        app.open_expose_view();
        let Some(View::Expose(state)) = app.views.top() else {
            panic!()
        };
        let target_index = state
            .tiles
            .iter()
            .position(|t| t.window.id == first.id)
            .unwrap();
        let source_index = state
            .tiles
            .iter()
            .position(|t| t.window.id == source.id)
            .unwrap();
        let mut drag = DragState {
            origin: (0, 0),
            cursor: (20, 10),
            active: true,
            kind: DragKind::ExposeTile {
                tile_index: source_index,
                window: source,
                pane_id: Some(src.id),
                label: "source".into(),
            },
            hover_detail: String::new(),
            dock_target: Some((Rect::new(10, 4, 70, 18), DockZone::Right)),
            split_dock_slot: None,
            expose_dock_tile: Some((target_index, DockZone::Right)),
        };
        let before = tmux.list_panes(None).unwrap();
        app.update_dock_prediction(&mut drag);
        assert!(app.desktop.dock_prediction.as_ref().unwrap().draft.is_ok());
        assert_eq!(tmux.list_panes(None).unwrap(), before);
        app.finish_dock_prediction(&drag, (79, 10));
        let Some(View::Split(studio)) = app.views.top() else {
            panic!("draft")
        };
        let original = studio.root.clone();
        let source_slot = studio.selected_slot;
        let target_slot = studio.root.first_leaf().0;
        let mut drag = DragState {
            origin: (0, 0),
            cursor: (20, 5),
            active: true,
            kind: DragKind::SplitSlot {
                slot_id: source_slot,
                label: "source".into(),
            },
            hover_detail: String::new(),
            dock_target: Some((Rect::new(10, 4, 70, 18), DockZone::Top)),
            split_dock_slot: Some((target_slot, DockZone::Top)),
            expose_dock_tile: None,
        };
        app.update_dock_prediction(&mut drag);
        assert!(app.desktop.dock_prediction.as_ref().unwrap().draft.is_ok());
        let Some(View::Split(studio)) = app.views.top() else {
            panic!()
        };
        assert_eq!(studio.root, original, "hover does not alter editable draft");
        assert_eq!(tmux.list_panes(None).unwrap(), before);
        app.finish_dock_prediction(&drag, (20, 5));
        let Some(View::Split(studio)) = app.views.top() else {
            panic!()
        };
        assert_ne!(studio.root, original);
        assert_eq!(
            tmux.list_panes(None).unwrap(),
            before,
            "release updates only the draft"
        );
    }
}
