<div align="center">

# VideoCrop · 批量视频裁剪

**框一次裁剪框，整批素材一起裁 —— 跨平台、纯本地、单文件可执行**

用 Rust 写成的桌面工具：从任意一支视频抽帧预览，在画面上拖出裁剪区域，一次设定自动套用到整个队列。
不联网、不上传素材、不依赖运行时，把 ffmpeg 放在旁边就是绿色免安装版。

[![Rust](https://img.shields.io/badge/Rust-1.75%2B-orange?style=flat-square)](https://www.rust-lang.org/)
![platform](https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-2f6fd0?style=flat-square)
![single binary](https://img.shields.io/badge/binary-1%20file-0e8c7f?style=flat-square)
![offline](https://img.shields.io/badge/network-none-6b7280?style=flat-square)
[![license](https://img.shields.io/badge/license-MIT-15151f?style=flat-square)](./LICENSE)

<a href="assets/preview-gui.png">
  <img src="assets/preview-gui.png" alt="VideoCrop 界面：左侧批量队列，中间预览与裁剪框，底部输出与编码设置" width="900">
</a>

<sub>左侧批量队列 · 中间预览与三分参考线框选 · 底部输出与编码参数，处理完逐条显示状态</sub>

</div>

---

## 它解决什么问题

同一机位拍了一批素材，要统一裁成 9:16 竖版、1:1 方图，或者去掉黑边、裁掉画面里的水印区域。
用剪辑软件只能一条一条来，用 ffmpeg 命令又得逐支算像素坐标。

VideoCrop 把这件事变成：**框一次 → 设一次参数 → 整批跑完**。

- 裁剪区域按**归一化坐标**保存，队列里分辨率不同的视频也能正确套用
- 自动对齐偶数像素，避免 H.264 编码报错
- 输出目录、后缀、画质、容器格式一次设定，逐支显示进度，随时可取消

## 核心能力

| 能力 | 说明 |
| --- | --- |
| 框选即裁剪 | 从任意一支视频抽一帧做预览，在画面上直接拖出裁剪框，带三分参考线和实时像素尺寸 |
| 一次设定整批生效 | 裁剪框按归一化坐标保存，自动套用到队列里所有视频，分辨率不同也正确处理 |
| 常用画幅一键居中 | 1:1 / 9:16 / 16:9 / 4:5 / 3:4 / 21:9，也可直接输入 x / y / 宽 / 高 像素值 |
| 批量队列 | 拖入文件或整个文件夹（可递归），逐支显示状态与实时进度，可随时取消 |
| 编码参数可控 | x264 preset、CRF 画质、音轨复制 / 转 AAC / 去除，MP4 / MOV / MKV |
| 纯本地 | 不联网、不埋点、不登录；配置只写本地一个 JSON |
| 附带 CLI | `videocrop-cli` 支持脚本化批处理，方便接进自动化流程 |

## 运行前提：ffmpeg

程序本身是单个可执行文件，但**裁剪由 ffmpeg 完成**，所以运行时需要能找到 ffmpeg。查找顺序：

1. 环境变量 `VIDEOCROP_FFMPEG_DIR` 指向的目录
2. 可执行文件同级的 `ffmpeg(.exe)`、`bin/`、`ffmpeg/`、`ffmpeg/bin/`
3. 系统 `PATH`

把 ffmpeg 放在 exe 旁边就是绿色免安装版。Windows 用户可以直接跑一次脚本自动下载：

```powershell
powershell -ExecutionPolicy Bypass -File scripts\get-ffmpeg.ps1
```

它会把 `ffmpeg.exe` / `ffprobe.exe` 放到程序同级的 `bin\` 目录。

## 快速上手（图形界面）

1. 拖入视频或整个文件夹，或点「添加视频… / 添加文件夹…」
2. 在中间预览里拖出裁剪框；也可以点画幅按钮让它自动居中，或直接改 x / y / 宽 / 高
3. 设置输出目录、后缀、编码参数
4. 点「开始批量裁剪」

默认输出到源文件同级的 `cropped/` 目录，文件名加 `_crop` 后缀。

## 命令行

```bash
# 全部裁成 9:16 竖版（自动居中、取最大）
videocrop-cli --in ./素材 --out ./out --aspect 9:16

# 指定归一化区域（相对整帧的 0~1 坐标）
videocrop-cli --in a.mp4 --out ./out --crop 0.1,0.05,0.8,0.8 --ext mkv --crf 18
```

完整参数见 `videocrop-cli --help`。

## 从源码编译

```bash
cargo build --release
```

产物：

- `target/release/videocrop`（图形界面）
- `target/release/videocrop-cli`（命令行）

Linux 上编译需要 GTK3 头文件（rfd 的文件对话框）：

```bash
sudo apt-get install -y libgtk-3-dev pkg-config
```

## 跨平台出包

`.github/workflows/release.yml` 已配好矩阵构建：推一个 `v*` 标签，GitHub Actions 同时产出

- Windows x64（`.exe`）
- macOS Apple Silicon / Intel
- Linux x64

产物以 artifact 形式上传。要直接发布 Release，把最后一步换成 `softprops/action-gh-release` 即可（需要 `contents: write` 权限）。

## 实现要点

- 界面用 `eframe/egui` 自绘，不引 WebView，冷启动快、体积小
- 抽帧、探测、编码全部走 `ffmpeg` / `ffprobe` 子进程，进度用 `-progress pipe:1` 解析
- 批处理串行执行，单个任务失败不影响队列，结束后汇总成功 / 跳过 / 失败数
- 启动或崩溃时在 exe 同级写 `videocrop-error.log` 并弹系统错误框，不会静默闪退

## 项目结构

```
src/
├── main.rs              图形界面入口
├── bin/videocrop-cli.rs 命令行入口
├── lib.rs               库入口
├── crop.rs              裁剪框数学（归一化 <-> 像素、偶数对齐、比例预设）
├── ffmpeg.rs            ffmpeg/ffprobe 封装（探测、抽帧、裁剪、进度解析）
├── batch.rs             批处理队列（扫描、输出命名、串行执行）
├── config.rs            本地配置持久化
├── fonts.rs             中文字体加载（egui 自带字体无 CJK）
└── ui.rs                界面布局与框选交互
tests/cli.rs             端到端测试（生成真实视频 -> 裁剪 -> 校验尺寸）
```

## 常见问题

**裁出来的是黑屏或尺寸不对？**
多半是 ffmpeg 版本过旧或没被找到 —— 看程序标题栏右侧是否显示「ffmpeg 就绪」。没有就先跑 `scripts\get-ffmpeg.ps1`。

**不同分辨率的视频能放同一个队列吗？**
可以。裁剪框存的是归一化坐标（0~1），会按每支视频的实际尺寸换算，并自动把宽高对齐到偶数。

**裁剪是无损的吗？**
不是。ffmpeg 的 crop 滤镜必须走解码-编码链路，默认 CRF 20，画质接近原始，但会重新编码。想要更高画质就把 CRF 调低（数值越小越清晰、体积越大）。

**支持哪些容器和编码？**
输出 MP4 / MOV / MKV，视频统一走 x264，音轨可选直接复制、转 AAC 或去掉（复制音轨时要求源音轨与目标容器兼容）。

## 已知限制

- 裁剪会重新编码视频，不是无损切割
- 带旋转元数据的手机视频按显示方向处理；极少数容器把旋转信息放在 side data 里时可能读不到，预览比例会和实际输出不一致
- 暂不支持裁剪区域的多机位对齐、人脸跟踪等自动构图

## 关于 ffmpeg 的分发

ffmpeg 采用 LGPL/GPL。若要随安装包附带二进制，请使用 **LGPL 构建**（不启用 `--enable-gpl` 的 x264 需自行替换编码器），或让用户自行安装。商业分发前务必确认合规。

## English

VideoCrop is a cross-platform, offline batch video cropping tool written in Rust. Pick a crop region once
on a frame preview — it is stored in normalized coordinates and applied to every clip in the queue, so mixed
resolutions still work. Requires `ffmpeg` at runtime; the app itself is a single native binary with no
telemetry and no network access.

## 许可

代码 MIT，见 [LICENSE](./LICENSE)。商用建议保留许可声明并附上第三方依赖（ffmpeg、egui 等）的许可说明。
