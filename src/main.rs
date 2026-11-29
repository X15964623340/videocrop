// 发布版本不弹控制台窗口；debug 版保留控制台方便看 panic。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use videocrop::ui::CropApp;

fn main() {
    videocrop::winmsg::install_panic_hook();
    if let Err(e) = run() {
        videocrop::winmsg::fatal(&format!("启动失败：{}", e));
    }
}

fn run() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 780.0])
            .with_min_inner_size([940.0, 620.0])
            .with_title(videocrop::APP_TITLE),
        ..Default::default()
    };

    eframe::run_native(
        videocrop::APP_NAME,
        options,
        Box::new(|cc| Ok(Box::new(CropApp::new(cc)))),
    )
}
