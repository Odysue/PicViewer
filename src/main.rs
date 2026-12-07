//! 离线图片查看器 + OCR，基于 GPUI。
//!
//! 快捷键（Windows/Linux 为 Ctrl，macOS 为 Cmd）：
//!   Ctrl+O 打开图片/视频，Ctrl+V 粘贴剪贴板图片，Ctrl+R 开始 OCR，
//!   Ctrl+C 复制识别文本，Ctrl+H 切换历史，Ctrl+, 设置，+/- 缩放，0 适应窗口。
//!
//! 工具栏位于窗口下方，设置按钮在右上角，QQ 群入口只在设置面板内。

// Release 构建隐藏控制台窗口；开发调试时保留控制台。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, ClipboardItem, Context, Div, FocusHandle, KeyBinding, MouseButton, PaintQuad,
    PathPromptOptions, QuitMode, RenderImage, SharedString, Stateful, TitlebarOptions, Window,
    WindowBounds, WindowOptions, actions, canvas, colors::Colors, div, img, point, prelude::*, px,
    rgba, size,
};
use image::RgbaImage;

use pic_ocr_viewer::{
    assoc,
    clipboard::image_from_clipboard,
    history::{HistoryEntry, HistoryStore},
    media::{self, VideoMeta},
    model_dir::resolve_model_dir,
    ocr::{OcrEngine, RecognizedLine},
    settings::{model_dir_ready, Settings},
    text_actions::{first_url, open_in_browser, open_with_system},
    updater::{self, QQ_GROUP_URL},
};

const PANEL_WIDTH: f32 = 340.0;
const CONTEXT: &str = "Viewer";

actions!(
    viewer,
    [
        OpenImage,
        PasteImage,
        RunOcr,
        CopyText,
        ToggleHistory,
        ZoomIn,
        ZoomOut,
        FitImage,
        OpenSettings,
        RotateLeft,
        RotateRight,
        TogglePlayback,
        OpenExternal
    ]
);

/// 设置面板中的子视图。
#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    General,
    Update,
}

/// 更新检查状态。
#[derive(Clone, Debug)]
enum UpdateState {
    Idle,
    Checking,
    Done(Result<pic_ocr_viewer::updater::ReleaseInfo, String>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PanelMode {
    Results,
    History,
    Settings,
}

/// 右键弹出的上下文菜单状态。
#[derive(Clone)]
struct ContextMenu {
    /// 行序号（对应 self.lines），None 表示面板级菜单。
    index: Option<usize>,
    /// 菜单在窗口中的锚点位置。
    origin: gpui::Point<gpui::Pixels>,
}

/// 视频播放状态：解码线程持续把帧送进 `frames`，界面按固定间隔取最新帧。
struct VideoPlayback {
    frames: Receiver<RgbaImage>,
    raw: Option<RgbaImage>,
    rendered: Option<Arc<RenderImage>>,
    size: (u32, u32),
    playing: bool,
    generation: u64,
    meta: Option<VideoMeta>,
    started: Instant,
}

struct Viewer {
    focus: FocusHandle,
    engine: Arc<OcrEngine>,
    history: HistoryStore,
    path: Option<PathBuf>,
    /// 当前显示内容的尺寸（图片旋转后或视频帧尺寸）。
    natural: Option<(u32, u32)>,
    /// OCR 结果对应的原始图片尺寸，用于绘制识别框。
    source_size: Option<(u32, u32)>,
    /// 旋转角度（0/90/180/270）。
    rotation: u32,
    /// 已解码的静态图片（旋转后）。
    still: Option<Arc<RenderImage>>,
    video: Option<VideoPlayback>,
    video_generation: u64,
    zoom: f32,
    fit: bool,
    lines: Vec<RecognizedLine>,
    selected: Option<usize>,
    status: String,
    busy: bool,
    panel: PanelMode,
    context_menu: Option<ContextMenu>,
    settings: Settings,
    settings_tab: SettingsTab,
    update_state: UpdateState,
}

impl Viewer {
    fn new(window: &mut Window, cx: &mut Context<Self>, initial: Option<PathBuf>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);

        let settings = Settings::load();
        let engine = Arc::new(OcrEngine::new(settings.effective_model_dir()));
        let status = match engine.check_models() {
            Ok(()) => format!("模型就绪：{}（完全离线）", engine.model_set_name()),
            Err(error) => error,
        };

        let mut this = Self {
            focus,
            engine,
            history: HistoryStore::open(),
            path: None,
            natural: None,
            source_size: None,
            rotation: 0,
            still: None,
            video: None,
            video_generation: 0,
            zoom: 1.0,
            fit: true,
            lines: Vec::new(),
            selected: None,
            status,
            busy: false,
            panel: PanelMode::Results,
            context_menu: None,
            settings,
            settings_tab: SettingsTab::General,
            update_state: UpdateState::Idle,
        };
        if let Some(path) = initial {
            this.load_path(path, cx);
        }
        this
    }

    fn load_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        // 切换文件时清理上一次的解码状态与旋转角度。
        self.video_generation += 1;
        self.video = None;
        self.still = None;
        self.natural = None;
        self.source_size = None;
        self.rotation = 0;
        self.path = Some(path.clone());
        self.fit = true;
        self.lines.clear();
        self.selected = None;
        self.panel = PanelMode::Results;

        if media::is_video(&path) {
            self.status = format!("正在打开视频 {}…", path.display());
            cx.notify();
            let video_path = path.clone();
            let display_path = path.clone();
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_spawn(async move { media::start_video(&video_path) })
                    .await;
                let _ = this.update(cx, |view, cx| {
                    match result {
                        Ok(decoder) => {
                            let meta = decoder.meta.clone();
                            let size = meta
                                .as_ref()
                                .map(|meta| (meta.width, meta.height))
                                .unwrap_or((960, 540));
                            view.natural = Some(size);
                            view.source_size = Some(size);
                            view.video_generation += 1;
                            let generation = view.video_generation;
                            view.video = Some(VideoPlayback {
                                frames: decoder.frames,
                                raw: None,
                                rendered: None,
                                size,
                                playing: true,
                                generation,
                                meta,
                                started: Instant::now(),
                            });
                            let duration = view
                                .video
                                .as_ref()
                                .and_then(|video| video.meta.as_ref())
                                .and_then(|meta| meta.duration)
                                .map(|seconds| format!("，{seconds:.0} 秒"))
                                .unwrap_or_default();
                            view.status = format!(
                                "已打开视频 {}（{}×{}{}）",
                                display_path.display(), size.0, size.1, duration
                            );
                            view.run_video_loop(cx, generation);
                        }
                        Err(error) => view.status = error,
                    }
                    cx.notify();
                });
            })
            .detach();
            return;
        }

        match media::image_dimensions(&path) {
            Ok(dim) => {
                self.natural = Some(dim);
                self.source_size = Some(dim);
                self.status = format!("已打开 {}（{}×{}）", path.display(), dim.0, dim.1);
                let decode_path = path.clone();
                cx.spawn(async move |this, cx| {
                    let result = cx
                        .background_spawn(async move { media::load_image(&decode_path, 0) })
                        .await;
                    let _ = this.update(cx, |view, cx| {
                        match result {
                            Ok((image, size)) => {
                                view.still = Some(Arc::new(image));
                                view.natural = Some(size);
                            }
                            Err(error) => view.status = error,
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            Err(error) => {
                self.status = format!("无法读取文件 {}: {error}", path.display());
            }
        }
        cx.notify();
    }

    /// 后台定时取最新视频帧；`generation` 用于切换文件后让旧循环自动退出。
    fn run_video_loop(&mut self, cx: &mut Context<Self>, generation: u64) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(125))
                    .await;
                let mut alive = true;
                let _ = this.update(cx, |view, cx| {
                    let Some(video) = view.video.as_mut() else {
                        alive = false;
                        return;
                    };
                    if video.generation != generation {
                        alive = false;
                        return;
                    }
                    if !video.playing {
                        return;
                    }
                    let mut latest = None;
                    while let Ok(buffer) = video.frames.try_recv() {
                        latest = Some(buffer);
                    }
                    if let Some(buffer) = latest {
                        let rotated = media::rotate_image(buffer, view.rotation);
                        video.size = (rotated.width(), rotated.height());
                        video.rendered = Some(Arc::new(media::render_image(rotated.clone())));
                        video.raw = Some(rotated);
                        view.natural = Some(video.size);
                    }
                    cx.notify();
                });
                if !alive {
                    break;
                }
            }
        })
        .detach();
    }

    fn rotate(&mut self, delta: i32, cx: &mut Context<Self>) {
        self.rotation = (self.rotation as i32 + delta).rem_euclid(360) as u32;
        if self.video.is_some() {
            if let Some(video) = self.video.as_mut() {
                if let Some(raw) = video.raw.clone() {
                    let rotated = media::rotate_image(raw, self.rotation);
                    video.size = (rotated.width(), rotated.height());
                    video.rendered = Some(Arc::new(media::render_image(rotated)));
                    self.natural = Some(video.size);
                }
            }
            self.status = format!("视频画面已旋转 {}°", self.rotation);
        } else if let Some(path) = self.path.clone() {
            let rotation = self.rotation;
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_spawn(async move { media::load_image(&path, rotation) })
                    .await;
                let _ = this.update(cx, |view, cx| {
                    match result {
                        Ok((image, size)) => {
                            view.still = Some(Arc::new(image));
                            view.natural = Some(size);
                            view.status = format!("图片已旋转 {}°", view.rotation);
                        }
                        Err(error) => view.status = error,
                    }
                    cx.notify();
                });
            })
            .detach();
            return;
        }
        cx.notify();
    }

    fn toggle_playback(&mut self, cx: &mut Context<Self>) {
        if let Some(video) = self.video.as_mut() {
            video.playing = !video.playing;
            self.status = if video.playing {
                "继续播放".into()
            } else {
                "已暂停（ffmpeg 仍在缓冲，继续后画面会跟上）".into()
            };
        } else {
            self.status = "当前文件不是视频".into();
        }
        cx.notify();
    }

    fn open_external(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else {
            self.status = "请先打开一个文件".into();
            cx.notify();
            return;
        };
        match open_with_system(&path.to_string_lossy()) {
            Ok(()) => self.status = format!("已用系统默认程序打开: {}", path.display()),
            Err(error) => self.status = error,
        }
        cx.notify();
    }

    fn open_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(SharedString::from("选择图片或视频")),
        };
        let prompt = cx.prompt_for_paths(options);
        let entity = cx.entity();

        window
            .spawn(cx, async move |cx| {
                match prompt.await {
                    Ok(Ok(Some(mut paths))) => {
                        if let Some(path) = paths.pop() {
                            let _ = cx.update(|_, cx| {
                                entity.update(cx, |view, cx| view.load_path(path, cx));
                            });
                        }
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => {
                        let _ = cx.update(|_, cx| {
                            entity.update(cx, |view, cx| {
                                view.status = format!("文件对话框错误: {error}");
                                cx.notify();
                            });
                        });
                    }
                    Err(_) => {}
                }
            })
            .detach();
    }

    fn paste_image(&mut self, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else {
            self.status = "剪贴板为空或无法读取".into();
            cx.notify();
            return;
        };
        match image_from_clipboard(&item) {
            Ok(path) => self.load_path(path, cx),
            Err(error) => {
                self.status = error;
                cx.notify();
            }
        }
    }

    fn run_ocr(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else {
            self.status = "请先打开一张图片".into();
            cx.notify();
            return;
        };
        if self.video.is_some() {
            self.status = "视频文件暂不支持 OCR，请打开图片后识别".into();
            cx.notify();
            return;
        }
        if self.busy {
            return;
        }

        self.busy = true;
        self.lines.clear();
        self.selected = None;
        self.status = "正在离线识别…".into();
        cx.notify();

        let engine = self.engine.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { engine.recognize(&path) })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.busy = false;
                match result {
                    Ok(lines) => {
                        let count = lines.len();
                        view.lines = lines;
                        // 识别成功后自动写入历史（含图片副本）。
                        if let (Some(image), Some((width, height))) =
                            (view.path.clone(), view.natural)
                        {
                            match view.history.add(&image, width, height, &view.lines) {
                                Ok(_) => {
                                    view.status = format!("识别完成，共 {count} 行，已存入历史");
                                }
                                Err(error) => {
                                    view.status = format!("识别完成，共 {count} 行（历史保存失败: {error}）");
                                }
                            }
                        } else {
                            view.status = format!("识别完成，共 {count} 行");
                        }
                    }
                    Err(error) => view.status = error,
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn copy_text(&mut self, cx: &mut Context<Self>) {
        if self.lines.is_empty() {
            self.status = "没有可复制的识别结果".into();
        } else {
            let text = self
                .lines
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.status = format!("已复制 {} 行识别文本", self.lines.len());
        }
        cx.notify();
    }

    fn copy_line(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(line) = self.lines.get(index) {
            cx.write_to_clipboard(ClipboardItem::new_string(line.text.clone()));
            self.status = "已复制该行文本".into();
        }
        self.context_menu = None;
        cx.notify();
    }

    fn open_line_url(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(line) = self.lines.get(index) else {
            return;
        };
        let Some(url) = first_url(&line.text) else {
            self.status = "该行未检测到网址".into();
            self.context_menu = None;
            cx.notify();
            return;
        };
        match open_in_browser(&url) {
            Ok(()) => self.status = format!("已在浏览器中打开: {url}"),
            Err(error) => self.status = error,
        }
        self.context_menu = None;
        cx.notify();
    }

    fn zoom_by(&mut self, factor: f32, cx: &mut Context<Self>) {
        self.fit = false;
        self.zoom = (self.zoom * factor).clamp(0.05, 16.0);
        cx.notify();
    }

    fn load_history(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(entry) = self.history.entries().iter().find(|e| e.id == id).cloned() else {
            return;
        };
        let path = self.history.image_path(&entry);
        let time_text = entry.time_text();
        if let Ok(dim) = media::image_dimensions(&path) {
            self.video = None;
            self.video_generation += 1;
            self.rotation = 0;
            self.natural = Some(dim);
            self.source_size = Some(dim);
            self.path = Some(path.clone());
            self.lines = entry.lines;
            self.selected = None;
            self.fit = true;
            self.panel = PanelMode::Results;
            self.status = format!("已载入历史：{time_text}");
            let decode_path = path;
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_spawn(async move { media::load_image(&decode_path, 0) })
                    .await;
                let _ = this.update(cx, |view, cx| {
                    if let Ok((image, size)) = result {
                        view.still = Some(Arc::new(image));
                        view.natural = Some(size);
                        cx.notify();
                    }
                });
            })
            .detach();
        } else {
            self.status = "历史图片副本已损坏或丢失".into();
        }
        cx.notify();
    }

    fn remove_history(&mut self, id: &str, cx: &mut Context<Self>) {
        self.history.remove(id);
        self.status = "已删除该历史记录".into();
        cx.notify();
    }

    fn clear_history(&mut self, cx: &mut Context<Self>) {
        self.history.clear();
        self.status = "历史已清空".into();
        cx.notify();
    }

    fn select_model_dir(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(SharedString::from("选择包含 PP-OCRv5 模型的目录")),
        };
        let prompt = cx.prompt_for_paths(options);
        let entity = cx.entity();
        window
            .spawn(cx, async move |cx| {
                if let Ok(Ok(Some(mut paths))) = prompt.await {
                    if let Some(dir) = paths.pop() {
                        let _ = cx.update(|_, cx| {
                            entity.update(cx, |view, cx| view.apply_model_dir(dir, cx));
                        });
                    }
                }
            })
            .detach();
    }

    fn apply_model_dir(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        match self.settings.set_model_dir(dir.clone()) {
            Ok(()) => {
                self.engine = Arc::new(OcrEngine::new(dir));
                let status = match self.engine.check_models() {
                    Ok(()) => format!("模型目录已切换：{}（{}）", self.engine.model_dir().display(), self.engine.model_set_name()),
                    Err(error) => format!("模型目录已切换但不完整：{error}"),
                };
                self.status = status;
            }
            Err(error) => self.status = error,
        }
        cx.notify();
    }

    fn reset_model_dir(&mut self, cx: &mut Context<Self>) {
        match self.settings.clear_model_dir() {
            Ok(()) => {
                self.engine = Arc::new(OcrEngine::new(resolve_model_dir()));
                self.status = format!("已恢复自动探测模型目录：{}", self.engine.model_dir().display());
            }
            Err(error) => self.status = error,
        }
        cx.notify();
    }

    fn check_update(&mut self, cx: &mut Context<Self>) {
        self.update_state = UpdateState::Checking;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async { updater::check_latest() }).await;
            let _ = this.update(cx, |view, cx| {
                view.update_state = UpdateState::Done(result.map_err(|error| error));
                cx.notify();
            });
        })
        .detach();
    }

    fn open_link(&mut self, url: &str, cx: &mut Context<Self>) {
        match open_in_browser(url) {
            Ok(()) => self.status = format!("已在浏览器中打开: {url}"),
            Err(error) => self.status = error,
        }
        cx.notify();
    }

    fn install_association(&mut self, cx: &mut Context<Self>) {
        let executable = std::env::current_exe().unwrap_or_default();
        match assoc::install(&executable) {
            Ok(()) => {
                self.status = "已注册图片/视频打开方式；右键文件 → 打开方式 可找到 PicViewer"
                    .into();
            }
            Err(error) => self.status = format!("注册文件关联失败: {error}"),
        }
        cx.notify();
    }
}

fn tool_button(
    id: &'static str,
    label: impl Into<SharedString>,
    colors: &Colors,
    cx: &mut Context<Viewer>,
    handler: impl Fn(&mut Viewer, &mut Window, &mut Context<Viewer>) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .px_3()
        .py_1()
        .rounded_md()
        .bg(colors.selected)
        .text_color(colors.selected_text)
        .cursor_pointer()
        .hover(|style| style.opacity(0.85))
        .child(label.into())
        .on_click(cx.listener(move |view, _, window, cx| handler(view, window, cx)))
}

impl Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = Colors::for_appearance(window);
        let viewport = window.viewport_size();
        let available_width = px((viewport.width.as_f32() - PANEL_WIDTH - 48.0).max(160.0));
        let available_height = px((viewport.height.as_f32() - 150.0).max(160.0));

        let (natural_width, natural_height) = self.natural.unwrap_or((1, 1));
        let effective_zoom = if self.fit && self.natural.is_some() {
            (available_width.as_f32() / natural_width as f32)
                .min(available_height.as_f32() / natural_height as f32)
        } else {
            self.zoom
        };
        self.zoom = effective_zoom;

        let display_width = px(natural_width as f32 * effective_zoom);
        let display_height = px(natural_height as f32 * effective_zoom);
        let lines = self.lines.clone();
        let natural = self.natural;
        let source_size = self.source_size;
        let rotation = self.rotation;
        let selected = self.selected;

        // 右上角只保留设置按钮；QQ 群入口移到设置面板内。
        let top_right = div()
            .absolute()
            .right(px(12.0))
            .top(px(10.0))
            .child(tool_button("top-settings", "⚙ 设置", &colors, cx, |view, _, cx| {
                view.panel = match view.panel {
                    PanelMode::Settings => PanelMode::Results,
                    _ => PanelMode::Settings,
                };
                cx.notify();
            }));

        // 工具栏放到窗口下排（状态栏上方）。
        let playing = self.video.as_ref().is_some_and(|video| video.playing);
        let toolbar = div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .border_t_1()
            .border_color(colors.border)
            .child(tool_button("open", "打开 (Ctrl+O)", &colors, cx, |view, window, cx| {
                view.open_dialog(window, cx);
            }))
            .child(tool_button("paste", "粘贴", &colors, cx, |view, _, cx| {
                view.paste_image(cx);
            }))
            .child(tool_button("ocr", "OCR (Ctrl+R)", &colors, cx, |view, _, cx| {
                view.run_ocr(cx);
            }))
            .child(tool_button("copy", "复制", &colors, cx, |view, _, cx| {
                view.copy_text(cx);
            }))
            .child(tool_button("history", "历史 (Ctrl+H)", &colors, cx, |view, _, cx| {
                view.panel = match view.panel {
                    PanelMode::History => PanelMode::Results,
                    _ => PanelMode::History,
                };
                cx.notify();
            }))
            .child(tool_button("assoc", "打开方式关联", &colors, cx, |view, _, cx| {
                view.install_association(cx);
            }))
            .child(tool_button("rotate-left", "↺ 左转", &colors, cx, |view, _, cx| {
                view.rotate(-90, cx);
            }))
            .child(tool_button("rotate-right", "↻ 右转", &colors, cx, |view, _, cx| {
                view.rotate(90, cx);
            }))
            .child(tool_button("playback", if playing { "⏸ 暂停" } else { "▶ 播放" }, &colors, cx, |view, _, cx| {
                view.toggle_playback(cx);
            }))
            .child(tool_button("external", "系统播放器", &colors, cx, |view, _, cx| {
                view.open_external(cx);
            }))
            .child(tool_button("zoom-out", "−", &colors, cx, |view, _, cx| {
                view.zoom_by(1.0 / 1.25, cx);
            }))
            .child(tool_button("zoom-in", "+", &colors, cx, |view, _, cx| {
                view.zoom_by(1.25, cx);
            }))
            .child(tool_button("fit", "适应窗口", &colors, cx, |view, _, cx| {
                view.fit = true;
                cx.notify();
            }))
            .child(
                div()
                    .ml_auto()
                    .text_sm()
                    .text_color(colors.disabled)
                    .child(format!("缩放 {:.0}%", effective_zoom * 100.0)),
            );

        let image_content = if let Some(rendered) = self
            .video
            .as_ref()
            .and_then(|video| video.rendered.clone())
            .or_else(|| self.still.clone())
        {
            img(rendered).size_full().into_any_element()
        } else if self.path.is_some() {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(colors.disabled)
                .child(if self.video.is_some() {
                    "正在解码视频…"
                } else {
                    "正在解码图片…"
                })
                .into_any_element()
        } else {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(colors.disabled)
                .child("未打开图片 · 打开图片/视频 / 粘贴截图 / 传入命令行参数")
                .into_any_element()
        };

        let image_area = div()
            .id("image-scroll")
            .flex_1()
            .min_w_0()
            .overflow_scroll()
            .child(
                div()
                    .w(px(
                        display_width.as_f32().max(available_width.as_f32()),
                    ))
                    .h(px(
                        display_height.as_f32().max(available_height.as_f32()),
                    ))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .relative()
                            .w(display_width)
                            .h(display_height)
                            .bg(colors.container)
                            .child(image_content)
                            .child(
                                canvas(
                                    |_, _, _| {},
                                    move |bounds, _, window, _| {
                                        let (Some((width, height)), Some((source_width, source_height))) =
                                            (natural, source_size)
                                        else {
                                            return;
                                        };
                                        for (index, line) in lines.iter().enumerate() {
                                            let min_x = line
                                                .points
                                                .iter()
                                                .map(|point| point[0])
                                                .fold(f32::INFINITY, f32::min);
                                            let max_x = line
                                                .points
                                                .iter()
                                                .map(|point| point[0])
                                                .fold(f32::NEG_INFINITY, f32::max);
                                            let min_y = line
                                                .points
                                                .iter()
                                                .map(|point| point[1])
                                                .fold(f32::INFINITY, f32::min);
                                            let max_y = line
                                                .points
                                                .iter()
                                                .map(|point| point[1])
                                                .fold(f32::NEG_INFINITY, f32::max);
                                            // OCR 坐标基于原图；旋转后映射到当前显示坐标。
                                            let (min_x, min_y, max_x, max_y) = media::map_box(
                                                min_x,
                                                min_y,
                                                max_x,
                                                max_y,
                                                source_width,
                                                source_height,
                                                rotation,
                                            );

                                            let origin = point(
                                                bounds.origin.x
                                                    + px(
                                                        min_x / width as f32
                                                            * bounds.size.width.as_f32(),
                                                    ),
                                                bounds.origin.y
                                                    + px(
                                                        min_y / height as f32
                                                            * bounds.size.height.as_f32(),
                                                    ),
                                            );
                                            let box_size = size(
                                                px(
                                                    (max_x - min_x) / width as f32
                                                        * bounds.size.width.as_f32(),
                                                ),
                                                px(
                                                    (max_y - min_y) / height as f32
                                                        * bounds.size.height.as_f32(),
                                                ),
                                            );
                                            let color = if selected == Some(index) {
                                                rgba(0x22c55eff)
                                            } else {
                                                rgba(0xf97316dd)
                                            };
                                            window.paint_quad(
                                                PaintQuad::new(Bounds::new(origin, box_size))
                                                    .background(rgba(0x00000000))
                                                    .border_widths(px(1.5))
                                                    .border_color(color),
                                            );
                                        }
                                    },
                                )
                                .absolute()
                                .top(px(0.0))
                                .left(px(0.0))
                                .w(display_width)
                                .h(display_height),
                            ),
                    ),
            );

        let tabs = div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(colors.border)
            .child(
                div()
                    .id("tab-results")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(if self.panel == PanelMode::Results {
                        colors.selected
                    } else {
                        colors.container
                    })
                    .text_color(if self.panel == PanelMode::Results {
                        colors.selected_text
                    } else {
                        colors.text
                    })
                    .cursor_pointer()
                    .child(format!("识别结果 ({})", self.lines.len()))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.panel = PanelMode::Results;
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("tab-history")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(if self.panel == PanelMode::History {
                        colors.selected
                    } else {
                        colors.container
                    })
                    .text_color(if self.panel == PanelMode::History {
                        colors.selected_text
                    } else {
                        colors.text
                    })
                    .cursor_pointer()
                    .child(format!("历史 ({})", self.history.entries().len()))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.panel = PanelMode::History;
                        cx.notify();
                    })),
            );

        let panel_body = match self.panel {
            PanelMode::Results | PanelMode::Settings => {
                self.render_results(cx, &colors).into_any_element()
            }
            PanelMode::History => self.render_history(cx, &colors).into_any_element(),
        };

        let results_panel = div()
            .w(px(PANEL_WIDTH))
            .flex()
            .flex_col()
            .border_l_1()
            .border_color(colors.border)
            .bg(colors.container)
            .child(tabs)
            .child(panel_body);

        let context_menu_layer = self.render_context_menu(cx, &colors);
        let settings_layer = if self.panel == PanelMode::Settings {
            self.render_settings(cx, &colors).into_any_element()
        } else {
            div().id("settings-hidden").invisible().into_any_element()
        };

        let status_text = if let Some(video) = &self.video {
            format!(
                "{} · 已播放 {:.0}s",
                self.status,
                video.started.elapsed().as_secs_f64()
            )
        } else {
            self.status.clone()
        };
        let status_bar = div()
            .h(px(30.0))
            .flex()
            .items_center()
            .px_3()
            .text_sm()
            .text_color(colors.disabled)
            .border_t_1()
            .border_color(colors.border)
            .child(status_text)
            .child(
                div()
                    .ml_auto()
                    .child(format!("模型目录: {}", self.engine.model_dir().display())),
            );

        div()
            .size_full()
            .flex()
            .flex_col()
            .relative()
            .bg(colors.background)
            .text_color(colors.text)
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, _, _, cx| {
                    if view.context_menu.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .on_action(cx.listener(|view, _: &OpenImage, window, cx| {
                view.open_dialog(window, cx);
            }))
            .on_action(cx.listener(|view, _: &PasteImage, _, cx| view.paste_image(cx)))
            .on_action(cx.listener(|view, _: &RunOcr, _, cx| view.run_ocr(cx)))
            .on_action(cx.listener(|view, _: &CopyText, _, cx| view.copy_text(cx)))
            .on_action(cx.listener(|view, _: &ToggleHistory, _, cx| {
                view.panel = match view.panel {
                    PanelMode::History => PanelMode::Results,
                    _ => PanelMode::History,
                };
                cx.notify();
            }))
            .on_action(cx.listener(|view, _: &OpenSettings, _, cx| {
                view.panel = match view.panel {
                    PanelMode::Settings => PanelMode::Results,
                    _ => PanelMode::Settings,
                };
                cx.notify();
            }))
            .on_action(cx.listener(|view, _: &ZoomIn, _, cx| view.zoom_by(1.25, cx)))
            .on_action(cx.listener(|view, _: &ZoomOut, _, cx| view.zoom_by(1.0 / 1.25, cx)))
            .on_action(cx.listener(|view, _: &FitImage, _, cx| {
                view.fit = true;
                cx.notify();
            }))
            .on_action(cx.listener(|view, _: &RotateLeft, _, cx| view.rotate(-90, cx)))
            .on_action(cx.listener(|view, _: &RotateRight, _, cx| view.rotate(90, cx)))
            .on_action(cx.listener(|view, _: &TogglePlayback, _, cx| view.toggle_playback(cx)))
            .on_action(cx.listener(|view, _: &OpenExternal, _, cx| view.open_external(cx)))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(image_area)
                    .child(results_panel),
            )
            .child(toolbar)
            .child(status_bar)
            .child(top_right)
            .child(context_menu_layer)
            .child(settings_layer)
    }
}

impl Viewer {
    fn render_results(&self, cx: &mut Context<Self>, colors: &Colors) -> Stateful<Div> {
        let rows = self
            .lines
            .iter()
            .enumerate()
            .map(|(index, line)| {
                let is_selected = self.selected == Some(index);
                let has_url = first_url(&line.text).is_some();
                div()
                    .id(("ocr-line", index))
                    .p_2()
                    .rounded_md()
                    .bg(if is_selected {
                        colors.selected
                    } else {
                        colors.container
                    })
                    .text_color(if is_selected {
                        colors.selected_text
                    } else {
                        colors.text
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(move |view, event: &gpui::ClickEvent, _, cx| {
                        view.selected = Some(index);
                        // 双击结果行：弹出与右键相同的操作菜单，便于快速复制/打开链接。
                        if event.click_count() >= 2 {
                            view.context_menu = Some(ContextMenu {
                                index: Some(index),
                                origin: event.position(),
                            });
                        } else {
                            view.context_menu = None;
                        }
                        cx.notify();
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |view, event: &gpui::MouseDownEvent, _, cx| {
                            view.selected = Some(index);
                            view.context_menu = Some(ContextMenu {
                                index: Some(index),
                                origin: event.position,
                            });
                            // 阻止冒泡到背景的"点击关闭菜单"监听器。
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .min_w_0()
                                    .flex_1()
                                    .child(line.text.clone()),
                            )
                            .child(
                                div()
                                    .id(("copy-line", index))
                                    .px_2()
                                    .py_1()
                                    .rounded_sm()
                                    .bg(colors.selected)
                                    .text_color(colors.selected_text)
                                    .text_xs()
                                    .cursor_pointer()
                                    .hover(|style| style.opacity(0.8))
                                    .child("复制")
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.copy_line(index, cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .mt_1()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .text_color(colors.disabled)
                            .child(format!("置信度 {:.1}%", line.score * 100.0))
                            .when(has_url, |row| {
                                row.child(
                                    div()
                                        .id(("open-url", index))
                                        .text_xs()
                                        .text_color(rgba(0x38bdf8ff))
                                        .cursor_pointer()
                                        .child("🌐 浏览器打开")
                                        .on_click(cx.listener(move |view, _, _, cx| {
                                            view.open_line_url(index, cx);
                                        })),
                                )
                            }),
                    )
            })
            .collect::<Vec<_>>();

        let copy_all_button = div()
            .id("copy-all-results")
            .mb_2()
            .px_3()
            .py_1()
            .rounded_md()
            .bg(colors.selected)
            .text_color(colors.selected_text)
            .text_sm()
            .cursor_pointer()
            .hover(|style| style.opacity(0.85))
            .child(format!("复制全部 ({} 行)", self.lines.len()))
            .on_click(cx.listener(|view, _, _, cx| view.copy_text(cx)));

        div()
            .id("result-scroll")
            .flex_1()
            .overflow_y_scroll()
            .p_2()
            .flex()
            .flex_col()
            .gap_1()
            .child(copy_all_button)
            .children(rows)
            .when(self.lines.is_empty(), |column| {
                column
                    .p_4()
                    .text_sm()
                    .text_color(colors.disabled)
                    .child(if self.busy {
                        "识别中…"
                    } else {
                        "打开图片后点击「开始 OCR」"
                    })
            })
    }

    /// 右键浮层菜单：复制该行 / 复制全部 / 用浏览器打开网址。
    fn render_context_menu(&self, cx: &mut Context<Self>, colors: &Colors) -> Stateful<Div> {
        let mut menu = div()
            .id("context-menu")
            .absolute()
            .w(px(180.0))
            .p_1()
            .rounded_md()
            .border_1()
            .border_color(colors.border)
            .bg(colors.container)
            .shadow_lg()
            .flex()
            .flex_col()
            .gap_1()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.stop_propagation()),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|_, _, _, cx| cx.stop_propagation()),
            );

        if let Some(ref menu_state) = self.context_menu {
            let x = menu_state.origin.x;
            let y = menu_state.origin.y;
            menu = menu.left(x).top(y);

            let menu_item = |id: (&'static str, usize), label: String, color: gpui::Rgba| {
                div()
                    .id(id)
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .text_sm()
                    .text_color(color)
                    .cursor_pointer()
                    .hover(|style| style.bg(colors.selected))
                    .child(label)
            };

            if let Some(index) = menu_state.index {
                menu = menu.child(
                    menu_item(("menu-copy-line", index), "复制此行".into(), colors.text)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.copy_line(index, cx);
                        })),
                );
            }
            menu = menu.child(
                menu_item(("menu-copy-all", 0), "复制全部文本".into(), colors.text).on_click(
                    cx.listener(|view, _, _, cx| {
                        view.context_menu = None;
                        view.copy_text(cx);
                    }),
                ),
            );

            let has_url = menu_state
                .index
                .and_then(|index| self.lines.get(index))
                .and_then(|line| first_url(&line.text))
                .is_some();
            if let (Some(index), true) = (menu_state.index, has_url) {
                menu = menu.child(
                    menu_item(
                        ("menu-open-url", index),
                        "🌐 在浏览器打开".into(),
                        rgba(0x38bdf8ff),
                    )
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.open_line_url(index, cx);
                    })),
                );
            }
        } else {
            // 无菜单时放到屏幕外且不参与命中测试。
            menu = menu.left(px(-10000.0)).top(px(-10000.0)).invisible();
        }
        menu
    }

    /// 设置浮层：模型目录、GitHub Release 版本管控、QQ 群入口。
    fn render_settings(&self, cx: &mut Context<Self>, colors: &Colors) -> Stateful<Div> {
        let mut panel = div()
            .id("settings-panel")
            .absolute()
            .right(px(12.0))
            .top(px(56.0))
            .w(px(420.0))
            .max_h(px(560.0))
            .overflow_y_scroll()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(colors.border)
            .bg(colors.background)
            .shadow_lg()
            .flex()
            .flex_col()
            .gap_2()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.stop_propagation()),
            );

        let tab = |id: &'static str, label: &'static str, active: bool, cx: &mut Context<Self>| {
            div()
                .id(id)
                .px_3()
                .py_1()
                .rounded_md()
                .bg(if active { colors.selected } else { colors.container })
                .text_color(if active { colors.selected_text } else { colors.text })
                .cursor_pointer()
                .child(label)
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.settings_tab = if id == "settings-tab-update" {
                        SettingsTab::Update
                    } else {
                        SettingsTab::General
                    };
                    cx.notify();
                }))
        };

        panel = panel.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(tab("settings-tab-general", "常规", self.settings_tab == SettingsTab::General, cx))
                .child(tab("settings-tab-update", "更新", self.settings_tab == SettingsTab::Update, cx))
                .child(
                    div()
                        .id("settings-close")
                        .ml_auto()
                        .px_2()
                        .text_color(colors.disabled)
                        .cursor_pointer()
                        .child("✕ 关闭")
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.panel = PanelMode::Results;
                            cx.notify();
                        })),
                ),
        );

        match self.settings_tab {
            SettingsTab::General => {
                let ready = model_dir_ready(self.engine.model_dir());
                panel = panel
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child("模型目录"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(if ready { rgba(0x22c55eff) } else { rgba(0xef4444ff) })
                            .child(format!(
                                "{}（{}）",
                                self.engine.model_dir().display(),
                                if ready { "模型完整" } else { "缺少模型文件" }
                            )),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.disabled)
                            .child(format!("设置文件: {}", Settings::path().display())),
                    )
                    .child(
                        div()
                            .id("settings-model-dir")
                            .mt_1()
                            .px_3()
                            .py_1()
                            .rounded_md()
                            .bg(colors.selected)
                            .text_color(colors.selected_text)
                            .text_sm()
                            .cursor_pointer()
                            .child("选择模型目录（含 4 个模型文件）")
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.select_model_dir(window, cx);
                            })),
                    )
                    .child(
                        div()
                            .id("settings-model-reset")
                            .px_3()
                            .py_1()
                            .rounded_md()
                            .bg(colors.container)
                            .text_sm()
                            .cursor_pointer()
                            .child("恢复自动探测（exe 同级 models → 用户目录）")
                            .on_click(cx.listener(|view, _, _, cx| view.reset_model_dir(cx))),
                    )
                    .child(div().h(px(1.0)).bg(colors.border))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child("交流与支持"),
                    )
                    .child(
                        div()
                            .id("settings-qq-group")
                            .px_3()
                            .py_1()
                            .rounded_md()
                            .bg(colors.selected)
                            .text_color(colors.selected_text)
                            .text_sm()
                            .cursor_pointer()
                            .child("加入 PicViewer 交流群（QQ）")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.open_link(QQ_GROUP_URL, cx);
                            })),
                    );
            }
            SettingsTab::Update => {
                panel = panel
                    .child(
                        div()
                            .text_sm()
                            .child(format!("当前版本: v{}", updater::CURRENT_VERSION)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.disabled)
                            .child(format!("仓库: {}", updater::REPO_SLUG)),
                    )
                    .child(
                        div()
                            .id("settings-check-update")
                            .mt_1()
                            .px_3()
                            .py_1()
                            .rounded_md()
                            .bg(colors.selected)
                            .text_color(colors.selected_text)
                            .text_sm()
                            .cursor_pointer()
                            .child("检查 GitHub Release 更新")
                            .on_click(cx.listener(|view, _, _, cx| view.check_update(cx))),
                    );

                match &self.update_state {
                    UpdateState::Idle => {
                        panel = panel.child(
                            div()
                                .text_xs()
                                .text_color(colors.disabled)
                                .child("点击上方按钮检查最新版本（仅检查时联网）"),
                        );
                    }
                    UpdateState::Checking => {
                        panel = panel.child(
                            div()
                                .text_xs()
                                .text_color(colors.disabled)
                                .child("正在检查更新…"),
                        );
                    }
                    UpdateState::Done(Ok(release)) => {
                        let newer = release.is_newer();
                        panel = panel
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(if newer { rgba(0x22c55eff) } else { colors.text })
                                    .child(format!(
                                        "{} v{}{}",
                                        if newer { "发现新版本:" } else { "已是最新版本:" },
                                        release.version(),
                                        release.name.as_deref().unwrap_or("")
                                    )),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(colors.disabled)
                                    .child(format!("发布于: {}", release.published_at.as_deref().unwrap_or("未知"))),
                            );
                        if let Some(asset) = release.preferred_asset() {
                            let url = asset.browser_download_url.clone();
                            panel = panel.child(
                                div()
                                    .id("settings-download-update")
                                    .px_3()
                                    .py_1()
                                    .rounded_md()
                                    .bg(colors.selected)
                                    .text_color(colors.selected_text)
                                    .text_sm()
                                    .cursor_pointer()
                                    .child(format!("下载安装包: {}", asset.name))
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.open_link(&url, cx);
                                    })),
                            );
                        }
                        let page = release.html_url.clone();
                        panel = panel.child(
                            div()
                                .id("settings-release-page")
                                .px_3()
                                .py_1()
                                .text_sm()
                                .text_color(rgba(0x38bdf8ff))
                                .cursor_pointer()
                                .child("查看发布说明")
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.open_link(&page, cx);
                                })),
                        );
                    }
                    UpdateState::Done(Err(error)) => {
                        panel = panel.child(
                            div()
                                .text_xs()
                                .text_color(rgba(0xef4444ff))
                                .child(error.clone()),
                        );
                    }
                }
            }
        }
        panel
    }

    fn render_history(&self, cx: &mut Context<Self>, colors: &Colors) -> Div {
        let entries: Vec<HistoryEntry> = self.history.entries().to_vec();
        let rows = entries
            .iter()
            .enumerate()
            .map(|(index, entry)| {
                let load_id = entry.id.clone();
                let remove_id = entry.id.clone();
                div()
                    .id(("history-entry", index))
                    .p_2()
                    .rounded_md()
                    .bg(colors.container)
                    .border_b_1()
                    .border_color(colors.border)
                    .child(
                        div()
                            .id(("history-open", index))
                            .cursor_pointer()
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.load_history(&load_id, cx);
                            }))
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .child(entry.time_text()),
                            )
                            .child(
                                div()
                                    .mt_1()
                                    .text_xs()
                                    .text_color(colors.disabled)
                                    .child(format!(
                                        "{} · {}×{} · {} 行",
                                        entry.source,
                                        entry.width,
                                        entry.height,
                                        entry.lines.len()
                                    )),
                            )
                            .child(
                                div()
                                    .mt_1()
                                    .text_sm()
                                    .text_color(colors.text)
                                    .child(entry.summary()),
                            ),
                    )
                    .child(
                        div()
                            .id(("history-delete", index))
                            .mt_1()
                            .text_xs()
                            .text_color(rgba(0xef4444ff))
                            .cursor_pointer()
                            .child("删除此记录")
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.remove_history(&remove_id, cx);
                            })),
                    )
            })
            .collect::<Vec<_>>();

        div()
            .flex_1()
            .flex()
            .flex_col()
            .min_h_0()
            .child(
                div()
                    .id("history-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .p_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(rows)
                    .when(entries.is_empty(), |column| {
                        column
                            .p_4()
                            .text_sm()
                            .text_color(colors.disabled)
                            .child("暂无历史。每次成功识别后会自动保存。")
                    }),
            )
            .when(!entries.is_empty(), |column| {
                column.child(
                    div()
                        .p_2()
                        .border_t_1()
                        .border_color(colors.border)
                        .child(
                            div()
                                .id("history-clear")
                                .px_3()
                                .py_1()
                                .rounded_md()
                                .bg(colors.container)
                                .text_color(rgba(0xef4444ff))
                                .cursor_pointer()
                                .child("清空全部历史")
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.clear_history(cx);
                                })),
                        ),
                )
            })
    }
}

fn run(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("secondary-o", OpenImage, Some(CONTEXT)),
        KeyBinding::new("secondary-v", PasteImage, Some(CONTEXT)),
        KeyBinding::new("secondary-r", RunOcr, Some(CONTEXT)),
        KeyBinding::new("secondary-c", CopyText, Some(CONTEXT)),
        KeyBinding::new("secondary-h", ToggleHistory, Some(CONTEXT)),
        KeyBinding::new("secondary-comma", OpenSettings, Some(CONTEXT)),
        KeyBinding::new("plus", ZoomIn, Some(CONTEXT)),
        KeyBinding::new("minus", ZoomOut, Some(CONTEXT)),
        KeyBinding::new("0", FitImage, Some(CONTEXT)),
        KeyBinding::new("secondary-left", RotateLeft, Some(CONTEXT)),
        KeyBinding::new("secondary-right", RotateRight, Some(CONTEXT)),
        KeyBinding::new("space", TogglePlayback, Some(CONTEXT)),
        KeyBinding::new("secondary-e", OpenExternal, Some(CONTEXT)),
    ]);

    let initial = std::env::args().nth(1).map(PathBuf::from);
    let bounds = Bounds::centered(None, size(px(1200.0), px(800.0)), cx);
    cx.open_window(
        WindowOptions::default()
            .titlebar(
                TitlebarOptions::default().title(SharedString::from("Pic OCR Viewer · 离线 OCR")),
            )
            .window_bounds(WindowBounds::Windowed(bounds))
            .window_min_size(Some(size(px(900.0), px(600.0)))),
        move |window, cx| cx.new(|cx| Viewer::new(window, cx, initial.clone())),
    )
    .unwrap();
    cx.activate(true);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--install-assoc") => {
            let executable = std::env::current_exe().unwrap_or_default();
            match assoc::install(&executable) {
                Ok(()) => println!("已注册图片打开方式，请在系统设置中设为默认。"),
                Err(error) => {
                    eprintln!("{error}");
                    std::process::exit(1);
                }
            }
            return;
        }
        Some("--uninstall-assoc") => {
            match assoc::uninstall() {
                Ok(()) => println!("已注销图片打开方式。"),
                Err(error) => {
                    eprintln!("{error}");
                    std::process::exit(1);
                }
            }
            return;
        }
        _ => {}
    }
    if args.first().is_some_and(|arg| arg == "--ocr") {
        let Some(path) = args.get(1) else {
            eprintln!("用法: pic-ocr-viewer --ocr <图片路径>");
            std::process::exit(2);
        };
        let engine = OcrEngine::new(resolve_model_dir());
        match engine.recognize(&PathBuf::from(path)) {
            Ok(lines) => {
                for line in lines {
                    println!("{}\t{:.3}", line.text, line.score);
                }
            }
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(1);
            }
        }
        return;
    }

    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(run);
}
