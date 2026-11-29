//! egui 默认字体不含 CJK，中文会显示成方块。
//! 这里按平台加载系统中文字体，找不到就退回默认字体（界面变豆腐块但不崩溃）。

use eframe::egui;
use std::path::PathBuf;

const CANDIDATES: &[&str] = &[
    // Windows
    r"C:\Windows\Fonts\msyh.ttc",
    r"C:\Windows\Fonts\msyhbd.ttc",
    r"C:\Windows\Fonts\simhei.ttf",
    r"C:\Windows\Fonts\simsun.ttc",
    r"C:\Windows\Fonts\Deng.ttf",
    // macOS
    "/System/Library/Fonts/PingFang.ttc",
    "/System/Library/Fonts/STHeiti Light.ttc",
    "/System/Library/Fonts/Hiragino Sans GB.ttc",
    "/Library/Fonts/Arial Unicode.ttf",
    // Linux
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/opentype/noto/NotoSansCJKsc-Regular.otf",
    "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
];

fn find_font() -> Option<(String, Vec<u8>)> {
    // 允许用户用自己的字体
    if let Some(custom) = std::env::var_os("VIDEOCROP_FONT") {
        let path = PathBuf::from(custom);
        if let Ok(bytes) = std::fs::read(&path) {
            let name = path
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "custom".into());
            return Some((name, bytes));
        }
    }

    for path in CANDIDATES {
        if let Ok(bytes) = std::fs::read(path) {
            let name = PathBuf::from(path)
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "cjk".into());
            return Some((name, bytes));
        }
    }
    None
}

pub fn install(ctx: &egui::Context) {
    let Some((name, bytes)) = find_font() else {
        return;
    };

    let mut fonts = egui::FontDefinitions::default();
    fonts
        .font_data
        .insert(name.clone(), egui::FontData::from_owned(bytes));

    // 中文字体放到末尾做兜底，英文数字仍用默认字体，字形更整齐。
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts.families.entry(family).or_default().push(name.clone());
    }

    ctx.set_fonts(fonts);
}
