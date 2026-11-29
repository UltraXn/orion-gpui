//! Toast notification manager and Win32 topmost/noactivate shim (S4).
//!
//! Features:
//! - Manages visible toast popup windows using GPUI `WindowKind::PopUp`.
//! - Win32 shim: searches current process top-level window by title `OrionXn toast <id>`,
//!   applies `HWND_TOPMOST` with `SWP_NOACTIVATE` and sets `WS_EX_NOACTIVATE`.
//! - Computes work area using `MonitorFromPoint` + `GetMonitorInfoW(rcWork)` scaled to DPI.
//! - Hooks into `HudApprovalHub` and store pending actions so toast and HUD card share
//!   the exact same resolution path (`confirm_os_action` / `hub.resolve`) and dismiss together.
//! - Hooks into power cap alert rising edge with 5 min cooldown.
//! - Enforces `ArmGate` (600 ms) before button clicks are accepted.
//! - No Enter/Esc key shortcuts (window has no keyboard focus).
//! - Respects `--no-toasts` and `ORION_TOASTS=0`.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, App, AppContext, Bounds, Context, IntoElement, Point, Render, Size,
    TitlebarOptions, Window, WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind,
    WindowOptions, px,
};
use orion_config::i18n::I18n;
use orion_hud_toast::view::ToastActionCallback;
use orion_hud_toast::{
    ArmGate, Decision, MAX_VISIBLE_TOASTS, Rect as ToastRect, Size as ToastSizeGeo, Toast,
    ToastAction, ToastEvent, ToastId, ToastKind, ToastQueue, stack_layout,
};
use orion_os_actions::token_fingerprint;
use orion_protocol::telemetry::GpuTelemetry;
use orion_state::store::OrionHudStore;
use orion_theme::brand::BrandTokens;
use parking_lot::Mutex;

use crate::bridge::AppBridge;

pub use orion_hud_toast::{TOAST_HEIGHT, TOAST_WIDTH};
pub const TOAST_MARGIN: f32 = 16.0;
pub const TOAST_GAP: f32 = 8.0;

/// Win32 platform integration shim.
/// Result of revealing a freshly opened toast window (FIX-15 M-1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShimOutcome {
    /// Placed at the exact physical bounds and revealed without activation.
    Shown,
    /// Revealed, but placement failed (GPUI position kept).
    ShownUnplaced,
    /// The window could not be reached; the caller must close it and retry.
    NotFound,
}

#[cfg(windows)]
pub mod win32_toast {
    use tracing::{debug, warn};
    use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
    use windows::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DwmSetWindowAttribute,
    };
    use windows::Win32::Graphics::Gdi::{
        ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
    };
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GWL_EXSTYLE, GWL_STYLE, GetClientRect, GetWindowLongPtrW, GetWindowRect,
        GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, HWND_TOPMOST,
        SET_WINDOW_POS_FLAGS, SW_SHOWNOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
        SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos, ShowWindow, WS_BORDER,
        WS_CAPTION, WS_DLGFRAME, WS_EX_NOACTIVATE, WS_THICKFRAME,
    };
    use windows::core::BOOL;

    pub use super::ShimOutcome;
    use super::ToastRect;

    const REPOSITION_SWP_FLAGS: SET_WINDOW_POS_FLAGS =
        SET_WINDOW_POS_FLAGS(SWP_NOACTIVATE.0 | SWP_NOSIZE.0);
    const INITIAL_SWP_FLAGS: SET_WINDOW_POS_FLAGS =
        SET_WINDOW_POS_FLAGS(SWP_NOACTIVATE.0 | SWP_FRAMECHANGED.0);

    /// Physical pixel bounds for a Win32 toast window.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Win32WindowBounds {
        pub x: i32,
        pub y: i32,
        pub width: i32,
        pub height: i32,
    }

    /// Pure Win32 placement plan shared by production Win32 calls and headless tests (M9).
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Win32WindowPlan {
        pub bounds: Win32WindowBounds,
        pub preserve_size: bool,
        pub swp_flags: u32,
    }

    /// Tuple `(window_rect, client_origin, client_size)` returned by Win32 window queries.
    pub type WindowMetrics = ((i32, i32, i32, i32), (i32, i32), (i32, i32));
    /// Tuple `(window_rect, client_origin)` used when repositioning an existing toast window.
    pub type RepositionMetrics = ((i32, i32, i32, i32), (i32, i32));

    /// Computes initial outer physical bounds for a hidden toast window at DPI `scale`.
    pub fn plan_initial_window_bounds(
        geo: &ToastRect,
        scale: f32,
        metrics: Option<WindowMetrics>,
    ) -> Win32WindowPlan {
        let (x, y, width, height) = match metrics {
            Some((window_rect, client_origin, client_size)) => {
                compute_outer_rect_for_client(geo, scale, window_rect, client_origin, client_size)
            }
            None => logical_to_physical_rect(geo, scale),
        };
        Win32WindowPlan {
            bounds: Win32WindowBounds {
                x,
                y,
                width,
                height,
            },
            preserve_size: false,
            swp_flags: INITIAL_SWP_FLAGS.0,
        }
    }

    /// Computes physical reposition origin for an existing toast window at DPI `scale` (M9).
    pub fn plan_reposition_window(
        geo: &ToastRect,
        scale: f32,
        metrics: Option<RepositionMetrics>,
    ) -> Win32WindowPlan {
        let (x, y) = match metrics {
            Some((window_rect, client_origin)) => {
                compute_reposition_outer_origin(geo, scale, window_rect, client_origin)
            }
            None => {
                let (phys_x, phys_y, _, _) = logical_to_physical_rect(geo, scale);
                (phys_x, phys_y)
            }
        };
        Win32WindowPlan {
            bounds: Win32WindowBounds {
                x,
                y,
                width: 0,
                height: 0,
            },
            preserve_size: true,
            swp_flags: REPOSITION_SWP_FLAGS.0,
        }
    }

    /// Abstraction over Win32 HWND queries/positioning so tests exercise the exact
    /// production `apply_toast_window_styles` and `reposition_toast_window` paths (M9).
    pub trait Win32ToastHost {
        fn find_window(&self, title: &str) -> Result<usize, String>;
        fn apply_borderless_style(&self, _hwnd: usize) -> Result<(), String> {
            Ok(())
        }
        fn get_window_metrics(&self, hwnd: usize) -> Option<WindowMetrics>;
        fn apply_initial_pos(
            &self,
            hwnd: usize,
            bounds: Win32WindowBounds,
            swp_flags: u32,
        ) -> Result<(), String>;
        fn apply_reposition_pos(
            &self,
            hwnd: usize,
            bounds: Win32WindowBounds,
            swp_flags: u32,
        ) -> Result<(), String>;
        /// Reveals the (hidden) toast with `SW_SHOWNOACTIVATE` so it never steals focus.
        fn show_noactivate(&self, hwnd: usize) -> Result<(), String>;
    }

    struct RealWin32ToastHost;

    impl Win32ToastHost for RealWin32ToastHost {
        fn find_window(&self, title: &str) -> Result<usize, String> {
            let current_pid = unsafe { GetCurrentProcessId() };
            let mut data = EnumData {
                pid: current_pid,
                target_title: title,
                found_hwnd: None,
            };
            unsafe {
                let _ = EnumWindows(
                    Some(enum_windows_proc),
                    LPARAM(&mut data as *mut _ as isize),
                );
            }
            data.found_hwnd
                .map(|h| h.0 as usize)
                .ok_or_else(|| format!("Window '{title}' not found for PID {current_pid}"))
        }

        fn get_window_metrics(&self, hwnd: usize) -> Option<WindowMetrics> {
            let hwnd = HWND(hwnd as *mut core::ffi::c_void);
            let mut wr = RECT::default();
            let mut cr = RECT::default();
            let mut client_origin = POINT { x: 0, y: 0 };
            unsafe {
                let got_wr = GetWindowRect(hwnd, &mut wr).is_ok();
                let got_cr = GetClientRect(hwnd, &mut cr).is_ok();
                let got_pt = ClientToScreen(hwnd, &mut client_origin).as_bool();
                if got_wr && got_cr && got_pt {
                    Some((
                        (wr.left, wr.top, wr.right, wr.bottom),
                        (client_origin.x, client_origin.y),
                        (cr.right - cr.left, cr.bottom - cr.top),
                    ))
                } else {
                    None
                }
            }
        }

        fn apply_borderless_style(&self, hwnd: usize) -> Result<(), String> {
            let hwnd = HWND(hwnd as *mut core::ffi::c_void);
            unsafe {
                // S23d: Strip caption/thickframe/dlgframe while keeping WS_BORDER active so
                // Windows 11 DWM honors DWMWCP_ROUND with antialiased corners and native shadow,
                // while DWMWA_BORDER_COLOR = DWMWA_COLOR_NONE hides the outer stroke.
                let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
                let new_style = compute_borderless_rounded_style(style);
                let _ = SetWindowLongPtrW(hwnd, GWL_STYLE, new_style);

                let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                let new_ex_style = ex_style | (WS_EX_NOACTIVATE.0 as isize);
                let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_ex_style);

                // S23: Ask DWM for rounded corners and no outer window border (Windows 11).
                let corner_pref: u32 = 2; // DWMWCP_ROUND
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_WINDOW_CORNER_PREFERENCE,
                    &corner_pref as *const u32 as *const core::ffi::c_void,
                    std::mem::size_of::<u32>() as u32,
                );
                let border_none: u32 = 0xFFFF_FFFE; // DWMWA_COLOR_NONE
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_BORDER_COLOR,
                    &border_none as *const u32 as *const core::ffi::c_void,
                    std::mem::size_of::<u32>() as u32,
                );

                // S24b: Commit the borderless style frame before measuring client vs window metrics
                // so thick-frame/titlebar insets don't inflate initial size calculations.
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
            Ok(())
        }

        fn apply_initial_pos(
            &self,
            hwnd: usize,
            bounds: Win32WindowBounds,
            swp_flags: u32,
        ) -> Result<(), String> {
            let hwnd = HWND(hwnd as *mut core::ffi::c_void);
            unsafe {
                SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    bounds.x,
                    bounds.y,
                    bounds.width,
                    bounds.height,
                    SET_WINDOW_POS_FLAGS(swp_flags | SWP_FRAMECHANGED.0),
                )
                .map_err(|e| format!("SetWindowPos HWND_TOPMOST failed: {e}"))?;
            }
            Ok(())
        }

        fn show_noactivate(&self, hwnd: usize) -> Result<(), String> {
            let hwnd = HWND(hwnd as *mut core::ffi::c_void);
            // F11-4: the window opens hidden (show: false); reveal it without activation.
            // `ShowWindow` returns the previous visibility, not an error.
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
            Ok(())
        }

        fn apply_reposition_pos(
            &self,
            hwnd: usize,
            bounds: Win32WindowBounds,
            swp_flags: u32,
        ) -> Result<(), String> {
            let hwnd = HWND(hwnd as *mut core::ffi::c_void);
            unsafe {
                SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    bounds.x,
                    bounds.y,
                    bounds.width,
                    bounds.height,
                    SET_WINDOW_POS_FLAGS(swp_flags),
                )
                .map_err(|e| format!("SetWindowPos reposition failed: {e}"))?;
            }
            Ok(())
        }
    }

    /// Computes the borderless-yet-DWM-roundable Win32 `GWL_STYLE` for floating toasts (`S23d`):
    /// removes `WS_CAPTION | WS_THICKFRAME | WS_DLGFRAME` and enforces `WS_BORDER` so Windows 11
    /// DWM applies `DWMWCP_ROUND` (`2`) while `DWMWA_BORDER_COLOR = DWMWA_COLOR_NONE` hides the stroke.
    pub const fn compute_borderless_rounded_style(current_style: isize) -> isize {
        let strip_mask = (WS_CAPTION.0 | WS_THICKFRAME.0 | WS_DLGFRAME.0) as isize;
        (current_style & !strip_mask) | (WS_BORDER.0 as isize)
    }

    /// Reports whether the Win32 reposition flags keep the existing outer window size
    /// (`SWP_NOSIZE`) and avoid stealing focus (`SWP_NOACTIVATE`) (F11-2).
    pub const fn reposition_swp_flags_preserve_size() -> bool {
        (REPOSITION_SWP_FLAGS.0 & SWP_NOSIZE.0) != 0
            && (REPOSITION_SWP_FLAGS.0 & SWP_NOACTIVATE.0) != 0
    }

    struct EnumData<'a> {
        pid: u32,
        target_title: &'a str,
        found_hwnd: Option<HWND>,
    }

    unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let data = unsafe { &mut *(lparam.0 as *mut EnumData) };
        let mut window_pid = 0u32;
        unsafe {
            let _ = GetWindowThreadProcessId(hwnd, Some(&mut window_pid));
        }
        if window_pid == data.pid {
            let len = unsafe { GetWindowTextLengthW(hwnd) };
            if len > 0 {
                let mut buf = vec![0u16; (len + 1) as usize];
                let copied = unsafe { GetWindowTextW(hwnd, &mut buf) };
                if copied > 0 {
                    let text = String::from_utf16_lossy(&buf[..copied as usize]);
                    if text == data.target_title {
                        data.found_hwnd = Some(hwnd);
                        return BOOL(0);
                    }
                }
            }
        }
        BOOL(1)
    }

    /// Places a freshly opened (hidden) toast via `host` and ALWAYS reveals it when the
    /// window exists (FIX-15 M-1): a toast that stays hidden would auto-deny an approval
    /// Nero never saw. `NotFound` tells the caller to close the window and retry.
    pub fn apply_toast_shim_with(
        title: &str,
        geo: &ToastRect,
        scale: f32,
        host: &dyn Win32ToastHost,
    ) -> ShimOutcome {
        let Ok(hwnd) = host.find_window(title) else {
            return ShimOutcome::NotFound;
        };
        // Cosmetic only: a failed borderless style must never keep the toast hidden.
        let styled = host.apply_borderless_style(hwnd);
        let metrics = host.get_window_metrics(hwnd);
        let plan = plan_initial_window_bounds(geo, scale, metrics);
        let placed = host.apply_initial_pos(hwnd, plan.bounds, plan.swp_flags);
        if host.show_noactivate(hwnd).is_err() {
            return ShimOutcome::NotFound;
        }
        if placed.is_ok() && styled.is_ok() {
            ShimOutcome::Shown
        } else {
            ShimOutcome::ShownUnplaced
        }
    }

    /// Converts logical pixels to physical pixels for Win32 API calls.
    pub fn logical_to_physical_rect(geo: &ToastRect, scale: f32) -> (i32, i32, i32, i32) {
        (
            (geo.x * scale).round() as i32,
            (geo.y * scale).round() as i32,
            (geo.width * scale).round() as i32,
            (geo.height * scale).round() as i32,
        )
    }

    /// Computes the full outer Win32 `(x, y, width, height)` in physical pixels needed so the
    /// client area matches `geo` at DPI `scale`, preserving the window's DWM non-client frame.
    pub fn compute_outer_rect_for_client(
        geo: &ToastRect,
        scale: f32,
        current_window_rect: (i32, i32, i32, i32),
        current_client_origin: (i32, i32),
        current_client_size: (i32, i32),
    ) -> (i32, i32, i32, i32) {
        let (target_x, target_y, target_w, target_h) = logical_to_physical_rect(geo, scale);
        let frame_dx = current_window_rect.0 - current_client_origin.0;
        let frame_dy = current_window_rect.1 - current_client_origin.1;
        let current_outer_w = current_window_rect.2 - current_window_rect.0;
        let current_outer_h = current_window_rect.3 - current_window_rect.1;
        let frame_w = (current_outer_w - current_client_size.0).max(0);
        let frame_h = (current_outer_h - current_client_size.1).max(0);
        (
            target_x + frame_dx,
            target_y + frame_dy,
            target_w + frame_w,
            target_h + frame_h,
        )
    }

    /// Computes the outer Win32 window `(x, y)` in physical pixels needed to place the
    /// client area at `geo`'s `(x, y)` (in logical pixels) while preserving the current
    /// invisible DWM frame offset (F11-2, R11-3).
    pub fn compute_reposition_outer_origin(
        geo: &ToastRect,
        scale: f32,
        current_window_rect: (i32, i32, i32, i32),
        current_client_origin: (i32, i32),
    ) -> (i32, i32) {
        let (target_client_x, target_client_y, _, _) = logical_to_physical_rect(geo, scale);
        let frame_dx = current_window_rect.0 - current_client_origin.0;
        let frame_dy = current_window_rect.1 - current_client_origin.1;
        (target_client_x + frame_dx, target_client_y + frame_dy)
    }

    /// Queries the working area (excluding taskbar) and effective DPI scale of the primary monitor.
    pub fn get_work_area_and_scale() -> Option<(ToastRect, f32)> {
        unsafe {
            let pt = POINT { x: 0, y: 0 };
            let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
            if hmon.is_invalid() {
                return None;
            }

            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                rcMonitor: RECT::default(),
                rcWork: RECT::default(),
                dwFlags: 0,
            };
            if !GetMonitorInfoW(hmon, &mut mi).as_bool() {
                return None;
            }

            let mut dpi_x = 96u32;
            let mut dpi_y = 96u32;
            let scale = if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_ok()
                && dpi_x > 0
            {
                dpi_x as f32 / 96.0
            } else {
                1.0
            };

            let work_rect = mi.rcWork;
            let width = (work_rect.right - work_rect.left) as f32 / scale;
            let height = (work_rect.bottom - work_rect.top) as f32 / scale;
            let x = work_rect.left as f32 / scale;
            let y = work_rect.top as f32 / scale;

            Some((
                ToastRect {
                    x,
                    y,
                    width,
                    height,
                },
                scale,
            ))
        }
    }

    /// Queries the working area (excluding taskbar) of the primary monitor, scaled by DPI.
    pub fn get_work_area() -> Option<ToastRect> {
        get_work_area_and_scale().map(|(r, _)| r)
    }

    /// Finds the toast window of this process, sets `WS_EX_NOACTIVATE` + `HWND_TOPMOST`,
    /// applies exact physical bounds (GPUI 0.2.2 skips placement when `show: false`) and
    /// reveals it with `SW_SHOWNOACTIVATE`. Every failure is logged (FIX-15 M-1).
    pub fn apply_toast_shim_safe(title: &str, geo: &ToastRect, scale: f32) -> ShimOutcome {
        let outcome = apply_toast_shim_with(title, geo, scale, &RealWin32ToastHost);
        match outcome {
            ShimOutcome::Shown => debug!("Applied Win32 topmost/noactivate shim to '{title}'"),
            ShimOutcome::ShownUnplaced => {
                warn!("Win32 toast shim could not place '{title}'; shown at the GPUI position")
            }
            ShimOutcome::NotFound => {
                warn!("Win32 toast window '{title}' not found; closing it to retry")
            }
        }
        outcome
    }

    /// Repositions an existing toast window via the given [`Win32ToastHost`].
    pub fn reposition_toast_window_with(
        title: &str,
        geo: &ToastRect,
        scale: f32,
        host: &dyn Win32ToastHost,
    ) -> Result<(), String> {
        let hwnd = host.find_window(title)?;
        let metrics = host
            .get_window_metrics(hwnd)
            .map(|(wr, origin, _)| (wr, origin));
        let plan = plan_reposition_window(geo, scale, metrics);
        host.apply_reposition_pos(hwnd, plan.bounds, plan.swp_flags)
    }

    /// Repositions an existing toast window to a new slot in physical pixels without
    /// altering its outer size (`SWP_NOSIZE`), preserving the DWM frame offset (F11-2, R11-3).
    pub fn reposition_toast_window(title: &str, geo: &ToastRect, scale: f32) -> Result<(), String> {
        reposition_toast_window_with(title, geo, scale, &RealWin32ToastHost)
    }

    /// Repositions an existing toast window safely.
    pub fn reposition_toast_safe(title: &str, geo: &ToastRect, scale: f32) {
        if let Err(e) = reposition_toast_window(title, geo, scale) {
            debug!("Could not reposition toast window '{title}': {e}");
        }
    }
}

#[cfg(not(windows))]
pub mod win32_toast {
    pub use super::ShimOutcome;
    use super::ToastRect;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Win32WindowBounds {
        pub x: i32,
        pub y: i32,
        pub width: i32,
        pub height: i32,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Win32WindowPlan {
        pub bounds: Win32WindowBounds,
        pub preserve_size: bool,
        pub swp_flags: u32,
    }

    pub type WindowMetrics = ((i32, i32, i32, i32), (i32, i32), (i32, i32));
    pub type RepositionMetrics = ((i32, i32, i32, i32), (i32, i32));

    pub fn plan_initial_window_bounds(
        geo: &ToastRect,
        scale: f32,
        metrics: Option<WindowMetrics>,
    ) -> Win32WindowPlan {
        let (x, y, width, height) = match metrics {
            Some((window_rect, client_origin, client_size)) => {
                compute_outer_rect_for_client(geo, scale, window_rect, client_origin, client_size)
            }
            None => logical_to_physical_rect(geo, scale),
        };
        Win32WindowPlan {
            bounds: Win32WindowBounds {
                x,
                y,
                width,
                height,
            },
            preserve_size: false,
            swp_flags: 0,
        }
    }

    pub fn plan_reposition_window(
        geo: &ToastRect,
        scale: f32,
        metrics: Option<RepositionMetrics>,
    ) -> Win32WindowPlan {
        let (x, y) = match metrics {
            Some((window_rect, client_origin)) => {
                compute_reposition_outer_origin(geo, scale, window_rect, client_origin)
            }
            None => {
                let (phys_x, phys_y, _, _) = logical_to_physical_rect(geo, scale);
                (phys_x, phys_y)
            }
        };
        Win32WindowPlan {
            bounds: Win32WindowBounds {
                x,
                y,
                width: 0,
                height: 0,
            },
            preserve_size: true,
            swp_flags: 0,
        }
    }

    pub fn logical_to_physical_rect(geo: &ToastRect, scale: f32) -> (i32, i32, i32, i32) {
        (
            (geo.x * scale).round() as i32,
            (geo.y * scale).round() as i32,
            (geo.width * scale).round() as i32,
            (geo.height * scale).round() as i32,
        )
    }

    pub fn compute_reposition_outer_origin(
        geo: &ToastRect,
        scale: f32,
        current_window_rect: (i32, i32, i32, i32),
        current_client_origin: (i32, i32),
    ) -> (i32, i32) {
        let (target_client_x, target_client_y, _, _) = logical_to_physical_rect(geo, scale);
        let frame_dx = current_window_rect.0 - current_client_origin.0;
        let frame_dy = current_window_rect.1 - current_client_origin.1;
        (target_client_x + frame_dx, target_client_y + frame_dy)
    }

    pub fn compute_outer_rect_for_client(
        geo: &ToastRect,
        scale: f32,
        current_window_rect: (i32, i32, i32, i32),
        current_client_origin: (i32, i32),
        current_client_size: (i32, i32),
    ) -> (i32, i32, i32, i32) {
        let (target_x, target_y, target_w, target_h) = logical_to_physical_rect(geo, scale);
        let frame_dx = current_window_rect.0 - current_client_origin.0;
        let frame_dy = current_window_rect.1 - current_client_origin.1;
        let current_outer_w = current_window_rect.2 - current_window_rect.0;
        let current_outer_h = current_window_rect.3 - current_window_rect.1;
        let frame_w = (current_outer_w - current_client_size.0).max(0);
        let frame_h = (current_outer_h - current_client_size.1).max(0);
        (
            target_x + frame_dx,
            target_y + frame_dy,
            target_w + frame_w,
            target_h + frame_h,
        )
    }

    pub fn get_work_area() -> Option<ToastRect> {
        None
    }

    pub fn get_work_area_and_scale() -> Option<(ToastRect, f32)> {
        None
    }

    pub fn apply_toast_shim_safe(_title: &str, _geo: &ToastRect, _scale: f32) -> ShimOutcome {
        ShimOutcome::Shown
    }

    pub fn reposition_toast_safe(_title: &str, _geo: &ToastRect, _scale: f32) {}
}

/// GPUI View wrapper for individual toast notification window.
pub struct ToastWindowView {
    pub toast: Toast,
    pub i18n: I18n,
    pub brand: BrandTokens,
    pub arm_gate: Rc<Cell<ArmGate>>,
    pub on_action: Option<ToastActionCallback>,
    /// Set once the first frame has been rendered (the arm gate restarts there, FIX-15 M-3).
    pub first_frame_rendered: bool,
}

impl ToastWindowView {
    pub fn new(
        toast: Toast,
        i18n: I18n,
        brand: BrandTokens,
        arm_gate: Rc<Cell<ArmGate>>,
        on_action: Option<ToastActionCallback>,
        cx: &mut Context<Self>,
    ) -> Self {
        // T-3 / F11-5 / R11-4: Repaint at ~60fps during entrance & arming, drop to ~5fps for
        // steady TTL countdown, and exit cleanly once repaint is no longer needed.
        cx.spawn(async move |this, cx| {
            let mut next_delay = Duration::from_millis(16);
            loop {
                cx.background_executor().timer(next_delay).await;
                let maybe_next = this
                    .update(&mut *cx, |view, cx| {
                        let now = Instant::now();
                        if view.should_repaint(now) {
                            cx.notify();
                        }
                        view.next_repaint_delay(now)
                    })
                    .ok()
                    .flatten();
                match maybe_next {
                    Some(delay) => next_delay = delay,
                    None => break,
                }
            }
        })
        .detach();

        Self {
            toast,
            i18n,
            brand,
            arm_gate,
            on_action,
            first_frame_rendered: false,
        }
    }

    pub fn should_repaint(&self, now: Instant) -> bool {
        self.next_repaint_delay(now).is_some()
    }

    /// Applies an updated [`I18n`] locale (and optional re-translated `OsApproval.process`)
    /// to a live toast view in place.
    pub fn apply_locale(&mut self, i18n: I18n, updated_process: Option<String>) {
        self.i18n = i18n;
        if let (ToastKind::OsApproval { process, .. }, Some(new_process)) =
            (&mut self.toast.kind, updated_process)
        {
            *process = new_process;
        }
    }

    /// Applies an updated [`BrandTokens`] palette to a live toast view in place (`S18`).
    pub fn apply_brand(&mut self, brand: BrandTokens) {
        self.brand = brand;
    }

    /// Computes the next repaint cadence (F11-5 / R11-4):
    /// - 16 ms (~60 fps) while animating entrance (< 250 ms) or armed delay (< 600 ms).
    /// - 200 ms (~5 fps) during steady TTL progress bar countdown.
    /// - `None` once entrance, arming, and TTL have all completed (exits repaint loop).
    pub fn next_repaint_delay(&self, now: Instant) -> Option<Duration> {
        let animating = now
            .saturating_duration_since(self.toast.created_at)
            .as_secs_f32()
            < 0.25;
        let unconfirmed = !self.arm_gate.get().is_armed_at(now);
        if animating || unconfirmed {
            return Some(Duration::from_millis(16));
        }

        let ttl = self.toast.kind.default_ttl();
        let ttl_active = now.saturating_duration_since(self.toast.created_at) < ttl;
        if ttl_active {
            Some(Duration::from_millis(200))
        } else {
            None
        }
    }
}

impl Render for ToastWindowView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        if !self.first_frame_rendered {
            // FIX-15 M-3: count the 600 ms from the first painted frame, not from
            // `open_window` (a cold swapchain can take longer than the gate to appear).
            self.first_frame_rendered = true;
            self.arm_gate.set(ArmGate::default_at(now));
        }
        orion_hud_toast::view::render_toast(
            &self.toast,
            &self.i18n,
            &self.brand,
            &self.arm_gate,
            now,
            self.on_action.as_ref(),
        )
    }
}

/// Work area (logical px) and DPI scale of the monitor that hosts toasts.
pub type WorkAreaFn = Rc<dyn Fn() -> Option<(ToastRect, f32)>>;
/// Places and reveals a freshly opened toast window `(title, geo, scale)`.
pub type RevealFn = Rc<dyn Fn(&str, &ToastRect, f32) -> ShimOutcome>;
/// Moves a living toast window to a new slot `(title, geo, scale)`.
pub type RepositionFn = Rc<dyn Fn(&str, &ToastRect, f32)>;

/// Platform side effects of [`ToastManager::sync_windows`], injectable so tests drive the
/// production window path without Win32 (FIX-15 H-3 / M9 call sites).
#[derive(Clone)]
pub struct ToastPlatformHooks {
    pub work_area_and_scale: WorkAreaFn,
    pub reveal: RevealFn,
    pub reposition: RepositionFn,
}

impl Default for ToastPlatformHooks {
    fn default() -> Self {
        Self {
            work_area_and_scale: Rc::new(win32_toast::get_work_area_and_scale),
            reveal: Rc::new(win32_toast::apply_toast_shim_safe),
            reposition: Rc::new(win32_toast::reposition_toast_safe),
        }
    }
}

/// High-level Toast Notification Manager orchestrating toast state, approvals, and windows.
pub struct ToastManager {
    queue: ToastQueue,
    enabled: bool,
    approval_ttl: Duration,
    last_power_cap_alert: bool,
    token_to_toast: HashMap<String, ToastId>,
    toast_to_token: HashMap<ToastId, String>,
    arm_gates: HashMap<ToastId, Rc<Cell<ArmGate>>>,
    visible_windows: HashMap<ToastId, WindowHandle<ToastWindowView>>,
    window_geometries: HashMap<ToastId, ToastRect>,
    pending_dismissals: Arc<Mutex<Vec<ToastId>>>,
    suppressed_tokens: HashSet<String>,
    platform: ToastPlatformHooks,
}

impl std::fmt::Debug for ToastManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToastManager")
            .field("queue", &self.queue)
            .field("enabled", &self.enabled)
            .field("last_power_cap_alert", &self.last_power_cap_alert)
            .field("tokens", &"[REDACTED]")
            .field("arm_gates_count", &self.arm_gates.len())
            .field("visible_windows_count", &self.visible_windows.len())
            .field("window_geometries", &self.window_geometries)
            .finish()
    }
}

impl std::fmt::Display for ToastManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "ToastManager(enabled={}, visible={}, waiting={}, tokens=[REDACTED])",
            self.enabled,
            self.queue.visible().len(),
            self.queue.waiting_count()
        )
    }
}

impl ToastManager {
    /// Creates a new ToastManager.
    pub fn new(enabled: bool) -> Self {
        Self {
            queue: ToastQueue::new(),
            enabled,
            approval_ttl: crate::os_approval::MAX_APPROVAL_WAIT,
            last_power_cap_alert: false,
            token_to_toast: HashMap::new(),
            toast_to_token: HashMap::new(),
            arm_gates: HashMap::new(),
            visible_windows: HashMap::new(),
            window_geometries: HashMap::new(),
            pending_dismissals: Arc::new(Mutex::new(Vec::new())),
            suppressed_tokens: HashSet::new(),
            platform: ToastPlatformHooks::default(),
        }
    }

    /// Replaces the platform hooks (tests and non-Win32 hosts).
    pub fn with_platform(mut self, platform: ToastPlatformHooks) -> Self {
        self.platform = platform;
        self
    }

    /// Configures the effective OS approval TTL to match `HudApprovalHub::timeout()` (R11-7).
    pub fn with_approval_ttl(mut self, ttl: Duration) -> Self {
        self.approval_ttl = ttl.min(crate::os_approval::MAX_APPROVAL_WAIT);
        self
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn queue(&self) -> &ToastQueue {
        &self.queue
    }

    pub fn queue_mut(&mut self) -> &mut ToastQueue {
        &mut self.queue
    }

    /// Drains any dismissals requested by GPUI window callbacks (✕ or ViewInHud).
    pub fn drain_pending_dismissals(&mut self, now: Instant) {
        let dismissed: Vec<ToastId> = {
            if let Some(mut lock) = self.pending_dismissals.try_lock() {
                lock.drain(..).collect()
            } else {
                Vec::new()
            }
        };
        for id in dismissed {
            self.dismiss_toast(id, now);
        }
    }

    /// Dismisses a toast from queue and tracked maps cleanly without emitting fake Deny,
    /// and marks the token as suppressed so bridge sync will not resurrect it.
    pub fn dismiss_toast(&mut self, id: ToastId, now: Instant) {
        if let Some(token) = self.toast_to_token.remove(&id) {
            self.token_to_toast.remove(&token);
            self.suppressed_tokens.insert(token);
        }
        self.arm_gates.remove(&id);
        self.window_geometries.remove(&id);
        self.visible_windows.remove(&id);
        self.queue.dismiss(id, now);
    }

    /// Synchronizes pending OS actions from the reactive store into toast notifications.
    ///
    /// - Adds new pending actions as `ToastKind::OsApproval`.
    /// - Dismisses toasts whose pending actions were resolved or removed in the HUD.
    pub fn sync_pending_actions(
        &mut self,
        store: &OrionHudStore,
        i18n: &I18n,
        now: Instant,
    ) -> Vec<ToastId> {
        if !self.enabled {
            return Vec::new();
        }

        self.drain_pending_dismissals(now);

        let snapshot = store.snapshot();
        let mut added_ids = Vec::new();

        // 1. Add new pending approvals
        for pending in &snapshot.pending_actions {
            if !self
                .token_to_toast
                .contains_key(&pending.confirmation_token)
                && !self.suppressed_tokens.contains(&pending.confirmation_token)
            {
                let fingerprint = toast_safe_token_tag(&pending.confirmation_token);
                let raw_process = orion_hud_tools::confirmation_action_desc(&pending.action, i18n);
                let process = sanitize_toast_text(&raw_process, &pending.confirmation_token);
                let action_summary =
                    sanitize_toast_text(pending.message.trim(), &pending.confirmation_token);

                // T-7 / R11-7: Compute remaining TTL using the shared fail-closed formula
                // anchored to pending.timestamp and the effective hub/policy timeout.
                let now_epoch_secs = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs_f64();
                let ttl_secs = self.approval_ttl.as_secs_f64();
                let ttl_state =
                    orion_state::remaining_ttl(pending.timestamp, now_epoch_secs, ttl_secs);
                let remaining_ttl = if ttl_state.expired {
                    Duration::from_millis(50)
                } else {
                    let exact_secs = (ttl_secs - (now_epoch_secs - pending.timestamp).max(0.0))
                        .clamp(0.05, ttl_secs);
                    Duration::from_secs_f64(exact_secs)
                };

                let toast = Toast::new_at(
                    ToastKind::OsApproval {
                        token_fingerprint: fingerprint,
                        action_summary,
                        process,
                        ttl: remaining_ttl,
                    },
                    now,
                );
                let id = toast.id;
                if self.queue.push(toast, now) {
                    self.token_to_toast
                        .insert(pending.confirmation_token.clone(), id);
                    self.toast_to_token
                        .insert(id, pending.confirmation_token.clone());
                    added_ids.push(id);
                }
            }
        }

        // 2. Dismiss toasts that were resolved/removed from HUD store
        let current_tokens: Vec<String> = snapshot
            .pending_actions
            .iter()
            .map(|a| a.confirmation_token.clone())
            .collect();

        let removed_tokens: Vec<String> = self
            .token_to_toast
            .keys()
            .filter(|tok| !current_tokens.contains(tok))
            .cloned()
            .collect();

        for tok in removed_tokens {
            if let Some(id) = self.token_to_toast.remove(&tok) {
                self.toast_to_token.remove(&id);
                self.arm_gates.remove(&id);
                self.window_geometries.remove(&id);
                self.queue.dismiss(id, now);
            }
        }

        // Clean up suppressed tokens that are no longer in the HUD store
        self.suppressed_tokens
            .retain(|tok| current_tokens.contains(tok));

        added_ids
    }

    /// Synchronizes telemetry to trigger power spike alerts on the rising edge of `power_cap_alert`.
    pub fn sync_power_spike(&mut self, telemetry: &GpuTelemetry, now: Instant) -> Option<ToastId> {
        if !self.enabled {
            return None;
        }

        let is_alert = telemetry.power_cap_alert;
        let rising_edge = is_alert && !self.last_power_cap_alert;
        self.last_power_cap_alert = is_alert;

        if rising_edge {
            let gpu = if telemetry.gpu_name.trim().is_empty() {
                None
            } else {
                Some(telemetry.gpu_name.clone())
            };
            let toast = Toast::new_at(
                ToastKind::PowerSpike {
                    watts: telemetry.power_draw_w,
                    cap_w: telemetry.psu_safe_cap_w,
                    gpu_name: gpu,
                },
                now,
            );
            let id = toast.id;
            if self.queue.push(toast, now) {
                return Some(id);
            }
        }
        None
    }

    /// Executes the single production window-action dispatch path gated by the shared `ArmGate`
    /// (identical to `view.rs` + `sync_windows`, F11-3).
    pub fn invoke_real_window_action(
        &self,
        toast_id: ToastId,
        action: ToastAction,
        click_time: Instant,
        bridge: &AppBridge,
    ) -> Option<ToastWindowActionOutcome> {
        let gate = self.arm_gates.get(&toast_id)?;
        // Fail-closed: a toast no longer tracked by the queue cannot dispatch anything.
        let toast = self
            .queue
            .visible()
            .iter()
            .chain(self.queue.waiting())
            .find(|t| t.id == toast_id)?;
        let token = self.toast_to_token.get(&toast_id).map(String::as_str);
        let mut outcome = None;
        let ran = orion_hud_toast::dispatch_guarded_toast_action(
            gate,
            click_time,
            toast,
            action,
            |id, act| {
                outcome = Some(dispatch_toast_window_action(
                    id,
                    act,
                    token,
                    bridge,
                    &self.pending_dismissals,
                ));
            },
        );
        if ran { outcome } else { None }
    }

    /// Ticks TTL expiration using the bridge: expired approval toasts fail-closed via `confirm_os_action`.
    pub fn tick_and_resolve_expired(
        &mut self,
        bridge: &AppBridge,
        now: Instant,
    ) -> Vec<ToastEvent> {
        self.drain_pending_dismissals(now);
        let events = self.queue.tick_at(now);
        for event in &events {
            if let ToastEvent::Expired { id, decision } = event {
                if let Some(token) = self.toast_to_token.remove(id) {
                    self.token_to_toast.remove(&token);
                    if *decision == Some(Decision::Deny) {
                        bridge.confirm_os_action(token, false);
                    }
                }
                self.arm_gates.remove(id);
                self.window_geometries.remove(id);
            }
        }
        events
    }

    /// Returns the active ArmGate for a toast, if initialized.
    pub fn arm_gate(&self, id: ToastId) -> Option<ArmGate> {
        self.arm_gates.get(&id).map(|c| c.get())
    }

    /// Returns a clone of the shared Rc<Cell<ArmGate>> for a toast, if initialized.
    pub fn shared_arm_gate(&self, id: ToastId) -> Option<Rc<Cell<ArmGate>>> {
        self.arm_gates.get(&id).cloned()
    }

    /// Returns the active window geometry (slot) for a visible toast.
    pub fn window_geometry(&self, id: ToastId) -> Option<&ToastRect> {
        self.window_geometries.get(&id)
    }

    /// Returns all tracked window geometries.
    pub fn window_geometries(&self) -> &HashMap<ToastId, ToastRect> {
        &self.window_geometries
    }

    /// Synchronizes window geometries and arm gates according to `queue.visible()`.
    ///
    /// - New visible toasts are assigned their stack layout slot and get an `ArmGate::default_at(now)`.
    /// - Living toasts whose slot changes (e.g. after resolving slot 0) are moved to the new slot and re-armed at `now`.
    /// - Living toasts whose slot didn't change retain their geometry and active `ArmGate`.
    /// - Returns a list of `(toast_id, new_geometry, is_new_or_moved)`.
    pub fn sync_slots(
        &mut self,
        work_area: ToastRect,
        now: Instant,
    ) -> Vec<(ToastId, ToastRect, bool)> {
        // R11-6: Never keep more toasts in `visible` than physically fit in `work_area`.
        let max_fitting = stack_layout(
            work_area,
            ToastSizeGeo {
                width: TOAST_WIDTH,
                height: TOAST_HEIGHT,
            },
            TOAST_MARGIN,
            TOAST_GAP,
            MAX_VISIBLE_TOASTS,
        )
        .len();
        self.queue.clamp_visible_to(max_fitting);

        let visible_toasts = self.queue.visible().to_vec();
        let visible_ids: Vec<ToastId> = visible_toasts.iter().map(|t| t.id).collect();

        // 1. Clean up geometries and arm gates for dismissed toasts
        self.window_geometries
            .retain(|id, _| visible_ids.contains(id));
        self.arm_gates.retain(|id, _| visible_ids.contains(id));

        if visible_toasts.is_empty() {
            return Vec::new();
        }

        let rects = stack_layout(
            work_area,
            ToastSizeGeo {
                width: TOAST_WIDTH,
                height: TOAST_HEIGHT,
            },
            TOAST_MARGIN,
            TOAST_GAP,
            visible_toasts.len(),
        );

        let mut results = Vec::new();

        for (idx, toast) in visible_toasts.into_iter().enumerate() {
            if idx >= rects.len() {
                break;
            }
            let geo = rects[idx];
            let prev_geo = self.window_geometries.get(&toast.id).copied();

            let changed = match prev_geo {
                None => {
                    // Newly opened toast: initialize ArmGate at now
                    self.arm_gates
                        .insert(toast.id, Rc::new(Cell::new(ArmGate::default_at(now))));
                    self.window_geometries.insert(toast.id, geo);
                    true
                }
                Some(old_geo) if old_geo != geo => {
                    // Living toast moved slots: update geometry and rearm at now
                    if let Some(gate) = self.arm_gates.get(&toast.id) {
                        gate.set(ArmGate::default_at(now));
                    } else {
                        self.arm_gates
                            .insert(toast.id, Rc::new(Cell::new(ArmGate::default_at(now))));
                    }
                    self.window_geometries.insert(toast.id, geo);
                    true
                }
                _ => false,
            };

            results.push((toast.id, geo, changed));
        }

        results
    }

    /// Synchronizes GPUI popup windows to match `queue.visible()`.
    pub fn sync_windows(
        &mut self,
        cx: &mut App,
        i18n: &I18n,
        brand: &BrandTokens,
        bridge: &Arc<AppBridge>,
        main_window: Option<AnyWindowHandle>,
        now: Instant,
    ) {
        if !self.enabled {
            self.close_all_windows(cx);
            return;
        }

        self.drain_pending_dismissals(now);

        let visible_toasts = self.queue.visible().to_vec();
        let visible_ids: Vec<ToastId> = visible_toasts.iter().map(|t| t.id).collect();

        // 1. Close windows for toasts that are no longer visible
        let to_remove: Vec<ToastId> = self
            .visible_windows
            .keys()
            .filter(|id| !visible_ids.contains(id))
            .copied()
            .collect();

        for id in to_remove {
            if let Some(win) = self.visible_windows.remove(&id) {
                let _ = win.update(cx, |_, window, _| {
                    window.remove_window();
                });
            }
        }

        if visible_toasts.is_empty() {
            return;
        }

        // 2. Compute stack layout positions and synchronize slots/re-arming
        let (work_area, scale) = (self.platform.work_area_and_scale)().unwrap_or((
            ToastRect {
                x: 0.0,
                y: 0.0,
                width: 1920.0,
                height: 1080.0,
            },
            1.0,
        ));

        let slot_updates = self.sync_slots(work_area, now);

        for (toast_id, geo, is_new_or_moved) in slot_updates {
            let window_title = format!("OrionXn toast {}", toast_id.0);

            if let Some(_win) = self.visible_windows.get(&toast_id) {
                // Living window: if slot changed, reposition
                if is_new_or_moved {
                    (self.platform.reposition)(&window_title, &geo, scale);
                }
            } else {
                let Some(toast) = visible_toasts.iter().find(|t| t.id == toast_id).cloned() else {
                    continue;
                };

                let toast_clone = toast.clone();
                let i18n_clone = *i18n;
                let brand_clone = *brand;
                let gate = self
                    .arm_gates
                    .get(&toast_id)
                    .cloned()
                    .unwrap_or_else(|| Rc::new(Cell::new(ArmGate::default_at(now))));
                // R11-6: Always arm from the actual window-open timestamp (protects open_window retries).
                gate.set(ArmGate::default_at(now));

                let bridge_action = Arc::clone(bridge);
                let main_win_ref = main_window;
                let toast_id_copy = toast_id;
                let token_for_action = self.toast_to_token.get(&toast_id).cloned();
                let pending_dismissals = Arc::clone(&self.pending_dismissals);

                let on_action: ToastActionCallback = Rc::new(move |_id, action, window, cx| {
                    let outcome = dispatch_toast_window_action(
                        toast_id_copy,
                        action,
                        token_for_action.as_deref(),
                        &bridge_action,
                        &pending_dismissals,
                    );
                    if outcome.activate_main_window
                        && let Some(main) = main_win_ref
                    {
                        if let Some(typed_main) = main.downcast::<crate::app::OrionHudApp>() {
                            let _ = typed_main.update(cx, |app, win, cx| {
                                app.restore_from_tray(win, cx);
                            });
                        } else {
                            let _ = main.update(cx, |_, win, _| {
                                win.activate_window();
                            });
                        }
                    }
                    if outcome.close_toast_window {
                        window.remove_window();
                    }
                });

                let options = make_toast_window_options(&geo, toast_id_copy);

                if let Ok(handle) = cx.open_window(options, move |_window, cx| {
                    cx.new(|cx| {
                        ToastWindowView::new(
                            toast_clone,
                            i18n_clone,
                            brand_clone,
                            gate,
                            Some(on_action),
                            cx,
                        )
                    })
                }) {
                    match (self.platform.reveal)(&window_title, &geo, scale) {
                        // Hidden window we cannot reach: close it; the next sync reopens it
                        // with a fresh ArmGate.
                        ShimOutcome::NotFound => {
                            let _ = handle.update(cx, |_, window, _| window.remove_window());
                        }
                        _ => {
                            self.visible_windows.insert(toast_id, handle);
                        }
                    }
                }
            }
        }
    }

    /// Updates `I18n` on all open [`ToastWindowView`] popup windows immediately when locale toggles.
    pub fn update_locale(&mut self, cx: &mut App, store: &OrionHudStore, i18n: I18n) {
        if self.visible_windows.is_empty() {
            return;
        }
        let snapshot = store.snapshot();
        for (&toast_id, win) in &self.visible_windows {
            let updated_process = self.toast_to_token.get(&toast_id).and_then(|token| {
                snapshot
                    .pending_actions
                    .iter()
                    .find(|p| &p.confirmation_token == token)
                    .map(|p| {
                        let raw = orion_hud_tools::confirmation_action_desc(&p.action, &i18n);
                        sanitize_toast_text(&raw, &p.confirmation_token)
                    })
            });
            let _ = win.update(cx, |view, _, cx| {
                view.apply_locale(i18n, updated_process);
                cx.notify();
            });
        }
    }

    /// Updates `BrandTokens` on all open [`ToastWindowView`] popup windows in the same frame (`S18`).
    pub fn update_brand_tokens(&mut self, brand: BrandTokens, cx: &mut App) {
        for win in self.visible_windows.values() {
            let _ = win.update(cx, |view, _, cx| {
                view.apply_brand(brand);
                cx.notify();
            });
        }
    }

    /// Enables or disables desktop toast popups live; disabling closes open windows and clears queues.
    pub fn set_enabled(&mut self, enabled: bool, cx: Option<&mut App>) {
        self.enabled = enabled;
        if !enabled {
            if let Some(cx) = cx {
                self.close_all_windows(cx);
            } else {
                self.clear_queues_and_state();
            }
        }
    }

    /// Enqueues an informational toast (e.g. USB/BT audio fallback) when toasts are enabled.
    pub fn push_info_toast(
        &mut self,
        title: impl Into<String>,
        body: impl Into<String>,
        now: Instant,
    ) -> Option<ToastId> {
        if !self.enabled {
            return None;
        }
        let toast = Toast::new_at(
            ToastKind::Info {
                title: title.into(),
                body: body.into(),
            },
            now,
        );
        let id = toast.id;
        if self.queue.push(toast, now) {
            self.arm_gates
                .insert(id, Rc::new(Cell::new(ArmGate::default_at(now))));
            Some(id)
        } else {
            None
        }
    }

    /// Fires a synthetic canary toast from `SettingsPanel` when toasts are enabled (`S18`).
    pub fn push_canary_toast(&mut self, i18n: &I18n, now: Instant) -> Option<ToastId> {
        use orion_config::i18n::I18nKey;
        self.push_info_toast(
            i18n.t(I18nKey::SettingsTestToast),
            format!(
                "{} · {}",
                i18n.t(I18nKey::SettingsPanelTitle),
                i18n.t(I18nKey::ToastCategoryInfo)
            ),
            now,
        )
    }

    /// Clears queued toasts and internal tracking maps without touching GPUI window handles.
    pub fn clear_queues_and_state(&mut self) {
        self.queue = ToastQueue::new();
        self.token_to_toast.clear();
        self.toast_to_token.clear();
        self.arm_gates.clear();
        self.window_geometries.clear();
        self.pending_dismissals.lock().clear();
    }

    /// Closes all active toast popup windows and clears queued toast state (`NEW-2`).
    pub fn close_all_windows(&mut self, cx: &mut App) {
        for (_, win) in self.visible_windows.drain() {
            let _ = win.update(cx, |_, window, _| {
                window.remove_window();
            });
        }
        self.clear_queues_and_state();
    }
}

/// Derives a short opaque tag (`#xxxxxx`) for toast display without exposing any `CONFIRM-` prefix (`S23`).
fn toast_safe_token_tag(token: &str) -> String {
    let fp = token_fingerprint(token);
    let body = token
        .trim()
        .strip_prefix("CONFIRM-")
        .or_else(|| token.trim().strip_prefix("confirm-"))
        .unwrap_or_else(|| fp.trim());
    let short: String = body
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(6)
        .collect();
    if short.is_empty() {
        "#ref".to_string()
    } else {
        format!("#{short}")
    }
}

/// Replaces any `CONFIRM-[A-Za-z0-9_-]+` token pattern (case-insensitive prefix) with `[REDACTED]` (`S23`).
fn scrub_confirmation_tokens(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let rem = &input[i..];
        let is_prefix = rem.len() >= 8 && rem[..8].eq_ignore_ascii_case("CONFIRM-");
        if is_prefix {
            let mut end = i + 8;
            while end < bytes.len()
                && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'-' || bytes[end] == b'_')
            {
                end += 1;
            }
            if end > i + 8 {
                out.push_str("[REDACTED]");
                i = end;
                continue;
            }
        }
        if let Some(ch) = rem.chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

/// Scrubs the raw confirmation token, any `CONFIRM-*` token pattern, and sensitive secrets
/// from toast text (`NEW-1` / `S23`).
fn sanitize_toast_text(raw: &str, token: &str) -> String {
    let scrubbed_exact = if !token.is_empty() {
        raw.replace(token, "[REDACTED]")
    } else {
        raw.to_string()
    };
    let scrubbed_patterns = scrub_confirmation_tokens(&scrubbed_exact);
    orion_hud_tools::redact_sensitive_text(&scrubbed_patterns)
}

/// Window side-effects requested by a dispatched toast action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToastWindowActionOutcome {
    pub activate_main_window: bool,
    pub close_toast_window: bool,
}

/// Single production dispatcher for toast button actions (used by both `sync_windows`
/// and integration tests so no test-only copy can drift, F11-3).
pub fn dispatch_toast_window_action(
    toast_id: ToastId,
    action: ToastAction,
    token: Option<&str>,
    bridge: &AppBridge,
    pending_dismissals: &Mutex<Vec<ToastId>>,
) -> ToastWindowActionOutcome {
    let mut activate_main_window = false;
    match action {
        ToastAction::Approve => {
            if let Some(tok) = token {
                bridge.confirm_os_action(tok.to_string(), true);
            }
        }
        ToastAction::Deny => {
            if let Some(tok) = token {
                bridge.confirm_os_action(tok.to_string(), false);
            }
        }
        ToastAction::ViewInHud => {
            activate_main_window = true;
        }
        ToastAction::Dismiss => {}
    }

    if let Some(mut lock) = pending_dismissals.try_lock() {
        lock.push(toast_id);
    }

    ToastWindowActionOutcome {
        activate_main_window,
        close_toast_window: true,
    }
}

/// Builds GPUI WindowOptions for a toast notification popup.
///
/// Features:
/// - `appears_transparent: true` to suppress the visible native Windows titlebar strip (V2).
/// - Window title `OrionXn toast <id>` preserved for the Win32 topmost/noactivate shim.
/// - Unfocusable, unresizable, unmovable popup window.
pub fn make_toast_window_options(geo: &ToastRect, toast_id: ToastId) -> WindowOptions {
    let window_bounds = Bounds::new(
        Point::new(px(geo.x), px(geo.y)),
        Size::new(px(geo.width), px(geo.height)),
    );

    let window_title = format!("OrionXn toast {}", toast_id.0);
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(window_bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some(window_title.into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        window_background: WindowBackgroundAppearance::Transparent,
        kind: WindowKind::PopUp,
        focus: false,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        // F11-4: On Windows open hidden so apply_toast_window_styles sets WS_EX_NOACTIVATE
        // before calling ShowWindow(SW_SHOWNOACTIVATE), avoiding stealing HUD focus.
        show: !cfg!(windows),
        ..Default::default()
    }
}
