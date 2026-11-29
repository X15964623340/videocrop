//! 桌面界面：左侧文件队列，中间预览 + 框选，底部输出设置。

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use eframe::egui;
use egui::{pos2, vec2, Color32, Rect, Sense, Stroke, TextureHandle, Vec2};

use crate::batch::{self, BatchConfig, Job, JobStatus};
use crate::config::Settings;
use crate::crop::{AspectPreset, NormRect};
use crate::ffmpeg::{self, AudioMode, EncodeOpts, CONTAINERS, PRESETS};
use crate::{APP_TITLE, VERSION};

const ACCENT: Color32 = Color32::from_rgb(255, 186, 66);
const OK_GREEN: Color32 = Color32::from_rgb(92, 200, 128);
const ERR_RED: Color32 = Color32::from_rgb(235, 105, 105);
const DIM: Color32 = Color32::from_rgb(150, 150, 156);

struct Preview {
    tex: TextureHandle,
    src_w: u32,
    src_h: u32,
}

enum PreviewMsg {
    Ready {
        idx: usize,
        src_w: u32,
        src_h: u32,
        img_w: u32,
        img_h: u32,
        rgba: Vec<u8>,
    },
    Failed {
        idx: usize,
        err: String,
    },
}

enum RunMsg {
    Update {
        idx: usize,
        status: JobStatus,
        progress: f32,
        error: Option<String>,
        output: Option<PathBuf>,
    },
    Finished {
        ok: usize,
        failed: usize,
        skipped: usize,
        canceled: bool,
    },
}

pub struct CropApp {
    settings: Settings,
    jobs: Vec<Job>,
    selected: usize,

    preview: Option<Preview>,
    preview_loading: bool,
    preview_idx: Option<usize>,
    preview_tx: Sender<PreviewMsg>,
    preview_rx: Receiver<PreviewMsg>,

    drag_anchor: Option<(f32, f32)>,

    running: bool,
    cancel: Arc<AtomicBool>,
    run_tx: Sender<RunMsg>,
    run_rx: Receiver<RunMsg>,

    ffmpeg_ok: Option<String>,
    ffmpeg_err: Option<String>,
    status_msg: String,
}

impl CropApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        crate::fonts::install(&cc.egui_ctx);

        let mut style = (*cc.egui_ctx.style()).clone();
        style.spacing.item_spacing = vec2(8.0, 6.0);
        style.spacing.button_padding = vec2(10.0, 5.0);
        cc.egui_ctx.set_style(style);

        let (preview_tx, preview_rx) = channel();
        let (run_tx, run_rx) = channel();

        let (ffmpeg_ok, ffmpeg_err) = match ffmpeg::check() {
            Ok(v) => (Some(v), None),
            Err(e) => (None, Some(e.to_string())),
        };

        Self {
            settings: Settings::load(),
            jobs: Vec::new(),
            selected: 0,
            preview: None,
            preview_loading: false,
            preview_idx: None,
            preview_tx,
            preview_rx,
            drag_anchor: None,
            running: false,
            cancel: Arc::new(AtomicBool::new(false)),
            run_tx,
            run_rx,
            ffmpeg_ok,
            ffmpeg_err,
            status_msg: String::new(),
        }
    }

    fn add_paths(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>) {
        let files = batch::expand_paths(&paths, self.settings.recursive);
        if files.is_empty() {
            self.status_msg = "没有找到可处理的视频文件".into();
            return;
        }
        let before = self.jobs.len();
        for f in files {
            if !self.jobs.iter().any(|j| j.input == f) {
                self.jobs.push(Job::new(f));
            }
        }
        let added = self.jobs.len() - before;
        self.status_msg = format!("已添加 {} 个视频，共 {} 个", added, self.jobs.len());
        if self.selected >= self.jobs.len() {
            self.selected = 0;
        }
        if added > 0 || self.preview.is_none() {
            self.request_preview(ctx);
        }
    }

    fn request_preview(&mut self, ctx: &egui::Context) {
        let Some(job) = self.jobs.get(self.selected) else {
            return;
        };
        let idx = self.selected;
        let path = job.input.clone();
        let tx = self.preview_tx.clone();
        let ctx2 = ctx.clone();
        self.preview_loading = true;
        self.preview_idx = Some(idx);

        std::thread::spawn(move || {
            let res = ffmpeg::probe(&path).and_then(|info| {
                let at = if info.duration > 2.0 {
                    1.0
                } else {
                    (info.duration * 0.3).max(0.0)
                };
                let tmp = std::env::temp_dir().join(format!(
                    "videocrop_preview_{}_{}.png",
                    std::process::id(),
                    idx
                ));
                ffmpeg::extract_frame(&path, at, &tmp, 1100)?;
                let bytes = std::fs::read(&tmp)?;
                std::fs::remove_file(&tmp).ok();
                let img = image::load_from_memory(&bytes)?.to_rgba8();
                let (img_w, img_h) = img.dimensions();
                Ok((info.width, info.height, img_w, img_h, img.into_raw()))
            });

            let msg = match res {
                Ok((src_w, src_h, img_w, img_h, rgba)) => PreviewMsg::Ready {
                    idx,
                    src_w,
                    src_h,
                    img_w,
                    img_h,
                    rgba,
                },
                Err(e) => PreviewMsg::Failed {
                    idx,
                    err: e.to_string(),
                },
            };
            let _ = tx.send(msg);
            ctx2.request_repaint();
        });
    }

    fn poll_preview(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.preview_rx.try_recv() {
            match msg {
                PreviewMsg::Ready {
                    idx,
                    src_w,
                    src_h,
                    img_w,
                    img_h,
                    rgba,
                } => {
                    self.preview_loading = false;
                    if Some(idx) != Some(self.selected) {
                        // 用户已经切走了，丢弃过期结果
                        continue;
                    }
                    let image = egui::ColorImage::from_rgba_unmultiplied(
                        [img_w as usize, img_h as usize],
                        &rgba,
                    );
                    let tex = ctx.load_texture(
                        format!("preview_{}", idx),
                        image,
                        egui::TextureOptions::LINEAR,
                    );
                    self.preview = Some(Preview {
                        tex,
                        src_w,
                        src_h,
                    });
                    if self.jobs.get(idx).map(|j| j.info.is_none()).unwrap_or(false) {
                        self.jobs[idx].info = Some(ffmpeg::VideoInfo {
                            width: src_w,
                            height: src_h,
                            duration: 0.0,
                            has_audio: true,
                            vcodec: String::new(),
                        });
                    }
                }
                PreviewMsg::Failed { idx, err } => {
                    self.preview_loading = false;
                    if self.jobs.get_mut(idx).is_some() {
                        self.jobs[idx].status = JobStatus::Failed;
                        self.jobs[idx].error = Some(err.clone());
                    }
                    self.status_msg = format!("预览失败：{}", err);
                }
            }
        }
    }

    fn poll_run(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.run_rx.try_recv() {
            match msg {
                RunMsg::Update {
                    idx,
                    status,
                    progress,
                    error,
                    output,
                } => {
                    if let Some(job) = self.jobs.get_mut(idx) {
                        job.status = status;
                        job.progress = progress;
                        job.error = error;
                        if output.is_some() {
                            job.output = output;
                        }
                    }
                }
                RunMsg::Finished {
                    ok,
                    failed,
                    skipped,
                    canceled,
                } => {
                    self.running = false;
                    self.status_msg = if canceled {
                        format!("已取消：完成 {}，跳过 {}，失败 {}", ok, skipped, failed)
                    } else {
                        format!("处理完成：成功 {}，跳过 {}，失败 {}", ok, skipped, failed)
                    };
                }
            }
        }
        if self.running {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
    }

    fn start_batch(&mut self, ctx: &egui::Context) {
        if self.jobs.is_empty() {
            self.status_msg = "先添加视频文件".into();
            return;
        }
        if self.ffmpeg_ok.is_none() {
            self.status_msg = "未找到 ffmpeg，无法开始".into();
            return;
        }

        for job in &mut self.jobs {
            job.reset();
        }
        self.cancel.store(false, Ordering::Relaxed);
        self.running = true;
        self.status_msg.clear();

        let jobs_snapshot = self.jobs.clone();
        let opts = EncodeOpts {
            crf: self.settings.crf,
            preset: self.settings.preset.clone(),
            audio: self.settings.audio,
            ext: self.settings.ext.clone(),
        };
        let rect = self.settings.crop;
        let out_dir = self.settings.out_dir.clone();
        let suffix = self.settings.suffix.clone();
        let overwrite = self.settings.overwrite;
        let cancel = Arc::clone(&self.cancel);
        let tx = self.run_tx.clone();
        let ctx2 = ctx.clone();

        std::thread::spawn(move || {
            let mut jobs = jobs_snapshot;
            let cfg = BatchConfig {
                rect,
                opts,
                out_dir: out_dir.as_deref(),
                suffix: &suffix,
                overwrite,
            };
            let tx_update = tx.clone();
            let tx_progress = tx.clone();
            let ctx_u = ctx2.clone();
            let _ = batch::run_batch(
                &mut jobs,
                &cfg,
                &cancel,
                |idx, job| {
                    let _ = tx_update.send(RunMsg::Update {
                        idx,
                        status: job.status,
                        progress: job.progress,
                        error: job.error.clone(),
                        output: job.output.clone(),
                    });
                    ctx_u.request_repaint();
                },
                |idx, p| {
                    let _ = tx_progress.send(RunMsg::Update {
                        idx,
                        status: JobStatus::Running,
                        progress: p,
                        error: None,
                        output: None,
                    });
                    ctx_u.request_repaint();
                },
            );

            let ok = jobs.iter().filter(|j| j.status == JobStatus::Done).count();
            let failed = jobs.iter().filter(|j| j.status == JobStatus::Failed).count();
            let skipped = jobs.iter().filter(|j| j.status == JobStatus::Skipped).count();
            let canceled = jobs.iter().any(|j| j.status == JobStatus::Canceled);
            let _ = tx.send(RunMsg::Finished {
                ok,
                failed,
                skipped,
                canceled,
            });
            ctx2.request_repaint();
        });
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading(APP_TITLE);
            ui.label(egui::RichText::new(format!("v{}", VERSION)).color(DIM).size(12.0));
            ui.add_space(6.0);

            match (&self.ffmpeg_ok, &self.ffmpeg_err) {
                (Some(_), _) => {
                    ui.label(egui::RichText::new("● ffmpeg 就绪").color(OK_GREEN).size(12.0));
                }
                (None, Some(e)) => {
                    ui.label(egui::RichText::new("● 未找到 ffmpeg").color(ERR_RED).size(12.0))
                        .on_hover_text(e);
                }
                _ => {}
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("清空").clicked() && !self.running {
                    self.jobs.clear();
                    self.preview = None;
                    self.selected = 0;
                    self.status_msg.clear();
                }
                if ui.button("添加文件夹…").clicked() && !self.running {
                    if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                        let ctx = ui.ctx().clone();
                        self.add_paths(&ctx, vec![dir]);
                    }
                }
                if ui.button("添加视频…").clicked() && !self.running {
                    let files = rfd::FileDialog::new()
                        .add_filter("视频", &batch::VIDEO_EXTS)
                        .pick_files();
                    if let Some(files) = files {
                        let ctx = ui.ctx().clone();
                        self.add_paths(&ctx, files);
                    }
                }
            });
        });
        ui.add_space(2.0);
    }

    fn file_list(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(format!("队列（{}）", self.jobs.len()))
                    .strong()
                    .size(13.0),
            );
            ui.label(egui::RichText::new("拖入文件/文件夹即可添加").color(DIM).size(11.0));
        });
        ui.separator();

        let mut clicked: Option<usize> = None;

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.jobs.is_empty() {
                    ui.add_space(24.0);
                    ui.vertical_centered(|ui| {
                        ui.label(egui::RichText::new("还没有视频").color(DIM));
                        ui.label(
                            egui::RichText::new("把视频拖到这个窗口里").color(DIM).size(11.0),
                        );
                    });
                    return;
                }

                for i in 0..self.jobs.len() {
                    let (name, status, progress, error) = {
                        let job = &self.jobs[i];
                        (
                            job.file_name(),
                            job.status,
                            job.progress,
                            job.error.clone(),
                        )
                    };

                    let color = match status {
                        JobStatus::Done => OK_GREEN,
                        JobStatus::Failed => ERR_RED,
                        JobStatus::Running => ACCENT,
                        JobStatus::Skipped => DIM,
                        _ => DIM,
                    };

                    let resp = ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("●").color(color).size(10.0));
                        let r = ui.selectable_label(
                            i == self.selected,
                            egui::RichText::new(name).size(12.5),
                        );
                        if status != JobStatus::Pending {
                            ui.label(
                                egui::RichText::new(status.label()).color(color).size(10.5),
                            );
                        }
                        r
                    });

                    if let Some(err) = error {
                        resp.response.on_hover_text(err);
                    }

                    if status == JobStatus::Running {
                        ui.add(
                            egui::ProgressBar::new(progress)
                                .desired_width(ui.available_width())
                                .desired_height(4.0),
                        );
                    }

                    if resp.inner.clicked() {
                        clicked = Some(i);
                    }
                }
            });

        if let Some(i) = clicked {
            if i != self.selected {
                self.selected = i;
                self.preview = None;
                self.request_preview(ctx);
            }
        }
    }

    fn preview_area(&mut self, ui: &mut egui::Ui) {
        let Some(prev) = &self.preview else {
            ui.vertical_centered(|ui| {
                ui.add_space(80.0);
                if self.preview_loading {
                    ui.spinner();
                    ui.label(egui::RichText::new("正在读取视频…").color(DIM));
                } else {
                    ui.label(
                        egui::RichText::new("选中左侧视频后，在这里拖拽框出裁剪区域")
                            .color(DIM),
                    );
                    ui.label(
                        egui::RichText::new("裁剪框会按比例套用到队列里的所有视频")
                            .color(DIM)
                            .size(11.0),
                    );
                }
            });
            return;
        };

        let src_w = prev.src_w;
        let src_h = prev.src_h;
        let tex_id = prev.tex.id();
        let tex_size = prev.tex.size_vec2();

        let avail = ui.available_size();
        let avail = vec2(avail.x.max(80.0), (avail.y - 108.0).max(80.0));
        let (outer, resp) = ui.allocate_exact_size(avail, Sense::click_and_drag());

        let scale = ((outer.width() - 12.0) / tex_size.x)
            .min((outer.height() - 12.0) / tex_size.y)
            .max(0.01);
        let display = tex_size * scale;
        let img_rect = Rect::from_center_size(outer.center(), display);

        let painter = ui.painter();
        painter.image(
            tex_id,
            img_rect,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );

        // ---- 框选交互 ----
        let to_norm = |p: egui::Pos2| -> (f32, f32) {
            (
                ((p.x - img_rect.min.x) / img_rect.width()).clamp(0.0, 1.0),
                ((p.y - img_rect.min.y) / img_rect.height()).clamp(0.0, 1.0),
            )
        };

        if resp.drag_started() {
            if let Some(p) = resp.interact_pointer_pos() {
                self.drag_anchor = Some(to_norm(p));
            }
        }
        if resp.dragged() {
            if let (Some(a), Some(p)) = (self.drag_anchor, resp.interact_pointer_pos()) {
                let (bx, by) = to_norm(p);
                let mut r = NormRect::from_corners(a.0, a.1, bx, by);
                if r.w < 0.01 || r.h < 0.01 {
                    // 太小的框视为无操作，避免误点把裁剪框打成一条线
                    r.w = r.w.max(0.01);
                    r.h = r.h.max(0.01);
                }
                self.settings.crop = r;
            }
            ui.ctx().request_repaint();
        }
        if resp.drag_stopped() {
            self.drag_anchor = None;
            self.apply_aspect_lock(src_w, src_h);
        }

        // ---- 遮罩 + 裁剪框 ----
        let crop = self.settings.crop;
        let c = Rect::from_min_max(
            pos2(
                img_rect.min.x + crop.x * img_rect.width(),
                img_rect.min.y + crop.y * img_rect.height(),
            ),
            pos2(
                img_rect.min.x + (crop.x + crop.w) * img_rect.width(),
                img_rect.min.y + (crop.y + crop.h) * img_rect.height(),
            ),
        );

        let shade = Color32::from_black_alpha(120);
        painter.rect_filled(
            Rect::from_min_max(img_rect.min, pos2(img_rect.max.x, c.min.y)),
            0.0,
            shade,
        );
        painter.rect_filled(
            Rect::from_min_max(pos2(img_rect.min.x, c.max.y), img_rect.max),
            0.0,
            shade,
        );
        painter.rect_filled(
            Rect::from_min_max(pos2(img_rect.min.x, c.min.y), pos2(c.min.x, c.max.y)),
            0.0,
            shade,
        );
        painter.rect_filled(
            Rect::from_min_max(pos2(c.max.x, c.min.y), pos2(img_rect.max.x, c.max.y)),
            0.0,
            shade,
        );

        painter.rect_stroke(c, 0.0, Stroke::new(1.8_f32, ACCENT));

        // 三分参考线
        let guide = Color32::from_white_alpha(45);
        for k in 1..3 {
            let fx = c.min.x + c.width() * k as f32 / 3.0;
            painter.line_segment(
                [pos2(fx, c.min.y), pos2(fx, c.max.y)],
                Stroke::new(1.0_f32, guide),
            );
            let fy = c.min.y + c.height() * k as f32 / 3.0;
            painter.line_segment(
                [pos2(c.min.x, fy), pos2(c.max.x, fy)],
                Stroke::new(1.0_f32, guide),
            );
        }

        // 四角把手
        for corner in [c.left_top(), c.right_top(), c.left_bottom(), c.right_bottom()] {
            painter.rect_filled(
                Rect::from_center_size(corner, vec2(9.0, 9.0)),
                1.0,
                ACCENT,
            );
        }

        let px = crop.to_px(src_w, src_h);
        painter.text(
            pos2(c.min.x + 6.0, c.min.y + 4.0),
            egui::Align2::LEFT_TOP,
            format!("{}×{}", px.w, px.h),
            egui::FontId::proportional(12.0),
            Color32::WHITE,
        );

        ui.add_space(4.0);
        self.crop_controls(ui, src_w, src_h);
    }

    fn crop_controls(&mut self, ui: &mut egui::Ui, src_w: u32, src_h: u32) {
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("画幅").color(DIM).size(11.0));
            for preset in AspectPreset::ALL {
                let selected = self.settings.aspect == preset;
                if ui.selectable_label(selected, preset.label()).clicked() {
                    self.settings.aspect = preset;
                    if let Some(ratio) = preset.ratio() {
                        self.settings.crop =
                            NormRect::centered_with_aspect(ratio, src_w, src_h);
                    }
                }
            }

            ui.separator();
            ui.label(egui::RichText::new("像素").color(DIM).size(11.0));

            let mut px = self.settings.crop.to_px(src_w, src_h);
            let mut changed = false;

            ui.label("x");
            changed |= ui
                .add(egui::DragValue::new(&mut px.x).speed(1.0).range(0..=src_w.saturating_sub(px.w)))
                .changed();
            ui.label("y");
            changed |= ui
                .add(egui::DragValue::new(&mut px.y).speed(1.0).range(0..=src_h.saturating_sub(px.h)))
                .changed();
            ui.label("宽");
            changed |= ui
                .add(egui::DragValue::new(&mut px.w).speed(1.0).range(2..=src_w.saturating_sub(px.x)))
                .changed();
            ui.label("高");
            changed |= ui
                .add(egui::DragValue::new(&mut px.h).speed(1.0).range(2..=src_h.saturating_sub(px.y)))
                .changed();

            if changed {
                self.settings.crop = NormRect::from_px(px, src_w, src_h);
            }

            if ui.button("全帧").clicked() {
                self.settings.crop = NormRect::full();
                self.settings.aspect = AspectPreset::Free;
            }
        });
    }

    /// 松手后按锁定的画幅比例修正裁剪框（以原框中心为基准，尽量放大到目标比例）。
    fn apply_aspect_lock(&mut self, src_w: u32, src_h: u32) {
        let Some(ratio) = self.settings.aspect.ratio() else {
            return;
        };
        let r = self.settings.crop;
        let cx = r.x + r.w / 2.0;
        let cy = r.y + r.h / 2.0;

        let px = r.to_px(src_w, src_h);
        let cur = px.w as f32 / px.h.max(1) as f32;
        let (w_px, h_px) = if cur > ratio {
            (px.h as f32 * ratio, px.h as f32)
        } else {
            (px.w as f32, px.w as f32 / ratio)
        };

        let w_norm = (w_px / src_w as f32).clamp(0.004, 1.0);
        let h_norm = (h_px / src_h as f32).clamp(0.004, 1.0);
        let mut new_rect = NormRect {
            x: (cx - w_norm / 2.0).clamp(0.0, 1.0 - w_norm),
            y: (cy - h_norm / 2.0).clamp(0.0, 1.0 - h_norm),
            w: w_norm,
            h: h_norm,
        };
        new_rect.normalize();
        self.settings.crop = new_rect;
    }

    fn bottom_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.add_space(4.0);

        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("输出目录").color(DIM).size(11.0));
            let label = self
                .settings
                .out_dir
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "源文件旁 / cropped".to_string());
            ui.label(egui::RichText::new(shorten(&label, 52)).size(12.0))
                .on_hover_text(label);

            if ui.button("选择…").clicked() && !self.running {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    self.settings.out_dir = Some(dir);
                }
            }
            if self.settings.out_dir.is_some() && ui.button("默认").clicked() {
                self.settings.out_dir = None;
            }

            ui.separator();
            ui.label(egui::RichText::new("后缀").color(DIM).size(11.0));
            ui.add(
                egui::TextEdit::singleline(&mut self.settings.suffix)
                    .desired_width(64.0)
                    .hint_text("_crop"),
            );

            ui.separator();
            ui.checkbox(&mut self.settings.overwrite, "覆盖同名文件");
        });

        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("编码").color(DIM).size(11.0));
            egui::ComboBox::from_id_salt("preset")
                .selected_text(self.settings.preset.clone())
                .width(96.0)
                .show_ui(ui, |ui| {
                    for p in PRESETS {
                        ui.selectable_value(&mut self.settings.preset, p.to_string(), p);
                    }
                });

            ui.label(egui::RichText::new("画质").color(DIM).size(11.0));
            ui.add(
                egui::Slider::new(&mut self.settings.crf, 14..=32)
                    .show_value(true)
                    .text("CRF"),
            )
            .on_hover_text("数值越小画质越好、文件越大。常用 18~23。");

            ui.label(egui::RichText::new("音频").color(DIM).size(11.0));
            egui::ComboBox::from_id_salt("audio")
                .selected_text(self.settings.audio.label())
                .width(88.0)
                .show_ui(ui, |ui| {
                    for m in AudioMode::ALL {
                        ui.selectable_value(&mut self.settings.audio, m, m.label());
                    }
                });

            ui.label(egui::RichText::new("格式").color(DIM).size(11.0));
            egui::ComboBox::from_id_salt("ext")
                .selected_text(self.settings.ext.to_uppercase())
                .width(72.0)
                .show_ui(ui, |ui| {
                    for (ext, label) in CONTAINERS {
                        ui.selectable_value(&mut self.settings.ext, ext.to_string(), label);
                    }
                });
        });

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let total = self.jobs.len();
            let enabled = !self.running && total > 0 && self.ffmpeg_ok.is_some();

            let button = egui::Button::new(
                egui::RichText::new(format!("开始批量裁剪（{} 个）", total)).strong(),
            )
            .min_size(vec2(196.0, 32.0));

            if ui.add_enabled(enabled, button).clicked() {
                self.start_batch(ctx);
            }

            if self.running {
                if ui
                    .add(
                        egui::Button::new("取消")
                            .min_size(vec2(72.0, 32.0)),
                    )
                    .clicked()
                {
                    self.cancel.store(true, Ordering::Relaxed);
                    self.status_msg = "正在取消…".into();
                }
                ui.spinner();
            }

            ui.label(egui::RichText::new(&self.status_msg).color(DIM).size(11.5));

            if !self.running && self.jobs.iter().any(|j| j.status == JobStatus::Done) {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("打开输出目录").clicked() {
                        if let Some(job) = self.jobs.iter().find(|j| j.output.is_some()) {
                            if let Some(dir) = job.output.as_ref().and_then(|o| o.parent()) {
                                open_dir(dir);
                            }
                        }
                    }
                });
            }
        });
    }
}

impl eframe::App for CropApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_preview(ctx);
        self.poll_run(ctx);

        // 拖拽入文件
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if !dropped.is_empty() && !self.running {
            self.add_paths(ctx, dropped);
        }

        egui::TopBottomPanel::top("top")
            .frame(egui::Frame::side_top_panel(&ctx.style()))
            .show(ctx, |ui| self.top_bar(ui));

        egui::TopBottomPanel::bottom("bottom")
            .frame(egui::Frame::side_top_panel(&ctx.style()))
            .show(ctx, |ui| self.bottom_bar(ui, ctx));

        egui::SidePanel::left("files")
            .resizable(true)
            .default_width(308.0)
            .width_range(220.0..=460.0)
            .show(ctx, |ui| self.file_list(ui, ctx));

        egui::CentralPanel::default().show(ctx, |ui| self.preview_area(ui));
    }
}

impl Drop for CropApp {
    fn drop(&mut self) {
        self.settings.save();
    }
}

fn shorten(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars {
        return s.to_string();
    }
    let head: String = chars[..max_chars / 2].iter().collect();
    let tail: String = chars[chars.len() - max_chars / 2..].iter().collect();
    format!("{}…{}", head, tail)
}

fn open_dir(path: &std::path::Path) {
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("explorer").arg(path).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(path).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
}

#[allow(dead_code)]
fn v2(x: f32, y: f32) -> Vec2 {
    vec2(x, y)
}
