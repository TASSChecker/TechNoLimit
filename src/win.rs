//! Небольшие обёртки над Win32: поиск окна игры, его границы, состояние, клавиши.
use std::ffi::c_void;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Dwm::DwmGetWindowAttribute;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetForegroundWindow, GetWindowTextW, IsIconic, IsWindow,
};

/// Класс окна GTA San Andreas (его же использует клиент мультиплеера).
const GAME_CLASS: &str = "Grand theft auto San Andreas";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn find_game() -> Option<HWND> {
    let class = wide(GAME_CLASS);
    let h = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) };
    if h as usize == 0 {
        None
    } else {
        Some(h)
    }
}

pub fn window_title(h: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// Видимые границы окна в физических пикселях: (x, y, ширина, высота).
pub fn frame_bounds(h: HWND) -> Option<(i32, i32, i32, i32)> {
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // 9 = DWMWA_EXTENDED_FRAME_BOUNDS
    let hr = unsafe {
        DwmGetWindowAttribute(h, 9, &mut r as *mut RECT as *mut c_void, std::mem::size_of::<RECT>() as u32)
    };
    if hr == 0 && r.right > r.left && r.bottom > r.top {
        Some((r.left, r.top, r.right - r.left, r.bottom - r.top))
    } else {
        None
    }
}

pub fn is_alive(h: HWND) -> bool {
    unsafe { IsWindow(h) != 0 }
}

pub fn is_minimized(h: HWND) -> bool {
    unsafe { IsIconic(h) != 0 }
}

pub fn is_foreground(h: HWND) -> bool {
    unsafe { GetForegroundWindow() == h }
}

pub fn key_down(vk: i32) -> bool {
    unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 }
}
