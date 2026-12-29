use std::sync::mpsc::{self, Receiver};
use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY};

#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterHotKey(hwnd: *mut std::ffi::c_void, id: i32, modifiers: u32, vk: u32) -> i32;
}

// Thread-owned registrations work when minimized. Leave system volume to Windows.
pub fn listen(ctx: eframe::egui::Context) -> Receiver<u32> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || unsafe {
        const CTRL_ALT: u32 = 3;
        const NO_REPEAT: u32 = 0x4000;
        for (id, key) in [(0xB0, 0x27), (0xB1, 0x25), (0xB2, 0x23), (0xB3, 0x20), (0x28, 0x28), (0x26, 0x26)] {
            let window = std::ptr::null_mut();
            if id >= 0xB0 {
                RegisterHotKey(window, id, NO_REPEAT, id as u32);
            }
            let flags = if id >= 0xB0 { CTRL_ALT | NO_REPEAT } else { CTRL_ALT };
            if RegisterHotKey(window, id + 256, flags, key) == 0 {
                eprintln!("Global shortcut unavailable: Ctrl+Alt+{key:#x}");
            }
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            if msg.message == WM_HOTKEY {
                if tx.send(msg.wParam.0 as u32 & 0xff).is_err() { break; }
                ctx.request_repaint();
            }
        }
    });
    rx
}
