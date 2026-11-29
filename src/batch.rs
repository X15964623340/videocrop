//! 批处理队列：扫描文件、规划输出路径、串行执行。

use anyhow::Result;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::crop::NormRect;
use crate::ffmpeg::{self, EncodeOpts, VideoInfo};

pub const VIDEO_EXTS: [&str; 9] = [
    "mp4", "mov", "mkv", "avi", "flv", "webm", "m4v", "ts", "wmv",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobStatus {
    Pending,
    Running,
    Done,
    Failed,
    Canceled,
    Skipped,
}

impl JobStatus {
    pub fn label(&self) -> &'static str {
        match self {
            JobStatus::Pending => "等待",
            JobStatus::Running => "处理中",
            JobStatus::Done => "完成",
            JobStatus::Failed => "失败",
            JobStatus::Canceled => "已取消",
            JobStatus::Skipped => "跳过",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Job {
    pub input: PathBuf,
    pub info: Option<VideoInfo>,
    pub status: JobStatus,
    pub progress: f32,
    pub error: Option<String>,
    pub output: Option<PathBuf>,
}

impl Job {
    pub fn new(input: PathBuf) -> Self {
        Self {
            input,
            info: None,
            status: JobStatus::Pending,
            progress: 0.0,
            error: None,
            output: None,
        }
    }

    pub fn file_name(&self) -> String {
        self.input
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default()
    }

    pub fn reset(&mut self) {
        self.status = JobStatus::Pending;
        self.progress = 0.0;
        self.error = None;
        self.output = None;
    }
}

pub fn is_video(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| VIDEO_EXTS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// 把用户拖进来的路径展开成视频文件列表（保持顺序、去重）。
pub fn expand_paths(paths: &[PathBuf], recursive: bool) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for p in paths {
        if p.is_dir() {
            collect_dir(p, recursive, &mut out);
        } else if is_video(p) {
            out.push(p.clone());
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|p| seen.insert(p.clone()));
    out
}

fn collect_dir(dir: &Path, recursive: bool, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<PathBuf> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if recursive {
                collect_dir(&path, recursive, out);
            }
        } else if is_video(&path) {
            files.push(path);
        }
    }
    files.sort();
    out.extend(files);
}

/// 规划输出路径。out_dir 为空时放到源文件同级的 cropped/ 目录。
pub fn plan_output(
    input: &Path,
    out_dir: Option<&Path>,
    suffix: &str,
    ext: &str,
) -> PathBuf {
    let stem = input
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "output".into());
    let dir = match out_dir {
        Some(d) => d.to_path_buf(),
        None => input
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("cropped"),
    };
    dir.join(format!("{}{}.{}", stem, suffix, ext))
}

pub struct BatchConfig<'a> {
    pub rect: NormRect,
    pub opts: EncodeOpts,
    pub out_dir: Option<&'a Path>,
    pub suffix: &'a str,
    pub overwrite: bool,
}

/// 串行跑完整批任务。
///
/// `on_update` 在每支视频状态变化时触发，`on_progress` 在编码过程中高频触发，
/// 界面据此实时刷新进度条。
pub fn run_batch(
    jobs: &mut [Job],
    cfg: &BatchConfig<'_>,
    cancel: &AtomicBool,
    mut on_update: impl FnMut(usize, &Job),
    mut on_progress: impl FnMut(usize, f32),
) -> Result<()> {
    for (idx, job) in jobs.iter_mut().enumerate() {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            job.status = JobStatus::Canceled;
            on_update(idx, job);
            continue;
        }

        // 先把待处理字段拷成本地变量，避免和 job 的可变借用打架。
        let input = job.input.clone();
        let info = match ffmpeg::probe(&input) {
            Ok(i) => i,
            Err(e) => {
                job.status = JobStatus::Failed;
                job.error = Some(e.to_string());
                on_update(idx, job);
                continue;
            }
        };
        let out_path = plan_output(&input, cfg.out_dir, cfg.suffix, &cfg.opts.ext);
        job.info = Some(info.clone());
        job.output = Some(out_path.clone());

        if out_path.exists() && !cfg.overwrite {
            job.status = JobStatus::Skipped;
            job.error = Some("输出文件已存在".into());
            on_update(idx, job);
            continue;
        }

        let px = cfg.rect.to_px(info.width, info.height);
        if px.is_full(info.width, info.height) {
            job.status = JobStatus::Skipped;
            job.error = Some("裁剪框等于整帧，无需处理".into());
            on_update(idx, job);
            continue;
        }

        job.status = JobStatus::Running;
        job.progress = 0.0;
        on_update(idx, job);

        let progress = &mut job.progress;
        let result = ffmpeg::crop_video(&input, &info, px, &out_path, &cfg.opts, cancel, |p| {
            *progress = p;
            on_progress(idx, p);
        });

        match result {
            Ok(()) => {
                job.status = JobStatus::Done;
                job.progress = 1.0;
            }
            Err(e) => {
                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    job.status = JobStatus::Canceled;
                } else {
                    job.status = JobStatus::Failed;
                    job.error = Some(e.to_string());
                }
            }
        }
        on_update(idx, job);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_naming_keeps_stem_and_suffix() {
        let p = plan_output(Path::new("/tmp/a/b.mov"), None, "_crop", "mp4");
        assert_eq!(p, PathBuf::from("/tmp/a/cropped/b_crop.mp4"));
    }

    #[test]
    fn output_naming_respects_target_dir() {
        let p = plan_output(Path::new("/tmp/a/b.mov"), Some(Path::new("/out")), "", "mkv");
        assert_eq!(p, PathBuf::from("/out/b.mkv"));
    }

    #[test]
    fn video_ext_matching_is_case_insensitive() {
        assert!(is_video(Path::new("a.MP4")));
        assert!(!is_video(Path::new("a.txt")));
    }
}
