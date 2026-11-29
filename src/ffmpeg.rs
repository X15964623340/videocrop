//! ffmpeg / ffprobe 封装。
//!
//! 本工具不含任何云端依赖，也不把 ffmpeg 静态链进来：
//! 运行时按「环境变量 -> 可执行文件同级目录 -> PATH」的顺序找二进制，
//! 这样用户既可以自己装 ffmpeg，也可以把它放在 exe 旁边做成绿色版。

use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::crop::PxRect;

#[cfg(windows)]
const EXE_SUFFIX: &str = ".exe";
#[cfg(not(windows))]
const EXE_SUFFIX: &str = "";

/// 查找工具：VIDEOCROP_FFMPEG_DIR 环境变量 -> exe 同级目录 -> PATH。
pub fn resolve_tool(name: &str) -> PathBuf {
    let file = format!("{}{}", name, EXE_SUFFIX);

    if let Some(dir) = std::env::var_os("VIDEOCROP_FFMPEG_DIR") {
        let p = PathBuf::from(dir).join(&file);
        if p.is_file() {
            return p;
        }
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for cand in [
                dir.join(&file),
                dir.join("bin").join(&file),
                dir.join("ffmpeg").join(&file),
                dir.join("ffmpeg").join("bin").join(&file),
            ] {
                if cand.is_file() {
                    return cand;
                }
            }
        }
    }

    PathBuf::from(file)
}

pub fn ffmpeg() -> PathBuf {
    resolve_tool("ffmpeg")
}

pub fn ffprobe() -> PathBuf {
    resolve_tool("ffprobe")
}

/// Windows 下子进程不要弹黑框。
fn command(prog: &Path) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(prog);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

/// 检查 ffmpeg 是否可用，返回版本行。
pub fn check() -> Result<String> {
    let out = command(&ffmpeg())
        .arg("-version")
        .output()
        .with_context(|| format!("找不到 ffmpeg（{}）", ffmpeg().display()))?;
    if !out.status.success() {
        bail!("ffmpeg 无法正常运行");
    }
    let s = String::from_utf8_lossy(&out.stdout);
    Ok(s.lines().next().unwrap_or("ffmpeg").trim().to_string())
}

#[derive(Debug, Clone)]
pub struct VideoInfo {
    pub width: u32,
    pub height: u32,
    pub duration: f64,
    pub has_audio: bool,
    pub vcodec: String,
}

#[derive(Deserialize)]
struct ProbeOutput {
    #[serde(default)]
    streams: Vec<ProbeStream>,
    format: Option<ProbeFormat>,
}

#[derive(Deserialize)]
struct ProbeStream {
    codec_type: Option<String>,
    codec_name: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    duration: Option<String>,
    #[serde(default)]
    tags: Option<ProbeTags>,
}

#[derive(Deserialize)]
struct ProbeTags {
    rotate: Option<String>,
}

#[derive(Deserialize)]
struct ProbeFormat {
    duration: Option<String>,
}

pub fn probe(path: &Path) -> Result<VideoInfo> {
    let out = command(&ffprobe())
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_streams",
            "-show_format",
        ])
        .arg(path)
        .output()
        .with_context(|| format!("调用 ffprobe 失败：{}", path.display()))?;

    if !out.status.success() {
        bail!(
            "ffprobe 无法解析该文件：{}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }

    let parsed: ProbeOutput = serde_json::from_slice(&out.stdout).context("ffprobe 输出解析失败")?;
    let stream = parsed
        .streams
        .iter()
        .find(|s| s.codec_type.as_deref() == Some("video"))
        .ok_or_else(|| anyhow!("文件里没有视频流"))?;

    let mut width = stream.width.unwrap_or(0);
    let mut height = stream.height.unwrap_or(0);
    if width == 0 || height == 0 {
        bail!("读不到视频分辨率");
    }

    // 手机竖拍常见：编码帧是横的，靠 rotate 元数据转正。
    // 这里把宽高按显示方向换过来，保证框选坐标和用户看到的一致。
    let rotation = stream
        .tags
        .as_ref()
        .and_then(|t| t.rotate.as_deref())
        .and_then(|r| r.parse::<i32>().ok())
        .unwrap_or(0);
    let swapped = matches!(rotation.rem_euclid(360), 90 | 270);
    if swapped {
        std::mem::swap(&mut width, &mut height);
    }

    let duration = parsed
        .format
        .as_ref()
        .and_then(|f| f.duration.as_deref())
        .and_then(|d| d.parse::<f64>().ok())
        .or_else(|| stream.duration.as_deref().and_then(|d| d.parse::<f64>().ok()))
        .unwrap_or(0.0);

    let has_audio = parsed
        .streams
        .iter()
        .any(|s| s.codec_type.as_deref() == Some("audio"));

    Ok(VideoInfo {
        width,
        height,
        duration,
        has_audio,
        vcodec: stream.codec_name.clone().unwrap_or_default(),
    })
}

/// 抽一帧做预览图（缩到 max_width 宽，保持比例）。
pub fn extract_frame(path: &Path, at: f64, out: &Path, max_width: u32) -> Result<()> {
    let vf = format!("scale='min({},iw)':-2", max_width);
    let out_res = command(&ffmpeg())
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
        .arg("-ss")
        .arg(format!("{:.3}", at.max(0.0)))
        .arg("-i")
        .arg(path)
        .args(["-frames:v", "1", "-vf"])
        .arg(&vf)
        .arg(out)
        .output()?;

    if !out_res.status.success() {
        bail!(
            "抽帧失败：{}",
            String::from_utf8_lossy(&out_res.stderr).trim()
        );
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AudioMode {
    Copy,
    Aac,
    None,
}

impl AudioMode {
    pub const ALL: [AudioMode; 3] = [AudioMode::Copy, AudioMode::Aac, AudioMode::None];

    pub fn label(&self) -> &'static str {
        match self {
            AudioMode::Copy => "直接复制",
            AudioMode::Aac => "转 AAC",
            AudioMode::None => "去掉音轨",
        }
    }
}

#[derive(Clone, Debug)]
pub struct EncodeOpts {
    /// x264 CRF，越小越清晰、体积越大。
    pub crf: u8,
    /// x264 preset。
    pub preset: String,
    pub audio: AudioMode,
    /// 输出容器扩展名（不含点）。
    pub ext: String,
}

impl Default for EncodeOpts {
    fn default() -> Self {
        Self {
            crf: 20,
            preset: "medium".into(),
            audio: AudioMode::Copy,
            ext: "mp4".into(),
        }
    }
}

pub const PRESETS: [&str; 6] = [
    "ultrafast",
    "veryfast",
    "faster",
    "medium",
    "slow",
    "slower",
];

pub const CONTAINERS: [(&str, &str); 3] = [
    ("mp4", "MP4（兼容性最好）"),
    ("mov", "MOV"),
    ("mkv", "MKV"),
];

/// 执行一次裁剪。`on_progress` 会收到 0.0~1.0 的进度。
pub fn crop_video(
    input: &Path,
    info: &VideoInfo,
    rect: PxRect,
    output: &Path,
    opts: &EncodeOpts,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(f32),
) -> Result<()> {
    crop_video_impl(input, info, rect, output, opts, cancel, &mut on_progress)
}

/// 真正的实现。用 `dyn FnMut` 接收回调，避免泛型在失败重试时递归展开。
fn crop_video_impl(
    input: &Path,
    info: &VideoInfo,
    rect: PxRect,
    output: &Path,
    opts: &EncodeOpts,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(f32),
) -> Result<()> {
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent).ok();
    }

    let mut cmd = command(&ffmpeg());
    cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
        .arg("-i")
        .arg(input)
        .arg("-vf")
        .arg(rect.filter())
        .args([
            "-c:v",
            "libx264",
            "-preset",
            &opts.preset,
            "-crf",
            &opts.crf.to_string(),
            "-pix_fmt",
            "yuv420p",
        ]);

    match opts.audio {
        AudioMode::Copy => {
            if info.has_audio {
                cmd.args(["-c:a", "copy"]);
            } else {
                cmd.arg("-an");
            }
        }
        AudioMode::Aac => {
            if info.has_audio {
                cmd.args(["-c:a", "aac", "-b:a", "192k"]);
            } else {
                cmd.arg("-an");
            }
        }
        AudioMode::None => {
            cmd.arg("-an");
        }
    }

    if matches!(opts.ext.as_str(), "mp4" | "mov") {
        cmd.args(["-movflags", "+faststart"]);
    }

    cmd.args(["-progress", "pipe:1", "-nostats"])
        .arg(output)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child: Child = cmd.spawn().context("启动 ffmpeg 失败")?;

    // stderr 必须持续读走，否则管道写满会卡死。
    let stderr_buf = Arc::new(Mutex::new(String::new()));
    let stderr_handle = child.stderr.take().map(|s| {
        let buf = Arc::clone(&stderr_buf);
        std::thread::spawn(move || {
            let mut text = String::new();
            let _ = BufReader::new(s).read_to_string(&mut text);
            if let Ok(mut slot) = buf.lock() {
                *slot = text;
            }
        })
    });

    let duration = info.duration.max(0.01);
    if let Some(stdout) = child.stdout.take() {
        for line in BufReader::new(stdout).lines() {
            let line = match line {
                Ok(l) => l,
                Err(_) => break,
            };
            // ffmpeg 的 out_time_ms 单位其实是微秒，两个字段都按微秒处理。
            if let Some(v) = line.strip_prefix("out_time_us=").or_else(|| line.strip_prefix("out_time_ms=")) {
                if let Ok(us) = v.trim().parse::<i64>() {
                    (*on_progress)((us as f64 / 1_000_000.0 / duration).clamp(0.0, 0.99) as f32);
                }
            } else if line.trim() == "progress=end" {
                (*on_progress)(1.0);
            }
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                break;
            }
        }
    }

    let status = child.wait().context("等待 ffmpeg 结束失败")?;
    if let Some(h) = stderr_handle {
        let _ = h.join();
    }

    if cancel.load(Ordering::Relaxed) {
        let _ = std::fs::remove_file(output);
        bail!("已取消");
    }

    if !status.success() {
        // 音轨复制在少数容器组合下会失败，这里自动退回重编码一次。
        if opts.audio == AudioMode::Copy && info.has_audio {
            let fallback = EncodeOpts {
                audio: AudioMode::Aac,
                ..opts.clone()
            };
            return crop_video_impl(input, info, rect, output, &fallback, cancel, on_progress);
        }
        let err = stderr_buf.lock().map(|s| s.clone()).unwrap_or_default();
        bail!("ffmpeg 处理失败：{}", err.trim());
    }

    Ok(())
}

/// 给人看的时长文本。
pub fn human_duration(secs: f64) -> String {
    let total = secs.max(0.0).round() as u64;
    format!("{:02}:{:02}", total / 60, total % 60)
}
