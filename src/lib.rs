//! 批量视频裁剪 —— 核心库。
//!
//! 模块划分：
//! - [`crop`]   裁剪框的坐标数学（归一化 <-> 像素，偶数对齐，比例预设）
//! - [`ffmpeg`] ffmpeg/ffprobe 的调用封装（探测、抽帧、裁剪、进度）
//! - [`batch`]  批处理队列（扫描、输出路径规划、串行执行）
//! - [`config`] 本地配置持久化
//! - [`fonts`]  中文字体加载（egui 自带字体没有 CJK）

pub mod batch;
pub mod config;
pub mod crop;
pub mod ffmpeg;
pub mod fonts;
pub mod ui;
pub mod winmsg;

pub const APP_NAME: &str = "VideoCrop";
pub const APP_TITLE: &str = "批量视频裁剪";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
