//! 图形界面在 Windows 上是不带控制台的（windows 子系统），
//! 一旦启动失败或 panic，用户什么也看不到。这里做两件事：
//! 1. 把错误写进 exe 同级的 videocrop-error.log
//! 2. 弹一个系统错误框，至少让人知道发生了什么

#[cfg(windows)]
mod native {
    use std::ffi::CString;

    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxA(
            hwnd: *mut core::ffi::c_void,
            text: *const i8,
            caption: *const i8,
            utype: u32,
        ) -> i32;
    }

    pub fn message_box(text: &str, caption: &str) {
        let text = CString::new(text.replace('\0', " ")).unwrap_or_default();
        let caption = CString::new(caption.replace('\0', " ")).unwrap_or_default();
        const MB_ICONERROR: u32 = 0x10;
        unsafe {
            MessageBoxA(
                std::ptr::null_mut(),
                text.as_ptr(),
                caption.as_ptr(),
                MB_ICONERROR,
            );
        }
    }
}

fn write_log(msg: &str) {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let path = dir.join("videocrop-error.log");
            let _ = std::fs::write(path, msg);
        }
    }
}

/// 致命错误：记录日志并提示用户。
pub fn fatal(msg: &str) {
    write_log(msg);
    #[cfg(windows)]
    native::message_box(msg, "VideoCrop 出错了");
    #[cfg(not(windows))]
    eprintln!("{}", msg);
}

/// 安装 panic hook，避免 panic 时静默退出。
pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let msg = format!("程序内部错误：\n{}", info);
        write_log(&msg);
        #[cfg(windows)]
        native::message_box(&msg, "VideoCrop 崩溃了");
        #[cfg(not(windows))]
        eprintln!("{}", msg);
    }));
}
