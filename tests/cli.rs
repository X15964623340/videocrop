//! 端到端测试：真实生成一段视频，用 CLI 裁剪，再用 ffprobe 校验输出尺寸。

use std::path::{Path, PathBuf};
use std::process::Command;

fn ffmpeg_available() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn work_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("videocrop_test_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn make_video(path: &Path) {
    let status = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=1280x720:rate=25:duration=2",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=2",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-shortest",
        ])
        .arg(path)
        .status()
        .expect("无法调用 ffmpeg");
    assert!(status.success(), "生成测试视频失败");
}

fn probe_size(path: &Path) -> (u32, u32) {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height",
            "-of",
            "csv=p=0",
        ])
        .arg(path)
        .output()
        .expect("无法调用 ffprobe");
    let text = String::from_utf8_lossy(&out.stdout);
    let mut parts = text.trim().split(',');
    let w = parts.next().unwrap_or("0").trim().parse().unwrap_or(0);
    let h = parts.next().unwrap_or("0").trim().parse().unwrap_or(0);
    (w, h)
}

fn run_cli(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_videocrop-cli"))
        .args(args)
        .output()
        .expect("CLI 启动失败")
}

#[test]
fn square_crop_produces_expected_size() {
    if !ffmpeg_available() {
        eprintln!("本机没有 ffmpeg，跳过端到端测试");
        return;
    }
    let dir = work_dir("square");
    let input = dir.join("sample.mp4");
    let out_dir = dir.join("out");
    make_video(&input);

    let out = run_cli(&[
        "--in",
        input.to_str().unwrap(),
        "--out",
        out_dir.to_str().unwrap(),
        "--aspect",
        "1:1",
    ]);
    assert!(
        out.status.success(),
        "CLI 失败: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let produced = out_dir.join("sample_crop.mp4");
    assert!(produced.exists(), "输出文件不存在: {}", produced.display());
    assert_eq!(probe_size(&produced), (720, 720));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn normalized_crop_is_applied() {
    if !ffmpeg_available() {
        eprintln!("本机没有 ffmpeg，跳过端到端测试");
        return;
    }
    let dir = work_dir("norm");
    let input = dir.join("sample.mp4");
    let out_dir = dir.join("out");
    make_video(&input);

    let out = run_cli(&[
        "--in",
        input.to_str().unwrap(),
        "--out",
        out_dir.to_str().unwrap(),
        "--crop",
        "0.0,0.0,0.5,0.5",
        "--ext",
        "mkv",
    ]);
    assert!(
        out.status.success(),
        "CLI 失败: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let produced = out_dir.join("sample_crop.mkv");
    assert!(produced.exists());
    assert_eq!(probe_size(&produced), (640, 360));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn missing_input_is_reported() {
    let out = run_cli(&["--in", "/definitely/not/here", "--out", "/tmp/videocrop_void", "--aspect", "1:1"]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("没有找到"), "stderr = {}", stderr);
}
