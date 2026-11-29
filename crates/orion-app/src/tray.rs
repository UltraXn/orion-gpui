//! Background mode & native Windows System Tray integration for OrionXn (`S23`).
//!
//! Features:
//! - Pure fail-safe [`resolve_window_close_behavior`] (never hides when tray is unavailable).
//! - Official small-cut OrionXn pinwheel exports
//!   shared by the Windows System Tray (`Shell_NotifyIconW`) and main window (`WM_SETICON`).
//! - Dedicated Win32 message-pump thread for tray left-click restore and localized right-click menu.
//! - Clean teardown (`NIM_DELETE` + `DestroyIcon`) on [`TrayController::shutdown`] and `Drop`.

use orion_config::i18n::{I18n, I18nKey};

/// Outcome of closing the main HUD window (`×` button or OS window close event).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseBehavior {
    /// Hide the main HUD window while keeping voice, telemetry, and toasts alive in background.
    HideToBackground,
    /// Tear down toasts, tray icon, and exit the application completely.
    QuitApplication,
}

/// Fail-safe close resolver (`S23`): if `tray_available == false`, ALWAYS returns
/// [`CloseBehavior::QuitApplication`] so the user is never trapped with an invisible window.
pub const fn resolve_window_close_behavior(
    run_in_background: bool,
    quit_requested: bool,
    tray_available: bool,
) -> CloseBehavior {
    if quit_requested || !run_in_background || !tray_available {
        CloseBehavior::QuitApplication
    } else {
        CloseBehavior::HideToBackground
    }
}

/// Evaluates whether the Win32 tray message loop should continue after `GetMessageW` returns
/// (`> 0` continues dispatching; `0` means `WM_QUIT`; `< 0` means Win32 error and must exit cleanly).
pub const fn should_continue_message_loop(get_message_ret: i32) -> bool {
    get_message_ret > 0
}

/// Fail-safe startup tray hide rule: only hide the HUD initially when both `--start-minimized`
/// was requested and a live tray icon is actually available to restore it.
pub const fn resolve_initial_tray_hide(start_minimized: bool, tray_available: bool) -> bool {
    start_minimized && tray_available
}

/// Actions dispatched from the Windows System Tray to `OrionHudApp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    ShowHud,
    HideHud,
    ToggleMute,
    Quit,
}

/// Localized labels for the system tray tooltip and context menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayLabels {
    pub tooltip: String,
    pub show_hud: String,
    pub hide_hud: String,
    pub toggle_mute: String,
    pub quit: String,
}

impl TrayLabels {
    /// Builds tray labels from the active [`I18n`] locale.
    pub fn from_i18n(i18n: &I18n) -> Self {
        Self {
            tooltip: i18n.t(I18nKey::TrayTooltip).to_string(),
            show_hud: i18n.t(I18nKey::TrayShowHud).to_string(),
            hide_hud: i18n.t(I18nKey::TrayHideHud).to_string(),
            toggle_mute: i18n.t(I18nKey::TrayToggleMute).to_string(),
            quit: i18n.t(I18nKey::TrayQuit).to_string(),
        }
    }
}

/// Renders the official pinwheel at the requested physical icon size.
pub fn generate_orion_icon_rgba(size: usize) -> Vec<u8> {
    if size == 0 {
        return Vec::new();
    }
    let bytes: &[u8] = match size {
        1..=16 => include_bytes!("../../../docs/brand/kit/pinwheel/favicon-16.png"),
        17..=32 => include_bytes!("../../../docs/brand/kit/pinwheel/favicon-32.png"),
        _ => include_bytes!("../../../docs/brand/kit/pinwheel/favicon-48.png"),
    };
    let bitmap = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .expect("embedded OrionXn icon is a valid PNG")
        .into_rgba8();
    if bitmap.width() as usize == size {
        return bitmap.into_raw();
    }
    image::imageops::resize(
        &bitmap,
        size as u32,
        size as u32,
        image::imageops::FilterType::Lanczos3,
    )
    .into_raw()
}

#[cfg(windows)]
mod win32_tray {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

    use async_channel::{Receiver, Sender};
    use parking_lot::Mutex;
    use tracing::{debug, info, warn};
    use windows::Win32::Foundation::{GetLastError, HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
        DeleteObject, GdiFlush, HBITMAP,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::Shell::{
        NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
        Shell_NotifyIconW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
        DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, EnumWindows, GWLP_USERDATA,
        GetCursorPos, GetMessageW, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW,
        GetWindowThreadProcessId, HICON, ICON_BIG, ICON_SMALL, ICONINFO, IDI_APPLICATION,
        LoadIconW, MF_SEPARATOR, MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassW,
        RegisterWindowMessageW, SW_HIDE, SW_RESTORE, SW_SHOW, SendMessageW, SetForegroundWindow,
        SetWindowLongPtrW, ShowWindow, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON,
        TrackPopupMenu, TranslateMessage, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONDBLCLK,
        WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WM_SETICON, WM_USER, WNDCLASSW, WS_EX_TOOLWINDOW,
        WS_POPUP,
    };
    use windows::core::{BOOL, PCWSTR, w};

    use super::{TrayAction, TrayLabels, generate_orion_icon_rgba, should_continue_message_loop};

    const WM_TRAY_CALLBACK: u32 = WM_USER + 42;
    const WM_TRAY_UPDATE_TIP: u32 = WM_USER + 43;
    const TRAY_ICON_UID: u32 = 0x0F10_584E;

    const CMD_SHOW: usize = 1001;
    const CMD_HIDE: usize = 1002;
    const CMD_MUTE: usize = 1003;
    const CMD_QUIT: usize = 1004;

    struct TrayThreadContext {
        tx: Sender<TrayAction>,
        labels: Arc<Mutex<TrayLabels>>,
        hicon: HICON,
        owns_icon: bool,
        taskbar_created_msg: u32,
    }

    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn write_tip(dst: &mut [u16; 128], text: &str) {
        dst.fill(0);
        for (slot, ch) in dst.iter_mut().take(127).zip(text.encode_utf16()) {
            *slot = ch;
        }
    }

    /// Builds an explicit word-aligned 1-bpp AND mask filled with zeroes (all pixels visible,
    /// alpha controlled by the 32-bit color DIB, `S23d`).
    pub(super) fn build_zero_mask_1bpp(size: usize) -> Vec<u8> {
        let stride = size.div_ceil(16) * 2;
        vec![0u8; stride * size]
    }

    /// Loads the system `IDI_APPLICATION` fallback icon (shared handle; do not call `DestroyIcon`).
    fn load_fallback_app_hicon() -> Option<HICON> {
        unsafe { LoadIconW(None, IDI_APPLICATION).ok() }.filter(|h| !h.is_invalid())
    }

    /// Creates a 32-bit ARGB Win32 `HICON` from [`generate_orion_icon_rgba`] using straight BGRA
    /// DIB pixels, an explicit all-zero 1-bpp AND mask, and `GdiFlush()` before `CreateIconIndirect`.
    pub(super) fn create_orion_hicon(size: i32) -> Option<HICON> {
        let sz = size.max(1) as usize;
        let rgba = generate_orion_icon_rgba(sz);

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                // Negative height -> top-down DIB
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let color_bmp: HBITMAP =
            match unsafe { CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) } {
                Ok(bmp) => bmp,
                Err(e) => {
                    warn!("CreateDIBSection failed for {size}px OrionXn icon ({e})");
                    return None;
                }
            };
        if bits.is_null() {
            unsafe {
                let _ = DeleteObject(color_bmp.into());
            }
            return None;
        }

        // Write straight (non-premultiplied) BGRA bytes into the 32bpp top-down DIB.
        let bgra_slice = unsafe { std::slice::from_raw_parts_mut(bits as *mut u8, sz * sz * 4) };
        for (src, dst) in rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(bgra_slice.as_chunks_mut::<4>().0.iter_mut())
        {
            dst[0] = src[2]; // B
            dst[1] = src[1]; // G
            dst[2] = src[0]; // R
            dst[3] = src[3]; // A
        }

        let mask_bytes = build_zero_mask_1bpp(sz);
        let mask_bmp: HBITMAP =
            unsafe { CreateBitmap(size, size, 1, 1, Some(mask_bytes.as_ptr().cast())) };
        unsafe {
            let _ = GdiFlush();
        }
        let icon_info = ICONINFO {
            fIcon: BOOL(1),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };
        let hicon = unsafe { CreateIconIndirect(&icon_info).ok() }.filter(|h| !h.is_invalid());
        unsafe {
            let _ = DeleteObject(color_bmp.into());
            let _ = DeleteObject(mask_bmp.into());
        }
        hicon
    }

    fn build_tray_nid(hwnd: HWND, hicon: HICON, tip: &str) -> NOTIFYICONDATAW {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_ICON_UID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_TRAY_CALLBACK,
            hIcon: hicon,
            ..Default::default()
        };
        write_tip(&mut nid.szTip, tip);
        nid
    }

    unsafe extern "system" fn tray_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let ctx_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut TrayThreadContext;

        if !ctx_ptr.is_null() {
            let ctx = unsafe { &*ctx_ptr };
            if ctx.taskbar_created_msg != 0 && msg == ctx.taskbar_created_msg {
                let tip = ctx.labels.lock().tooltip.clone();
                let nid = build_tray_nid(hwnd, ctx.hicon, &tip);
                if unsafe { Shell_NotifyIconW(NIM_ADD, &nid).as_bool() } {
                    info!("OrionXn tray icon re-registered after Explorer TaskbarCreated");
                } else {
                    warn!(
                        last_error = ?unsafe { GetLastError() },
                        "Failed to re-register OrionXn tray icon after TaskbarCreated"
                    );
                }
                return LRESULT(0);
            }
        }

        match msg {
            WM_TRAY_CALLBACK => {
                if !ctx_ptr.is_null() {
                    let ctx = unsafe { &*ctx_ptr };
                    let event = (lparam.0 & 0xFFFF) as u32;
                    match event {
                        WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                            let _ = ctx.tx.try_send(TrayAction::ShowHud);
                        }
                        WM_RBUTTONUP | WM_CONTEXTMENU => {
                            show_context_menu(hwnd, ctx);
                        }
                        _ => {}
                    }
                }
                LRESULT(0)
            }
            WM_TRAY_UPDATE_TIP => {
                if !ctx_ptr.is_null() {
                    let ctx = unsafe { &*ctx_ptr };
                    let tip = ctx.labels.lock().tooltip.clone();
                    let mut nid = NOTIFYICONDATAW {
                        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                        hWnd: hwnd,
                        uID: TRAY_ICON_UID,
                        uFlags: NIF_TIP,
                        ..Default::default()
                    };
                    write_tip(&mut nid.szTip, &tip);
                    unsafe {
                        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
                    }
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                let _ = unsafe { DestroyWindow(hwnd) };
                LRESULT(0)
            }
            WM_DESTROY => {
                let nid = NOTIFYICONDATAW {
                    cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: hwnd,
                    uID: TRAY_ICON_UID,
                    ..Default::default()
                };
                unsafe {
                    let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                }
                if !ctx_ptr.is_null() {
                    unsafe {
                        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                        let boxed = Box::from_raw(ctx_ptr);
                        if boxed.owns_icon && !boxed.hicon.is_invalid() {
                            let _ = DestroyIcon(boxed.hicon);
                        }
                    }
                }
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    fn show_context_menu(hwnd: HWND, ctx: &TrayThreadContext) {
        let labels = ctx.labels.lock().clone();
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            let show_w = to_wide_null(&labels.show_hud);
            let hide_w = to_wide_null(&labels.hide_hud);
            let mute_w = to_wide_null(&labels.toggle_mute);
            let quit_w = to_wide_null(&labels.quit);

            let _ = AppendMenuW(menu, MF_STRING, CMD_SHOW, PCWSTR(show_w.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING, CMD_HIDE, PCWSTR(hide_w.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING, CMD_MUTE, PCWSTR(mute_w.as_ptr()));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, CMD_QUIT, PCWSTR(quit_w.as_ptr()));

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(hwnd);
            let chosen = TrackPopupMenu(
                menu,
                TPM_RIGHTBUTTON | TPM_NONOTIFY | TPM_RETURNCMD,
                pt.x,
                pt.y,
                Some(0),
                hwnd,
                None,
            );
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(menu);

            match chosen.0 as usize {
                CMD_SHOW => {
                    let _ = ctx.tx.try_send(TrayAction::ShowHud);
                }
                CMD_HIDE => {
                    let _ = ctx.tx.try_send(TrayAction::HideHud);
                }
                CMD_MUTE => {
                    let _ = ctx.tx.try_send(TrayAction::ToggleMute);
                }
                CMD_QUIT => {
                    let _ = ctx.tx.try_send(TrayAction::Quit);
                }
                _ => {}
            }
        }
    }

    /// Active Windows System Tray controller running on its own Win32 message-pump thread.
    pub struct TrayController {
        hwnd: Arc<AtomicIsize>,
        labels: Arc<Mutex<TrayLabels>>,
        shut_down: AtomicBool,
        rx: Receiver<TrayAction>,
        thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    }

    impl TrayController {
        /// Starts the system tray icon thread and waits for `Shell_NotifyIconW(NIM_ADD)` confirmation.
        pub fn start(labels: TrayLabels) -> Result<Self, String> {
            let (tx, rx) = async_channel::bounded::<TrayAction>(32);
            let shared_labels = Arc::new(Mutex::new(labels));
            let thread_labels = Arc::clone(&shared_labels);
            let hwnd_atomic = Arc::new(AtomicIsize::new(0));
            let thread_hwnd = Arc::clone(&hwnd_atomic);
            let aborted = Arc::new(AtomicBool::new(false));
            let thread_aborted = Arc::clone(&aborted);

            let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<Result<(), String>>(1);

            let thread = std::thread::Builder::new()
                .name("orion-tray-win32".to_string())
                .spawn(move || {
                    let class_name = w!("OrionXnTrayWindowClass");
                    let hinstance = unsafe { GetModuleHandleW(None).unwrap_or_default() };
                    let wc = WNDCLASSW {
                        lpfnWndProc: Some(tray_wnd_proc),
                        hInstance: hinstance.into(),
                        lpszClassName: class_name,
                        ..Default::default()
                    };
                    unsafe {
                        let _ = RegisterClassW(&wc);
                    }

                    let hwnd = match unsafe {
                        CreateWindowExW(
                            WS_EX_TOOLWINDOW,
                            class_name,
                            w!("OrionXn Tray"),
                            WS_POPUP,
                            0,
                            0,
                            0,
                            0,
                            None,
                            None,
                            Some(hinstance.into()),
                            None,
                        )
                    } {
                        Ok(h) => h,
                        Err(e) => {
                            let _ = ready_tx.send(Err(format!("CreateWindowExW failed: {e}")));
                            return;
                        }
                    };

                    let taskbar_created_msg =
                        unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
                    let (mut hicon, mut owns_icon) = match create_orion_hicon(32) {
                        Some(icon) => (icon, true),
                        None => match load_fallback_app_hicon() {
                            Some(fallback) => {
                                warn!("Custom OrionXn HICON failed; using IDI_APPLICATION fallback");
                                (fallback, false)
                            }
                            None => {
                                warn!("Both custom HICON and IDI_APPLICATION fallback failed");
                                unsafe {
                                    let _ = DestroyWindow(hwnd);
                                }
                                let _ = ready_tx
                                    .send(Err("Failed to create or load tray HICON".to_string()));
                                return;
                            }
                        },
                    };

                    let initial_tip = thread_labels.lock().tooltip.clone();
                    let nid = build_tray_nid(hwnd, hicon, &initial_tip);
                    let mut added = unsafe { Shell_NotifyIconW(NIM_ADD, &nid).as_bool() };
                    if !added {
                        let first_err = unsafe { GetLastError() };
                        warn!(
                            last_error = ?first_err,
                            "Shell_NotifyIconW(NIM_ADD) failed on first attempt; retrying once with IDI_APPLICATION"
                        );
                        if let Some(fallback) = load_fallback_app_hicon() {
                            if owns_icon && !hicon.is_invalid() {
                                unsafe {
                                    let _ = DestroyIcon(hicon);
                                }
                            }
                            hicon = fallback;
                            owns_icon = false;
                            let retry_nid = build_tray_nid(hwnd, hicon, &initial_tip);
                            added = unsafe { Shell_NotifyIconW(NIM_ADD, &retry_nid).as_bool() };
                        }
                    }
                    if !added {
                        let final_err = unsafe { GetLastError() };
                        warn!(
                            last_error = ?final_err,
                            "Shell_NotifyIconW(NIM_ADD) failed after fallback retry"
                        );
                        if owns_icon && !hicon.is_invalid() {
                            unsafe {
                                let _ = DestroyIcon(hicon);
                            }
                        }
                        unsafe {
                            let _ = DestroyWindow(hwnd);
                        }
                        let _ = ready_tx.send(Err(format!(
                            "Shell_NotifyIconW(NIM_ADD) failed: {final_err:?}"
                        )));
                        return;
                    }

                    let ctx = Box::new(TrayThreadContext {
                        tx,
                        labels: Arc::clone(&thread_labels),
                        hicon,
                        owns_icon,
                        taskbar_created_msg,
                    });
                    let ctx_raw = Box::into_raw(ctx);
                    unsafe {
                        SetWindowLongPtrW(hwnd, GWLP_USERDATA, ctx_raw as isize);
                    }

                    info!(
                        custom_icon = owns_icon,
                        "OrionXn system tray icon registered (Shell_NotifyIconW NIM_ADD ok)"
                    );
                    thread_hwnd.store(hwnd.0 as isize, Ordering::SeqCst);
                    if thread_aborted.load(Ordering::SeqCst) {
                        if thread_hwnd.swap(0, Ordering::SeqCst) != 0 {
                            unsafe {
                                let _ = DestroyWindow(hwnd);
                            }
                        }
                        return;
                    }
                    let _ = ready_tx.send(Ok(()));

                    let mut msg = MSG::default();
                    while should_continue_message_loop(unsafe {
                        GetMessageW(&mut msg, None, 0, 0).0
                    }) {
                        unsafe {
                            let _ = TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                    }
                    thread_hwnd.store(0, Ordering::SeqCst);
                })
                .map_err(|e| format!("failed to spawn tray thread: {e}"))?;

            match ready_rx.recv_timeout(std::time::Duration::from_secs(2)) {
                Ok(Ok(())) => Ok(Self {
                    hwnd: hwnd_atomic,
                    labels: shared_labels,
                    shut_down: AtomicBool::new(false),
                    rx,
                    thread: Mutex::new(Some(thread)),
                }),
                Ok(Err(e)) => {
                    let _ = thread.join();
                    Err(e)
                }
                Err(_) => {
                    aborted.store(true, Ordering::SeqCst);
                    let raw = hwnd_atomic.swap(0, Ordering::SeqCst);
                    if raw != 0 {
                        unsafe {
                            let hwnd = HWND(raw as *mut core::ffi::c_void);
                            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                    }
                    drop(thread);
                    Err("timed out waiting for Windows tray icon registration".to_string())
                }
            }
        }

        /// Clones the async receiver of [`TrayAction`] events.
        pub fn receiver(&self) -> Receiver<TrayAction> {
            self.rx.clone()
        }

        /// Updates localized tray tooltip and menu labels immediately.
        pub fn update_labels(&self, labels: TrayLabels) {
            *self.labels.lock() = labels;
            let raw = self.hwnd.load(Ordering::Acquire);
            if raw != 0 {
                let hwnd = HWND(raw as *mut core::ffi::c_void);
                unsafe {
                    let _ = PostMessageW(Some(hwnd), WM_TRAY_UPDATE_TIP, WPARAM(0), LPARAM(0));
                }
            }
        }

        /// Removes the system tray icon (`NIM_DELETE`), destroys its `HICON`, and stops its thread.
        pub fn shutdown(&self) {
            if self.shut_down.swap(true, Ordering::AcqRel) {
                return;
            }
            let raw = self.hwnd.load(Ordering::Acquire);
            if raw != 0 {
                let hwnd = HWND(raw as *mut core::ffi::c_void);
                unsafe {
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            if let Some(handle) = self.thread.lock().take() {
                let _ = handle.join();
            }
        }
    }

    impl Drop for TrayController {
        fn drop(&mut self) {
            self.shutdown();
        }
    }

    struct EnumMainData<'a> {
        pid: u32,
        target_title: &'a str,
        found: Option<HWND>,
    }

    unsafe extern "system" fn enum_main_window_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let data = unsafe { &mut *(lparam.0 as *mut EnumMainData<'_>) };
        let mut pid: u32 = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
        if pid != data.pid {
            return BOOL(1);
        }
        let len = unsafe { GetWindowTextLengthW(hwnd) };
        if len <= 0 {
            return BOOL(1);
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let copied = unsafe { GetWindowTextW(hwnd, &mut buf) };
        if copied > 0 {
            let title = String::from_utf16_lossy(&buf[..copied as usize]);
            if title == data.target_title {
                data.found = Some(hwnd);
                return BOOL(0);
            }
        }
        BOOL(1)
    }

    fn find_process_window_by_title(title: &str) -> Option<HWND> {
        let pid = unsafe { GetCurrentProcessId() };
        let mut data = EnumMainData {
            pid,
            target_title: title,
            found: None,
        };
        unsafe {
            let _ = EnumWindows(
                Some(enum_main_window_proc),
                LPARAM(&mut data as *mut _ as isize),
            );
        }
        data.found
    }

    /// Applies the generated OrionXn `HICON` (`ICON_SMALL` 16×16 and `ICON_BIG` 32×32) to the
    /// main window matching `title` so Taskbar and Alt+Tab display the OrionXn mark.
    pub fn apply_main_window_icon_by_title(title: &str) -> bool {
        let Some(hwnd) = find_process_window_by_title(title) else {
            debug!("Main window '{title}' not found for icon assignment");
            return false;
        };
        let Some(small) = create_orion_hicon(16) else {
            warn!("Failed to generate 16x16 OrionXn HICON");
            return false;
        };
        let Some(big) = create_orion_hicon(32) else {
            unsafe {
                let _ = DestroyIcon(small);
            }
            warn!("Failed to generate 32x32 OrionXn HICON");
            return false;
        };
        unsafe {
            let prev_small = SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_SMALL as usize)),
                Some(LPARAM(small.0 as isize)),
            );
            let prev_big = SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_BIG as usize)),
                Some(LPARAM(big.0 as isize)),
            );
            let _ = (prev_small, prev_big);
        }
        true
    }

    /// Hides the main HUD window (`SW_HIDE`) when minimizing to the system tray.
    pub fn hide_main_window_by_title(title: &str) -> bool {
        let Some(hwnd) = find_process_window_by_title(title) else {
            return false;
        };
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        true
    }

    /// Restores and activates the main HUD window (`SW_RESTORE` + `SW_SHOW` + `SetForegroundWindow`).
    pub fn show_main_window_by_title(title: &str) -> bool {
        let Some(hwnd) = find_process_window_by_title(title) else {
            return false;
        };
        unsafe {
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
        true
    }
}

#[cfg(not(windows))]
mod win32_tray {
    use async_channel::Receiver;

    use super::{TrayAction, TrayLabels};

    pub struct TrayController {
        rx: Receiver<TrayAction>,
    }

    impl TrayController {
        pub fn start(_labels: TrayLabels) -> Result<Self, String> {
            let (_tx, rx) = async_channel::bounded(1);
            Err("system tray is only supported on Windows".to_string())
        }

        pub fn receiver(&self) -> Receiver<TrayAction> {
            self.rx.clone()
        }

        pub fn update_labels(&self, _labels: TrayLabels) {}

        pub fn shutdown(&self) {}
    }

    pub fn apply_main_window_icon_by_title(_title: &str) -> bool {
        false
    }

    pub fn hide_main_window_by_title(_title: &str) -> bool {
        false
    }

    pub fn show_main_window_by_title(_title: &str) -> bool {
        false
    }
}

pub use win32_tray::{
    TrayController, apply_main_window_icon_by_title, hide_main_window_by_title,
    show_main_window_by_title,
};

#[cfg(all(test, windows))]
mod win32_icon_tests {
    use super::win32_tray::{build_zero_mask_1bpp, create_orion_hicon};
    use windows::Win32::Graphics::Gdi::DeleteObject;
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO};

    #[test]
    fn s23d_create_orion_hicon_returns_valid_non_null_handles() {
        assert_eq!(build_zero_mask_1bpp(16).len(), 2 * 16);
        assert!(build_zero_mask_1bpp(16).iter().all(|&b| b == 0));
        assert_eq!(build_zero_mask_1bpp(32).len(), 4 * 32);
        assert!(build_zero_mask_1bpp(32).iter().all(|&b| b == 0));

        for size in [16, 32] {
            let hicon = create_orion_hicon(size)
                .unwrap_or_else(|| panic!("create_orion_hicon({size}) must return Some(HICON)"));
            assert!(
                !hicon.is_invalid(),
                "create_orion_hicon({size}) must return non-null HICON"
            );

            let mut info = ICONINFO::default();
            unsafe {
                GetIconInfo(hicon, &mut info).expect("GetIconInfo must succeed");
                assert!(info.fIcon.as_bool(), "fIcon must be true (1)");
                assert!(!info.hbmColor.is_invalid(), "hbmColor must be non-null");
                assert!(!info.hbmMask.is_invalid(), "hbmMask must be non-null");
                let _ = DeleteObject(info.hbmColor.into());
                let _ = DeleteObject(info.hbmMask.into());
                let _ = DestroyIcon(hicon);
            }
        }
    }
}
