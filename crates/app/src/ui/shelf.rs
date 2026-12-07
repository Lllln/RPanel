use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::thread;
use std::time::Duration;

use crossbeam_channel::{Sender, unbounded};
use file_shelf::{
    PackProgress, PackResult, ShelfContextAction, ShelfError, ShelfItem, ShelfItemKind,
    ShelfTempStore, analyze_context, compare_files_sha256, compute_file_sha256,
    default_archive_name, format_byte_size, format_paths_for_clipboard,
};
use gpui_kit::component::{Icon, StyledExt};
use gpui_kit::{
    App, AppContext, Context, DragMoveEvent, ExternalDragPayload, ExternalPaths, FileDragPaths,
    FocusHandle, Focusable, InteractiveElement, IntoElement, KeyBinding, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Window, actions, div, px, rgb, rgba,
};

use crate::state::{FeedbackKind, PanelFeedback};
use crate::ui::panel::palette;

const ARCHIVE_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16Z"/><path d="m3.3 7 8.7 5 8.7-5"/><path d="M12 22V12"/></svg>"#;

const FOLDER_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z"/></svg>"#;

const FILE_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/></svg>"#;

const COPY_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="14" height="14" x="8" y="8" rx="2" ry="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/></svg>"#;

const CLOSE_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M18 6 6 18"/><path d="m6 6 12 12"/></svg>"#;

const TRASH_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 6h18"/><path d="M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6"/><path d="M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2"/></svg>"#;

const UNDO_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 7v6h6"/><path d="M21 17a9 9 0 0 0-9-9 9 9 0 0 0-6 2.3L3 13"/></svg>"#;

const EXTERNAL_REVEAL_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M15 3h6v6"/><path d="M10 14 21 3"/><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/></svg>"#;

const GRIP_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="9" cy="6" r="1"/><circle cx="9" cy="12" r="1"/><circle cx="9" cy="18" r="1"/><circle cx="15" cy="6" r="1"/><circle cx="15" cy="12" r="1"/><circle cx="15" cy="18" r="1"/></svg>"#;

actions!(rpanel_shelf, [DismissShelf]);

pub fn register_shelf_keybindings(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", DismissShelf, Some("RPanelShelf"))]);
}

/// Request sent from the file shelf to the main app to open text/JSON files in floating editors.
#[derive(Debug, Clone)]
pub enum ShelfEditorRequest {
    OpenSingle(PathBuf),
    ComparePair(PathBuf, PathBuf),
}

/// Compact semi-transparent lower-corner drop target shown while dragging files.
/// Dropping files onto this overlay immediately hands them off to the full [`FileShelf`] drawer.
pub struct ShelfDropHint {
    rounded: bool,
    drop_tx: Sender<Vec<PathBuf>>,
}

impl ShelfDropHint {
    pub fn new(rounded: bool, drop_tx: Sender<Vec<PathBuf>>) -> Self {
        Self { rounded, drop_tx }
    }
}

impl Render for ShelfDropHint {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let radius = if self.rounded { px(14.0) } else { px(0.0) };

        div()
            .id("rpanel-shelf-drop-hint")
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(5.0))
            .size_full()
            .px(px(12.0))
            .rounded(radius)
            .bg(rgba(0xFFFFFFB0))
            .border_2()
            .border_dashed()
            .border_color(rgba(0x007AFF80))
            .drag_over::<ExternalPaths>(|style, _, _, _| {
                style
                    .bg(rgba(0xE8F2FFEE))
                    .border_color(rgb(palette::ACCENT))
            })
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, _| {
                let dropped = paths.paths().to_vec();
                if !dropped.is_empty() {
                    let _ = this.drop_tx.send(dropped);
                }
                window.remove_window();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(30.0))
                    .rounded_full()
                    .bg(rgba(0x007AFF22))
                    .child(
                        Icon::empty()
                            .data(ARCHIVE_SVG)
                            .size(px(15.0))
                            .text_color(rgb(palette::ACCENT)),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(rgba(0x1D1D1FE6))
                    .child("拖到这里暂存"),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgba(0x6E6E73D8))
                    .child("一键打包 .zip / 校验"),
            )
    }
}

/// Payload carried during an outbound file drag from the shelf.
#[derive(Debug, Clone)]
struct ShelfDragPayload {
    entries: Vec<(PathBuf, bool)>,
    label: String,
}

impl ShelfDragPayload {
    fn to_external_payload(&self) -> Option<ExternalDragPayload> {
        if self.entries.is_empty() {
            return None;
        }
        Some(ExternalDragPayload::Files(FileDragPaths::new(
            self.entries.iter().cloned(),
        )))
    }
}

struct ShelfDragGhost {
    label: String,
    count: usize,
}

impl Render for ShelfDragGhost {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let caption = if self.count > 1 {
            format!("{} ({} 项)", self.label, self.count)
        } else {
            self.label.clone()
        };
        div()
            .px(px(10.0))
            .py(px(6.0))
            .rounded(px(8.0))
            .bg(rgb(palette::CARD_BG))
            .border_1()
            .border_color(rgb(palette::ACCENT))
            .text_xs()
            .font_medium()
            .text_color(rgb(palette::INK_PRIMARY))
            .child(caption)
    }
}

enum PackWorkerMessage {
    Progress(PackProgress),
    Done(Result<PackResult, ShelfError>),
}

enum ShelfMode {
    Collecting,
    Packing {
        cancel: Arc<AtomicBool>,
        progress: Option<PackProgress>,
        archive_name: String,
    },
    Packed(PackResult),
}

/// In-memory shelf session state preserved while RPanel stays running (cleared on app restart).
#[derive(Debug, Clone, Default)]
pub struct ShelfSessionState {
    pub items: Vec<ShelfItem>,
    pub last_packed: Option<PackResult>,
}

pub type SharedShelfStore = Arc<Mutex<ShelfSessionState>>;

/// Floating file staging shelf drawer: drop files across folders, inspect contextual smart
/// actions, pack into a UTF-8 `.zip` on a background thread, and drag or copy the result out.
pub struct FileShelf {
    focus_handle: FocusHandle,
    items: Vec<ShelfItem>,
    last_packed: Option<PackResult>,
    mode: ShelfMode,
    feedback: Option<PanelFeedback>,
    rounded: bool,
    opened_by_edge_drag: bool,
    editor_tx: Sender<ShelfEditorRequest>,
    session_store: SharedShelfStore,
    win_drag_dispatched: bool,
}

impl FileShelf {
    pub fn new(
        initial_paths: Vec<PathBuf>,
        rounded: bool,
        opened_by_edge_drag: bool,
        editor_tx: Sender<ShelfEditorRequest>,
        session_store: SharedShelfStore,
        cx: &mut Context<Self>,
    ) -> Self {
        let (mut items, mut last_packed) = {
            let guard = session_store.lock().unwrap_or_else(|e| e.into_inner());
            (guard.items.clone(), guard.last_packed.clone())
        };
        for item in &mut items {
            item.refresh();
        }
        if last_packed
            .as_ref()
            .is_some_and(|packed| !packed.archive_path.exists())
        {
            last_packed = None;
        }
        let filtered_initial: Vec<PathBuf> = initial_paths
            .into_iter()
            .filter(|path| {
                last_packed
                    .as_ref()
                    .is_none_or(|packed| &packed.archive_path != path)
            })
            .collect();
        file_shelf::model::merge_paths(&mut items, filtered_initial);

        let shelf = Self {
            focus_handle: cx.focus_handle(),
            items,
            last_packed,
            mode: ShelfMode::Collecting,
            feedback: None,
            rounded,
            opened_by_edge_drag,
            editor_tx,
            session_store,
            win_drag_dispatched: false,
        };
        shelf.sync_session_store();
        shelf
    }

    fn sync_session_store(&self) {
        if let Ok(mut guard) = self.session_store.lock() {
            guard.items = if matches!(self.mode, ShelfMode::Packed(_)) {
                Vec::new()
            } else {
                self.items.clone()
            };
            guard.last_packed = self.last_packed.clone();
        }
    }

    fn refresh_last_packed_if_missing(&mut self) {
        if self
            .last_packed
            .as_ref()
            .is_some_and(|packed| !packed.archive_path.exists())
        {
            self.last_packed = None;
            self.sync_session_store();
        }
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty() && !matches!(self.mode, ShelfMode::Packed(_) | ShelfMode::Packing { .. })
    }

    pub fn opened_by_edge_drag(&self) -> bool {
        self.opened_by_edge_drag
    }

    pub fn add_paths(&mut self, incoming: &[PathBuf], cx: &mut Context<Self>) {
        if matches!(self.mode, ShelfMode::Packing { .. }) {
            self.set_feedback(PanelFeedback::info("正在打包中，请稍后再拖入文件"), cx);
            return;
        }
        if matches!(self.mode, ShelfMode::Packed(_)) {
            self.items.clear();
            self.mode = ShelfMode::Collecting;
        }
        let packed_path = self.last_packed.as_ref().map(|p| p.archive_path.clone());
        let filtered: Vec<PathBuf> = incoming
            .iter()
            .filter(|path| packed_path.as_ref() != Some(*path))
            .cloned()
            .collect();
        let skipped_packed = filtered.len() < incoming.len();

        let added = file_shelf::model::merge_paths(&mut self.items, filtered.iter().cloned());
        self.opened_by_edge_drag = false;
        self.sync_session_store();
        if added > 0 {
            self.set_feedback(
                PanelFeedback::info(format!("已暂存 +{added} 项，共 {} 项", self.items.len())),
                cx,
            );
        } else if skipped_packed && filtered.is_empty() {
            self.set_feedback(
                PanelFeedback::info("该文件是上次打包成品，可直接从下方分区拖出或复制"),
                cx,
            );
        } else if !filtered.is_empty() {
            self.set_feedback(PanelFeedback::info("这些文件已在暂存区中"), cx);
        }
        cx.notify();
    }

    fn remove_item(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.items.len() {
            self.items.remove(index);
            self.feedback = None;
            self.sync_session_store();
            cx.notify();
        }
    }

    fn remove_last_packed(&mut self, cx: &mut Context<Self>) {
        if let Some(prev) = self.last_packed.take() {
            let _ = std::fs::remove_file(&prev.archive_path);
            self.sync_session_store();
            self.set_feedback(PanelFeedback::info("已移除上次打包的临时压缩包"), cx);
        }
    }

    fn clear_all(&mut self, cx: &mut Context<Self>) {
        if let ShelfMode::Packing { cancel, .. } = &self.mode {
            cancel.store(true, Ordering::Relaxed);
        }
        if matches!(self.mode, ShelfMode::Packed(_))
            && let Some(prev) = self.last_packed.take()
        {
            let _ = std::fs::remove_file(&prev.archive_path);
        }
        self.items.clear();
        self.mode = ShelfMode::Collecting;
        self.feedback = None;
        self.sync_session_store();
        cx.notify();
    }

    fn undo_packed(&mut self, cx: &mut Context<Self>) {
        self.mode = ShelfMode::Collecting;
        for item in &mut self.items {
            item.refresh();
        }
        self.sync_session_store();
        self.set_feedback(PanelFeedback::info("已返回文件列表，可继续增删后重打包"), cx);
        cx.notify();
    }

    fn start_pack_zip(&mut self, cx: &mut Context<Self>) {
        for item in &mut self.items {
            item.refresh();
        }
        let valid_items: Vec<ShelfItem> = self.items.iter().filter(|i| i.exists).cloned().collect();
        if valid_items.is_empty() {
            self.set_feedback(PanelFeedback::error("没有可打包的有效文件（源文件可能已移动）"), cx);
            return;
        }

        let suggested = default_archive_name(&valid_items);
        let store = ShelfTempStore::default();
        let output_path = match store.allocate_archive_path(&suggested) {
            Ok(p) => p,
            Err(err) => {
                self.set_feedback(PanelFeedback::error(format!("无法创建临时压缩文件：{err}")), cx);
                return;
            }
        };
        let archive_name = output_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Archive.zip")
            .to_string();

        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let worker_store = Arc::clone(&self.session_store);
        let (tx, rx) = unbounded::<PackWorkerMessage>();

        self.mode = ShelfMode::Packing {
            cancel,
            progress: None,
            archive_name: archive_name.clone(),
        };
        self.feedback = None;
        cx.notify();

        thread::Builder::new()
            .name("rpanel-shelf-zip".into())
            .spawn(move || {
                let res = file_shelf::pack_items_to_zip(
                    &valid_items,
                    &output_path,
                    &worker_cancel,
                    |progress| {
                        let _ = tx.send(PackWorkerMessage::Progress(progress));
                    },
                );
                if let Ok(pack_result) = &res
                    && let Ok(mut guard) = worker_store.lock()
                {
                    guard.items.clear();
                    guard.last_packed = Some(pack_result.clone());
                }
                let _ = tx.send(PackWorkerMessage::Done(res));
            })
            .ok();

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(32))
                    .await;

                let mut latest_progress = None;
                let mut finished = None;
                while let Ok(msg) = rx.try_recv() {
                    match msg {
                        PackWorkerMessage::Progress(p) => latest_progress = Some(p),
                        PackWorkerMessage::Done(res) => {
                            finished = Some(res);
                            break;
                        }
                    }
                }

                if latest_progress.is_none() && finished.is_none() {
                    continue;
                }

                let should_stop = this
                    .update(cx, |shelf, cx| {
                        if let Some(res) = finished {
                            match res {
                                Ok(pack_result) => {
                                    shelf.last_packed = Some(pack_result.clone());
                                    shelf.mode = ShelfMode::Packed(pack_result);
                                    shelf.sync_session_store();
                                    shelf.set_feedback(
                                        PanelFeedback::info("打包完成，可直接把 ZIP 卡片拖出发送"),
                                        cx,
                                    );
                                }
                                Err(ShelfError::Cancelled) => {
                                    shelf.mode = ShelfMode::Collecting;
                                    shelf.set_feedback(PanelFeedback::info("已取消打包"), cx);
                                }
                                Err(err) => {
                                    shelf.mode = ShelfMode::Collecting;
                                    shelf.set_feedback(
                                        PanelFeedback::error(format!("打包失败：{err}")),
                                        cx,
                                    );
                                }
                            }
                            cx.notify();
                            return true;
                        }

                        if let (Some(progress), ShelfMode::Packing { progress: slot, .. }) =
                            (latest_progress, &mut shelf.mode)
                        {
                            *slot = Some(progress);
                            cx.notify();
                        }
                        false
                    })
                    .unwrap_or(true);

                if should_stop {
                    break;
                }
            }
        })
        .detach();
    }

    fn cancel_pack(&mut self, cx: &mut Context<Self>) {
        if let ShelfMode::Packing { cancel, .. } = &self.mode {
            cancel.store(true, Ordering::Relaxed);
            self.set_feedback(PanelFeedback::info("正在取消打包…"), cx);
            cx.notify();
        }
    }

    fn copy_files_to_clipboard(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        match file_shelf::platform::copy_files_to_clipboard(&paths) {
            Ok(()) => {
                let count = paths.len();
                let shortcut = if cfg!(target_os = "macos") {
                    "⌘V"
                } else {
                    "Ctrl+V"
                };
                self.set_feedback(
                    PanelFeedback::info(format!("已复制 {count} 项文件，可直接 {shortcut} 粘贴")),
                    cx,
                );
            }
            Err(err) => {
                self.set_feedback(PanelFeedback::error(format!("复制文件失败：{err}")), cx);
            }
        }
    }

    fn copy_paths_text(&mut self, cx: &mut Context<Self>) {
        let text = match &self.mode {
            ShelfMode::Packed(res) => res.archive_path.to_string_lossy().into_owned(),
            _ => format_paths_for_clipboard(&self.items),
        };
        if text.is_empty() {
            return;
        }
        match input_hook::clipboard::write_clipboard_text(&text) {
            Ok(()) => self.set_feedback(PanelFeedback::info("已复制文件路径到剪贴板"), cx),
            Err(err) => self.set_feedback(PanelFeedback::error(format!("复制路径失败：{err}")), cx),
        }
    }

    fn reveal_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if let Err(err) = file_shelf::platform::reveal_in_file_manager(&path) {
            self.set_feedback(PanelFeedback::error(format!("定位文件失败：{err}")), cx);
        }
    }

    fn run_sha256_copy(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.set_feedback(PanelFeedback::info("正在计算 SHA256…"), cx);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { compute_file_sha256(&path) })
                .await;
            let _ = this.update(cx, |shelf, cx| match result {
                Ok(digest) => {
                    let short = &digest[..12.min(digest.len())];
                    match input_hook::clipboard::write_clipboard_text(&digest) {
                        Ok(()) => shelf.set_feedback(
                            PanelFeedback::info(format!("已复制 SHA256：{short}…")),
                            cx,
                        ),
                        Err(err) => shelf.set_feedback(
                            PanelFeedback::error(format!("写入剪贴板失败：{err}")),
                            cx,
                        ),
                    }
                }
                Err(err) => {
                    shelf.set_feedback(PanelFeedback::error(format!("计算失败：{err}")), cx);
                }
            });
        })
        .detach();
    }

    fn run_sha256_compare(&mut self, first: PathBuf, second: PathBuf, cx: &mut Context<Self>) {
        self.set_feedback(PanelFeedback::info("正在比对 SHA256…"), cx);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { compare_files_sha256(&first, &second) })
                .await;
            let _ = this.update(cx, |shelf, cx| match result {
                Ok(cmp) => {
                    if cmp.identical {
                        let short = &cmp.first_sha256[..10.min(cmp.first_sha256.len())];
                        shelf.set_feedback(
                            PanelFeedback::info(format!("SHA256 完全一致（{short}…）")),
                            cx,
                        );
                    } else {
                        shelf.set_feedback(
                            PanelFeedback::error("两个文件的 SHA256 校验值不一致"),
                            cx,
                        );
                    }
                }
                Err(err) => {
                    shelf.set_feedback(PanelFeedback::error(format!("比对失败：{err}")), cx);
                }
            });
        })
        .detach();
    }

    fn execute_context_action(&mut self, action: ShelfContextAction, cx: &mut Context<Self>) {
        match action {
            ShelfContextAction::PackZip => self.start_pack_zip(cx),
            ShelfContextAction::OpenInEditor(path) => {
                let _ = self.editor_tx.send(ShelfEditorRequest::OpenSingle(path));
                self.set_feedback(PanelFeedback::info("已在 RPanel 悬浮编辑器中打开"), cx);
            }
            ShelfContextAction::CompareInEditors(first, second) => {
                let _ = self
                    .editor_tx
                    .send(ShelfEditorRequest::ComparePair(first, second));
                self.set_feedback(PanelFeedback::info("已并排打开两个对比面板"), cx);
            }
            ShelfContextAction::CopySha256(path) => self.run_sha256_copy(path, cx),
            ShelfContextAction::CompareHash(first, second) => {
                self.run_sha256_compare(first, second, cx);
            }
        }
    }

    fn set_feedback(&mut self, fb: PanelFeedback, cx: &mut Context<Self>) {
        self.feedback = Some(fb);
        cx.notify();
    }

    fn all_valid_drag_entries(&self) -> Vec<(PathBuf, bool)> {
        self.items
            .iter()
            .filter(|i| i.exists)
            .map(|i| (i.path.clone(), i.is_dir))
            .collect()
    }

    fn handle_windows_drag_move(
        &mut self,
        event: &DragMoveEvent<ShelfDragPayload>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if file_shelf::platform::uses_gpui_native_external_drag() || self.win_drag_dispatched {
            return;
        }
        let pos = event.event.position;
        let bounds = event.bounds;
        let near_or_outside = pos.x <= bounds.origin.x + px(6.0)
            || pos.x >= bounds.origin.x + bounds.size.width - px(6.0)
            || pos.y <= bounds.origin.y + px(6.0)
            || pos.y >= bounds.origin.y + bounds.size.height - px(6.0);
        if !near_or_outside {
            return;
        }

        let paths: Vec<PathBuf> = event
            .drag(cx)
            .entries
            .iter()
            .map(|(p, _)| p.clone())
            .collect();
        if paths.is_empty() {
            return;
        }

        self.win_drag_dispatched = true;
        cx.stop_active_drag(window);
        let drag_res = file_shelf::platform::start_native_file_drag(&paths);
        self.win_drag_dispatched = false;
        if let Err(err) = drag_res {
            self.set_feedback(PanelFeedback::error(format!("原生拖出失败：{err}")), cx);
        }
    }
}

impl Focusable for FileShelf {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

fn action_button_label(action: &ShelfContextAction) -> &'static str {
    match action {
        ShelfContextAction::PackZip => "一键打包 .zip",
        ShelfContextAction::OpenInEditor(_) => "在编辑器中打开",
        ShelfContextAction::CompareInEditors(_, _) => "并排对比",
        ShelfContextAction::CopySha256(_) => "复制 SHA256",
        ShelfContextAction::CompareHash(_, _) => "比对 SHA256",
    }
}

fn item_badge_colors(kind: ShelfItemKind) -> (u32, u32) {
    match kind {
        ShelfItemKind::Directory => (palette::AMBER_TINT, palette::AMBER_ACCENT),
        ShelfItemKind::TextOrData => (palette::ACCENT_TINT, palette::ACCENT),
        ShelfItemKind::Image => (palette::PURPLE_TINT, palette::PURPLE_ACCENT),
        ShelfItemKind::Archive => (palette::TS_TINT, palette::TS_ACCENT),
        ShelfItemKind::BinaryOrOther => (palette::PILL_BG, palette::INK_SECONDARY),
    }
}

impl Render for FileShelf {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let radius = if self.rounded { px(12.0) } else { px(0.0) };
        let valid_count = self.items.iter().filter(|i| i.exists).count();
        let known_bytes: u64 = self.items.iter().filter_map(|i| i.size_bytes).sum();

        let header_badge = match &self.mode {
            ShelfMode::Packed(_) => "ZIP 就绪".to_string(),
            ShelfMode::Packing { .. } => "打包中".to_string(),
            ShelfMode::Collecting if valid_count == 0 => "拖入文件".to_string(),
            ShelfMode::Collecting if known_bytes > 0 => {
                format!("{valid_count} 项 · {}", format_byte_size(known_bytes))
            }
            ShelfMode::Collecting => format!("{valid_count} 项"),
        };

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(38.0))
            .px(px(12.0))
            .bg(rgb(palette::HEADER_BG))
            .rounded_tl(radius)
            .rounded_tr(radius)
            .border_b_1()
            .border_color(rgb(palette::BORDER_SUBTLE))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        Icon::empty()
                            .data(ARCHIVE_SVG)
                            .size(px(14.0))
                            .text_color(rgb(palette::ACCENT)),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(rgb(palette::INK_PRIMARY))
                            .child("文件暂存区"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded_full()
                            .bg(rgb(palette::PILL_BG))
                            .text_xs()
                            .font_medium()
                            .text_color(rgb(palette::INK_SECONDARY))
                            .child(header_badge),
                    )
                    .child(
                        div()
                            .id("shelf-close-btn")
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(22.0))
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .text_color(rgb(palette::INK_SECONDARY))
                            .hover(|s| s.bg(rgb(palette::HOVER_BG)).text_color(rgb(palette::INK_PRIMARY)))
                            .active(|s| s.bg(rgb(palette::ACTIVE_BG)))
                            .on_click(cx.listener(|_, _, window, _| {
                                window.remove_window();
                            }))
                            .child(Icon::empty().data(CLOSE_SVG).size(px(13.0))),
                    ),
            );

        let body = match &self.mode {
            ShelfMode::Packing {
                progress,
                archive_name,
                ..
            } => self.render_packing_body(archive_name.clone(), progress.clone(), cx),
            ShelfMode::Packed(res) => self.render_packed_body(res.clone(), cx),
            ShelfMode::Collecting => self.render_collecting_body(cx),
        };

        let feedback_strip = self.feedback.as_ref().map(|fb| {
            let (bg, border, fg) = match fb.kind {
                FeedbackKind::Info => (palette::ACCENT_TINT, palette::ACCENT_BORDER, palette::ACCENT),
                FeedbackKind::Error => (palette::ERR_TINT, palette::ERR_BORDER, palette::ERR_TEXT),
            };
            div()
                .mx(px(10.0))
                .mb(px(8.0))
                .px(px(9.0))
                .py(px(5.0))
                .rounded(px(7.0))
                .bg(rgb(bg))
                .border_1()
                .border_color(rgb(border))
                .text_xs()
                .text_color(rgb(fg))
                .truncate()
                .child(fb.message.clone())
        });

        div()
            .id("rpanel-file-shelf-root")
            .key_context("RPanelShelf")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|_, _: &DismissShelf, window, _| {
                window.remove_window();
            }))
            .on_drag_move::<ShelfDragPayload>(cx.listener(|this, event, window, cx| {
                this.handle_windows_drag_move(event, window, cx);
            }))
            .drag_over::<ExternalPaths>(|style, _, _, _| {
                style
                    .border_color(rgb(palette::ACCENT))
                    .bg(rgb(palette::ACCENT_TINT))
            })
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.add_paths(paths.paths(), cx);
            }))
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(palette::SURFACE_BG))
            .rounded(radius)
            .border_1()
            .border_color(rgb(palette::BORDER_OUTER))
            .overflow_hidden()
            .child(header)
            .child(body)
            .children(feedback_strip)
    }
}

impl FileShelf {
    fn render_collecting_body(&mut self, cx: &mut Context<Self>) -> gpui_kit::Div {
        self.refresh_last_packed_if_missing();
        let last_packed = self.last_packed.clone();

        if self.items.is_empty() {
            let empty_subtitle = if last_packed.is_some() {
                "新拖入的文件会单独暂存，不会混入上次打包成品"
            } else {
                "支持跨目录收集、一键打包 .zip、校验 SHA256，或直接打开 JSON/文本"
            };
            let drop_zone = div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .m(px(10.0))
                .px(px(16.0))
                .rounded(px(10.0))
                .bg(rgb(palette::CARD_BG))
                .border_1()
                .border_color(rgb(palette::BORDER_SUBTLE))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(40.0))
                        .rounded_full()
                        .bg(rgb(palette::ACCENT_TINT))
                        .child(
                            Icon::empty()
                                .data(ARCHIVE_SVG)
                                .size(px(20.0))
                                .text_color(rgb(palette::ACCENT)),
                        ),
                )
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(rgb(palette::INK_PRIMARY))
                        .child("将文件或文件夹拖到这里"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette::INK_SECONDARY))
                        .text_center()
                        .child(empty_subtitle),
                );

            return div()
                .flex_1()
                .flex()
                .flex_col()
                .min_h_0()
                .child(drop_zone)
                .children(last_packed.map(|packed| self.render_last_packed_section(packed, cx)));
        }

        let suggestion = analyze_context(&self.items);
        let all_drag_entries = self.all_valid_drag_entries();
        let all_valid_paths: Vec<PathBuf> = all_drag_entries.iter().map(|(p, _)| p.clone()).collect();

        let mut list = div()
            .id("shelf-items-scroll")
            .flex_1()
            .flex()
            .flex_col()
            .gap(px(5.0))
            .px(px(10.0))
            .py(px(8.0))
            .overflow_y_scroll();

        if last_packed.is_some() {
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(2.0))
                    .pb(px(1.0))
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(rgb(palette::INK_TERTIARY))
                            .child("待打包文件"),
                    ),
            );
        }

        for (idx, item) in self.items.iter().enumerate() {
            let (badge_bg, badge_fg) = item_badge_colors(item.kind);
            let badge_text = item.badge_label();
            let sub_meta = if !item.exists {
                "源文件已不存在".to_string()
            } else {
                match (item.parent_label(), item.size_bytes) {
                    (Some(parent), Some(sz)) => format!("{parent} · {}", format_byte_size(sz)),
                    (Some(parent), None) => format!("{parent} · 文件夹"),
                    (None, Some(sz)) => format_byte_size(sz),
                    (None, None) => "文件夹".to_string(),
                }
            };
            let drag_payload = ShelfDragPayload {
                entries: vec![(item.path.clone(), item.is_dir)],
                label: item.name.clone(),
            };
            let item_icon = if item.is_dir { FOLDER_SVG } else { FILE_SVG };

            let row = div()
                .id(SharedString::from(format!("shelf-item-{idx}")))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(7.0))
                .px(px(8.0))
                .py(px(6.0))
                .rounded(px(8.0))
                .bg(rgb(palette::CARD_BG))
                .border_1()
                .border_color(rgb(if item.exists {
                    palette::BORDER_SUBTLE
                } else {
                    palette::ERR_BORDER
                }))
                .cursor_grab()
                .hover(|s| s.border_color(rgb(palette::ACCENT_BORDER)))
                .on_drag(drag_payload, |drag, _, _, cx| {
                    cx.new(|_| ShelfDragGhost {
                        label: drag.label.clone(),
                        count: drag.entries.len(),
                    })
                })
                .external_drag_payload::<ShelfDragPayload>(|drag, _, _| drag.to_external_payload())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.0))
                        .min_w_0()
                        .flex_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(26.0))
                                .rounded(px(6.0))
                                .flex_shrink_0()
                                .bg(rgb(badge_bg))
                                .child(
                                    Icon::empty()
                                        .data(item_icon)
                                        .size(px(14.0))
                                        .text_color(rgb(badge_fg)),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .min_w_0()
                                .flex_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_medium()
                                        .text_color(rgb(if item.exists {
                                            palette::INK_PRIMARY
                                        } else {
                                            palette::ERR_TEXT
                                        }))
                                        .truncate()
                                        .child(item.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(palette::INK_TERTIARY))
                                        .truncate()
                                        .child(sub_meta),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .flex_shrink_0()
                        .child(
                            div()
                                .px(px(5.0))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .bg(rgb(badge_bg))
                                .text_xs()
                                .font_medium()
                                .text_color(rgb(badge_fg))
                                .child(badge_text),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("shelf-remove-{idx}")))
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(20.0))
                                .rounded(px(5.0))
                                .cursor_pointer()
                                .text_color(rgb(palette::INK_TERTIARY))
                                .hover(|s| {
                                    s.bg(rgb(palette::ERR_TINT)).text_color(rgb(palette::ERR_TEXT))
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.remove_item(idx, cx);
                                }))
                                .child(Icon::empty().data(CLOSE_SVG).size(px(11.0))),
                        ),
                );

            list = list.child(row);
        }

        let mut action_panel = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .px(px(10.0))
            .py(px(8.0))
            .bg(rgb(palette::HEADER_BG))
            .border_t_1()
            .border_color(rgb(palette::BORDER_SUBTLE));

        if let Some(suggestion) = suggestion {
            let primary_action = suggestion.primary.clone();
            let secondary_action = suggestion.secondary.clone();
            let primary_label = action_button_label(&primary_action);

            action_panel = action_panel
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette::INK_SECONDARY))
                        .truncate()
                        .child(suggestion.summary_hint),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id("shelf-primary-action")
                                .flex_1()
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap(px(5.0))
                                .h(px(32.0))
                                .px(px(10.0))
                                .rounded(px(8.0))
                                .bg(rgb(palette::ACCENT))
                                .text_xs()
                                .font_semibold()
                                .text_color(rgb(0xFFFFFF))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(palette::ACCENT_HOVER)))
                                .active(|s| s.bg(rgb(palette::ACCENT_ACTIVE)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.execute_context_action(primary_action.clone(), cx);
                                }))
                                .child(primary_label),
                        )
                        .children(secondary_action.map(|sec| {
                            let label = action_button_label(&sec);
                            div()
                                .id("shelf-secondary-action")
                                .flex()
                                .items_center()
                                .justify_center()
                                .h(px(32.0))
                                .px(px(10.0))
                                .rounded(px(8.0))
                                .bg(rgb(palette::CARD_BG))
                                .border_1()
                                .border_color(rgb(palette::BORDER_OUTER))
                                .text_xs()
                                .font_medium()
                                .text_color(rgb(palette::INK_PRIMARY))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(palette::HOVER_BG)))
                                .active(|s| s.bg(rgb(palette::ACTIVE_BG)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.execute_context_action(sec.clone(), cx);
                                }))
                                .child(label)
                        })),
                );
        }

        let drag_all_payload = ShelfDragPayload {
            entries: all_drag_entries,
            label: "全部暂存文件".to_string(),
        };

        let utility_row = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(5.0))
            .child(
                div()
                    .id("shelf-drag-all")
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .h(px(26.0))
                    .px(px(8.0))
                    .rounded(px(6.0))
                    .bg(rgb(palette::PILL_BG))
                    .text_xs()
                    .font_medium()
                    .text_color(rgb(palette::INK_PRIMARY))
                    .cursor_grab()
                    .hover(|s| s.bg(rgb(palette::HOVER_BG)))
                    .on_drag(drag_all_payload, |drag, _, _, cx| {
                        cx.new(|_| ShelfDragGhost {
                            label: drag.label.clone(),
                            count: drag.entries.len(),
                        })
                    })
                    .external_drag_payload::<ShelfDragPayload>(|drag, _, _| {
                        drag.to_external_payload()
                    })
                    .child(Icon::empty().data(GRIP_SVG).size(px(12.0)))
                    .child("拖出全部"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        div()
                            .id("shelf-copy-files")
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .h(px(26.0))
                            .px(px(7.0))
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .text_xs()
                            .text_color(rgb(palette::INK_SECONDARY))
                            .hover(|s| {
                                s.bg(rgb(palette::HOVER_BG))
                                    .text_color(rgb(palette::INK_PRIMARY))
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.copy_files_to_clipboard(all_valid_paths.clone(), cx);
                            }))
                            .child(Icon::empty().data(COPY_SVG).size(px(11.0)))
                            .child("复制文件"),
                    )
                    .child(
                        div()
                            .id("shelf-copy-paths")
                            .flex()
                            .items_center()
                            .h(px(26.0))
                            .px(px(7.0))
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .text_xs()
                            .text_color(rgb(palette::INK_SECONDARY))
                            .hover(|s| {
                                s.bg(rgb(palette::HOVER_BG))
                                    .text_color(rgb(palette::INK_PRIMARY))
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.copy_paths_text(cx);
                            }))
                            .child("路径"),
                    )
                    .child(
                        div()
                            .id("shelf-clear-all")
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(26.0))
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .text_color(rgb(palette::INK_TERTIARY))
                            .hover(|s| {
                                s.bg(rgb(palette::ERR_TINT))
                                    .text_color(rgb(palette::ERR_TEXT))
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.clear_all(cx);
                            }))
                            .child(Icon::empty().data(TRASH_SVG).size(px(12.0))),
                    ),
            );

        action_panel = action_panel.child(utility_row);

        div()
            .flex_1()
            .flex()
            .flex_col()
            .min_h_0()
            .child(list)
            .children(last_packed.map(|packed| self.render_last_packed_section(packed, cx)))
            .child(action_panel)
    }

    fn render_last_packed_section(
        &mut self,
        res: PackResult,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let zip_name = res
            .archive_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Archive.zip")
            .to_string();
        let meta_text = format!(
            "{} · {} 项",
            format_byte_size(res.compressed_bytes),
            res.entry_count
        );
        let zip_drag = ShelfDragPayload {
            entries: vec![(res.archive_path.clone(), false)],
            label: zip_name.clone(),
        };
        let zip_for_copy = vec![res.archive_path.clone()];
        let zip_for_reveal = res.archive_path.clone();
        let zip_for_hash = res.archive_path.clone();

        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .px(px(10.0))
            .py(px(8.0))
            .border_t_1()
            .border_color(rgb(palette::BORDER_SUBTLE))
            .bg(rgb(palette::SURFACE_BG))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(2.0))
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(rgb(palette::INK_TERTIARY))
                            .child("上一次打包"),
                    )
                    .child(
                        div()
                            .px(px(6.0))
                            .py(px(1.0))
                            .rounded_full()
                            .bg(rgb(palette::TS_TINT))
                            .text_xs()
                            .text_color(rgb(palette::TS_ACCENT))
                            .child("不参与下次打包"),
                    ),
            )
            .child(
                div()
                    .id("shelf-last-packed-card")
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(7.0))
                    .px(px(8.0))
                    .py(px(6.0))
                    .rounded(px(8.0))
                    .bg(rgb(palette::CARD_BG))
                    .border_1()
                    .border_color(rgb(palette::TS_BORDER))
                    .cursor_grab()
                    .hover(|s| s.border_color(rgb(palette::ACCENT)))
                    .on_drag(zip_drag, |drag, _, _, cx| {
                        cx.new(|_| ShelfDragGhost {
                            label: drag.label.clone(),
                            count: 1,
                        })
                    })
                    .external_drag_payload::<ShelfDragPayload>(|drag, _, _| {
                        drag.to_external_payload()
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.0))
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(26.0))
                                    .rounded(px(6.0))
                                    .flex_shrink_0()
                                    .bg(rgb(palette::TS_TINT))
                                    .child(
                                        Icon::empty()
                                            .data(ARCHIVE_SVG)
                                            .size(px(14.0))
                                            .text_color(rgb(palette::TS_ACCENT)),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .min_w_0()
                                    .flex_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_medium()
                                            .text_color(rgb(palette::INK_PRIMARY))
                                            .truncate()
                                            .child(zip_name),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(palette::INK_TERTIARY))
                                            .truncate()
                                            .child(meta_text),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .flex_shrink_0()
                            .child(
                                div()
                                    .id("shelf-last-packed-copy")
                                    .flex()
                                    .items_center()
                                    .h(px(22.0))
                                    .px(px(6.0))
                                    .rounded(px(5.0))
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(rgb(palette::INK_SECONDARY))
                                    .hover(|s| {
                                        s.bg(rgb(palette::HOVER_BG))
                                            .text_color(rgb(palette::INK_PRIMARY))
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.copy_files_to_clipboard(zip_for_copy.clone(), cx);
                                    }))
                                    .child("复制"),
                            )
                            .child(
                                div()
                                    .id("shelf-last-packed-reveal")
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(22.0))
                                    .rounded(px(5.0))
                                    .cursor_pointer()
                                    .text_color(rgb(palette::INK_SECONDARY))
                                    .hover(|s| {
                                        s.bg(rgb(palette::HOVER_BG))
                                            .text_color(rgb(palette::INK_PRIMARY))
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.reveal_path(zip_for_reveal.clone(), cx);
                                    }))
                                    .child(
                                        Icon::empty()
                                            .data(EXTERNAL_REVEAL_SVG)
                                            .size(px(11.0)),
                                    ),
                            )
                            .child(
                                div()
                                    .id("shelf-last-packed-sha")
                                    .flex()
                                    .items_center()
                                    .h(px(22.0))
                                    .px(px(5.0))
                                    .rounded(px(5.0))
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(rgb(palette::INK_SECONDARY))
                                    .hover(|s| {
                                        s.bg(rgb(palette::HOVER_BG))
                                            .text_color(rgb(palette::INK_PRIMARY))
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.run_sha256_copy(zip_for_hash.clone(), cx);
                                    }))
                                    .child("SHA"),
                            )
                            .child(
                                div()
                                    .id("shelf-last-packed-remove")
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(22.0))
                                    .rounded(px(5.0))
                                    .cursor_pointer()
                                    .text_color(rgb(palette::INK_TERTIARY))
                                    .hover(|s| {
                                        s.bg(rgb(palette::ERR_TINT))
                                            .text_color(rgb(palette::ERR_TEXT))
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.remove_last_packed(cx);
                                    }))
                                    .child(Icon::empty().data(CLOSE_SVG).size(px(11.0))),
                            ),
                    ),
            )
    }

    fn render_packing_body(
        &mut self,
        archive_name: String,
        progress: Option<PackProgress>,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let fraction = progress.as_ref().map(|p| p.fraction()).unwrap_or(0.08);
        let pct = (fraction * 100.0).round() as u32;
        let detail = match &progress {
            Some(p) => format!(
                "{}/{} 文件 · {} / {}",
                p.files_done,
                p.files_total,
                format_byte_size(p.bytes_done),
                format_byte_size(p.bytes_total)
            ),
            None => "正在扫描文件列表…".to_string(),
        };
        let current = progress
            .as_ref()
            .map(|p| p.current_name.clone())
            .unwrap_or_default();

        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(10.0))
            .m(px(10.0))
            .px(px(16.0))
            .rounded(px(10.0))
            .bg(rgb(palette::CARD_BG))
            .border_1()
            .border_color(rgb(palette::BORDER_SUBTLE))
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .text_color(rgb(palette::INK_PRIMARY))
                    .truncate()
                    .max_w_full()
                    .child(format!("正在打包 {archive_name}")),
            )
            .child(
                div()
                    .w_full()
                    .h(px(6.0))
                    .rounded_full()
                    .bg(rgb(palette::PILL_BG))
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .w(px((240.0 * fraction).clamp(12.0, 240.0)))
                            .rounded_full()
                            .bg(rgb(palette::ACCENT)),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(rgb(palette::INK_SECONDARY))
                    .child(format!("{pct}% · {detail}")),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(palette::INK_TERTIARY))
                    .truncate()
                    .max_w_full()
                    .child(current),
            )
            .child(
                div()
                    .id("shelf-cancel-pack")
                    .mt(px(4.0))
                    .px(px(14.0))
                    .py(px(5.0))
                    .rounded(px(7.0))
                    .bg(rgb(palette::PILL_BG))
                    .text_xs()
                    .font_medium()
                    .text_color(rgb(palette::INK_PRIMARY))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(palette::HOVER_BG)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.cancel_pack(cx);
                    }))
                    .child("取消打包"),
            )
    }

    fn render_packed_body(&mut self, res: PackResult, cx: &mut Context<Self>) -> gpui_kit::Div {
        let zip_name = res
            .archive_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Archive.zip")
            .to_string();
        let ratio_text = if res.uncompressed_bytes > 0 && res.compressed_bytes < res.uncompressed_bytes {
            let saved = ((res.uncompressed_bytes - res.compressed_bytes) * 100)
                / res.uncompressed_bytes;
            format!(
                "{} · 节省 {saved}% · {} 项",
                format_byte_size(res.compressed_bytes),
                res.entry_count
            )
        } else {
            format!(
                "{} · {} 项",
                format_byte_size(res.compressed_bytes),
                res.entry_count
            )
        };

        let zip_drag = ShelfDragPayload {
            entries: vec![(res.archive_path.clone(), false)],
            label: zip_name.clone(),
        };
        let zip_for_copy = vec![res.archive_path.clone()];
        let zip_for_reveal = res.archive_path.clone();
        let zip_for_hash = res.archive_path.clone();

        div()
            .flex_1()
            .flex()
            .flex_col()
            .justify_between()
            .p(px(10.0))
            .gap(px(10.0))
            .child(
                div()
                    .id("shelf-packed-zip-card")
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(8.0))
                    .px(px(14.0))
                    .rounded(px(10.0))
                    .bg(rgb(palette::CARD_BG))
                    .border_1()
                    .border_color(rgb(palette::TS_BORDER))
                    .cursor_grab()
                    .hover(|s| s.border_color(rgb(palette::ACCENT)))
                    .on_drag(zip_drag, |drag, _, _, cx| {
                        cx.new(|_| ShelfDragGhost {
                            label: drag.label.clone(),
                            count: 1,
                        })
                    })
                    .external_drag_payload::<ShelfDragPayload>(|drag, _, _| {
                        drag.to_external_payload()
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(46.0))
                            .rounded(px(12.0))
                            .bg(rgb(palette::TS_TINT))
                            .child(
                                Icon::empty()
                                    .data(ARCHIVE_SVG)
                                    .size(px(24.0))
                                    .text_color(rgb(palette::TS_ACCENT)),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(rgb(palette::INK_PRIMARY))
                            .truncate()
                            .max_w_full()
                            .child(zip_name),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(palette::INK_SECONDARY))
                            .child(ratio_text),
                    )
                    .child(
                        div()
                            .mt(px(4.0))
                            .px(px(10.0))
                            .py(px(4.0))
                            .rounded_full()
                            .bg(rgb(palette::ACCENT_TINT))
                            .text_xs()
                            .font_medium()
                            .text_color(rgb(palette::ACCENT))
                            .child("按住此卡片直接拖出到任意应用"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id("shelf-zip-copy")
                                    .flex_1()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(5.0))
                                    .h(px(32.0))
                                    .rounded(px(8.0))
                                    .bg(rgb(palette::ACCENT))
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(rgb(0xFFFFFF))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(palette::ACCENT_HOVER)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.copy_files_to_clipboard(zip_for_copy.clone(), cx);
                                    }))
                                    .child(Icon::empty().data(COPY_SVG).size(px(12.0)))
                                    .child("复制 ZIP 文件"),
                            )
                            .child(
                                div()
                                    .id("shelf-zip-reveal")
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(4.0))
                                    .h(px(32.0))
                                    .px(px(10.0))
                                    .rounded(px(8.0))
                                    .bg(rgb(palette::CARD_BG))
                                    .border_1()
                                    .border_color(rgb(palette::BORDER_OUTER))
                                    .text_xs()
                                    .font_medium()
                                    .text_color(rgb(palette::INK_PRIMARY))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(palette::HOVER_BG)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.reveal_path(zip_for_reveal.clone(), cx);
                                    }))
                                    .child(Icon::empty().data(EXTERNAL_REVEAL_SVG).size(px(12.0)))
                                    .child("定位"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id("shelf-zip-undo")
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .h(px(26.0))
                                    .px(px(8.0))
                                    .rounded(px(6.0))
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(rgb(palette::INK_SECONDARY))
                                    .hover(|s| {
                                        s.bg(rgb(palette::HOVER_BG))
                                            .text_color(rgb(palette::INK_PRIMARY))
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.undo_packed(cx);
                                    }))
                                    .child(Icon::empty().data(UNDO_SVG).size(px(11.0)))
                                    .child("返回列表"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .id("shelf-zip-sha256")
                                            .flex()
                                            .items_center()
                                            .h(px(26.0))
                                            .px(px(8.0))
                                            .rounded(px(6.0))
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(rgb(palette::INK_SECONDARY))
                                            .hover(|s| {
                                                s.bg(rgb(palette::HOVER_BG))
                                                    .text_color(rgb(palette::INK_PRIMARY))
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.run_sha256_copy(zip_for_hash.clone(), cx);
                                            }))
                                            .child("SHA256"),
                                    )
                                    .child(
                                        div()
                                            .id("shelf-zip-clear")
                                            .flex()
                                            .items_center()
                                            .h(px(26.0))
                                            .px(px(8.0))
                                            .rounded(px(6.0))
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(rgb(palette::ERR_TEXT))
                                            .hover(|s| s.bg(rgb(palette::ERR_TINT)))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.clear_all(cx);
                                            }))
                                            .child("清空"),
                                    ),
                            ),
                    ),
            )
    }
}
