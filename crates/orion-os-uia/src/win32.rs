//! Win32 helpers that never touch COM and never send window messages
//! (`InternalGetWindowText` instead of `GetWindowTextW`), so they are safe to call from
//! any thread, including tokio workers, and a hung window cannot block them.

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GA_ROOT, GetAncestor, GetClassNameW, GetForegroundWindow, GetWindowRect,
    GetWindowThreadProcessId, InternalGetWindowText, IsWindow, IsWindowVisible, WindowFromPoint,
};
use windows::core::{BOOL, PWSTR};

use crate::traits::WindowIdentity;
use orion_protocol::UiRect;

unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: `lparam` is the address of the `Vec<HWND>` owned by `enum_top_level_hwnds`,
    // which outlives the synchronous `EnumWindows` call.
    unsafe {
        let hwnds = &mut *(lparam.0 as *mut Vec<HWND>);
        hwnds.push(hwnd);
    }
    BOOL(1)
}

pub(crate) fn hwnd_from_u64(hwnd: u64) -> HWND {
    HWND(hwnd as usize as *mut _)
}

pub(crate) fn hwnd_to_u64(hwnd: HWND) -> u64 {
    hwnd.0 as usize as u64
}

/// All top-level windows in Z order (EnumWindows; never the GetWindow loop).
pub(crate) fn enum_top_level_hwnds() -> Vec<HWND> {
    let mut hwnds: Vec<HWND> = Vec::new();
    // SAFETY: the callback only pushes into the Vec passed through LPARAM.
    let _ = unsafe {
        EnumWindows(
            Some(enum_windows_proc),
            LPARAM(&mut hwnds as *mut _ as isize),
        )
    };
    hwnds
}

pub(crate) fn title_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 512];
    // InternalGetWindowText reads the cached title without sending WM_GETTEXT.
    let len = unsafe { InternalGetWindowText(hwnd, &mut buf) };
    if len > 0 {
        String::from_utf16_lossy(&buf[..len as usize])
    } else {
        String::new()
    }
}

pub(crate) fn class_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len > 0 {
        String::from_utf16_lossy(&buf[..len as usize])
    } else {
        String::new()
    }
}

/// Visible bounds: DWM extended frame bounds (no invisible resize borders), falling back
/// to `GetWindowRect`.
pub(crate) fn rect_of(hwnd: HWND) -> Option<UiRect> {
    let mut rect = RECT::default();
    // SAFETY: the out pointer and size describe `rect`.
    let dwm_ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rect as *mut RECT as *mut core::ffi::c_void,
            std::mem::size_of::<RECT>() as u32,
        )
    }
    .is_ok();
    if !dwm_ok && unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() {
        return None;
    }
    let width = (rect.right - rect.left).max(0);
    let height = (rect.bottom - rect.top).max(0);
    Some(UiRect::new(
        rect.left as f64,
        rect.top as f64,
        width as f64,
        height as f64,
    ))
}

/// Cloaked windows (suspended UWP apps, other virtual desktops) are not really visible.
pub(crate) fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked: u32 = 0;
    // SAFETY: the out pointer and size describe `cloaked`.
    let ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut core::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        )
    }
    .is_ok();
    ok && cloaked != 0
}

/// Visible and not cloaked.
pub(crate) fn is_really_visible(hwnd: HWND) -> bool {
    unsafe { IsWindowVisible(hwnd) }.as_bool() && !is_cloaked(hwnd)
}

fn process_name_of(pid: u32) -> String {
    if pid == 0 {
        return String::new();
    }
    // SAFETY: the handle is closed below; the buffer length is passed in/out correctly.
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let res = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(handle);
        if res.is_err() || len == 0 {
            return String::new();
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        full.rsplit(['\\', '/'])
            .next()
            .unwrap_or_default()
            .to_string()
    }
}

/// `true` if `hwnd` is an existing window handle.
pub fn is_window(hwnd: u64) -> bool {
    hwnd != 0 && unsafe { IsWindow(Some(hwnd_from_u64(hwnd))) }.as_bool()
}

/// Current foreground window handle (0 if none).
pub fn foreground_window() -> u64 {
    hwnd_to_u64(unsafe { GetForegroundWindow() })
}

/// Title, class and process identity of an existing window (None if `hwnd` is invalid).
pub fn window_identity(hwnd: u64) -> Option<WindowIdentity> {
    if !is_window(hwnd) {
        return None;
    }
    let h = hwnd_from_u64(hwnd);
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    Some(WindowIdentity {
        hwnd,
        title: title_of(h),
        class_name: class_of(h),
        process_id: pid,
        process_name: process_name_of(pid),
    })
}

/// Title match used to locate a top-level window.
#[derive(Debug, Clone, Copy)]
pub enum TitleMatch<'a> {
    Exact(&'a str),
    Contains(&'a str),
}

/// First visible top-level window (Z order) whose title matches.
pub fn find_window_by_title(pattern: TitleMatch<'_>) -> Option<u64> {
    enum_top_level_hwnds()
        .into_iter()
        .filter(|h| is_really_visible(*h))
        .find(|h| {
            let title = title_of(*h);
            match pattern {
                TitleMatch::Exact(t) => title == t,
                TitleMatch::Contains(sub) => {
                    !sub.is_empty() && title.to_lowercase().contains(&sub.to_lowercase())
                }
            }
        })
        .map(hwnd_to_u64)
}

/// Root top-level window under a physical screen point (None if nothing is there).
pub fn root_window_from_point(x: i32, y: i32) -> Option<u64> {
    let h = unsafe { WindowFromPoint(POINT { x, y }) };
    if h.0.is_null() {
        return None;
    }
    let root = unsafe { GetAncestor(h, GA_ROOT) };
    let root = if root.0.is_null() { h } else { root };
    Some(hwnd_to_u64(root))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Read-only: only reads the foreground window identity, sends no input.
    #[test]
    fn foreground_identity_is_readable_and_bogus_handle_is_rejected() {
        assert!(!is_window(0));
        assert!(window_identity(0x7fff_fff0).is_none());
        let fg = foreground_window();
        if fg != 0 {
            let id = window_identity(fg).expect("foreground window must resolve");
            assert_eq!(id.hwnd, fg);
            assert!(id.process_id != 0);
        }
    }
}
