//! Win32 plumbing: layered (per-pixel alpha) windows, click-through, the tray icon and menu, the
//! global hotkey, clipboard, monitors and DPI. Window procedures only queue [`WinEvent`]s; the
//! app handles them after dispatch, so nothing re-enters app state.

use crate::canvas::Canvas;
use crate::panel::Key;
use std::cell::RefCell;
use std::collections::VecDeque;
use windows::core::{w, BOOL, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_APP_WAKE: u32 = WM_APP + 1;
pub const WM_APP_TRAY: u32 = WM_APP + 2;
pub const WM_APP_SUMMON: u32 = WM_APP + 3;
/// Sent by the settings window after it saves: reload config.toml.
pub const WM_APP_RELOAD: u32 = WM_APP + 4;
/// Sent by the settings window: clear history, the activity log and stats.
pub const WM_APP_CLEAR: u32 = WM_APP + 5;
const HOTKEY_ID: i32 = 1;

#[derive(Debug, Clone, PartialEq)]
pub enum WinEvent {
    Hotkey,
    Wake,
    Summon,
    TrayClick { right: bool },
    CatDown,
    CatUp,
    CatDouble,
    CatRight,
    PanelClick { x: i32, y: i32 },
    PanelKey(Key),
    PanelPaste,
    PanelInactive,
    TaskbarCreated,
    DisplayChanged,
    /// The PC is going to sleep (false) or woke up (true).
    Power { resumed: bool },
    /// The session was locked (true) or unlocked (false).
    Session { locked: bool },
    /// The settings window saved: reload config.
    Reload,
    /// The settings window asked to clear history.
    ClearHistory,
    /// Windows is signing out or shutting down: this is a clean exit.
    EndSession,
}

thread_local! {
    static EVENTS: RefCell<VecDeque<WinEvent>> = const { RefCell::new(VecDeque::new()) };
    static TASKBAR_CREATED: RefCell<u32> = const { RefCell::new(0) };
}

fn push(e: WinEvent) {
    EVENTS.with(|q| q.borrow_mut().push_back(e));
}

pub fn take_events() -> Vec<WinEvent> {
    EVENTS.with(|q| q.borrow_mut().drain(..).collect())
}

// ---------------- window procedures ----------------

unsafe extern "system" fn overlay_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_HOTKEY if wp.0 as i32 == HOTKEY_ID => push(WinEvent::Hotkey),
        WM_APP_WAKE => push(WinEvent::Wake),
        WM_APP_SUMMON => push(WinEvent::Summon),
        WM_APP_RELOAD => push(WinEvent::Reload),
        WM_APP_CLEAR => push(WinEvent::ClearHistory),
        WM_ENDSESSION if wp.0 != 0 => {
            // the process may be killed before the queue is read: mark the clean exit now
            crate::session_end();
            push(WinEvent::EndSession);
        }
        WM_POWERBROADCAST => {
            match wp.0 as u32 {
                PBT_APMSUSPEND => push(WinEvent::Power { resumed: false }),
                PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => push(WinEvent::Power { resumed: true }),
                _ => {}
            }
            return LRESULT(1);
        }
        WM_WTSSESSION_CHANGE => match wp.0 as u32 {
            WTS_SESSION_LOCK => push(WinEvent::Session { locked: true }),
            WTS_SESSION_UNLOCK => push(WinEvent::Session { locked: false }),
            _ => {}
        },
        WM_APP_TRAY => {
            let ev = (lp.0 & 0xFFFF) as u32;
            if ev == WM_LBUTTONUP {
                push(WinEvent::TrayClick { right: false });
            } else if ev == WM_RBUTTONUP || ev == WM_CONTEXTMENU {
                push(WinEvent::TrayClick { right: true });
            }
        }
        WM_LBUTTONDOWN => push(WinEvent::CatDown),
        WM_LBUTTONUP => push(WinEvent::CatUp),
        WM_LBUTTONDBLCLK => push(WinEvent::CatDouble),
        WM_RBUTTONUP => push(WinEvent::CatRight),
        WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => push(WinEvent::DisplayChanged),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_CLOSE => return LRESULT(0),
        _ => {
            let tc = TASKBAR_CREATED.with(|t| *t.borrow());
            if tc != 0 && msg == tc {
                push(WinEvent::TaskbarCreated);
            }
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
    }
    LRESULT(0)
}

unsafe extern "system" fn panel_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let vk = VIRTUAL_KEY(wp.0 as u16);
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            let k = match vk {
                VK_RETURN => Some(Key::Enter),
                VK_ESCAPE => Some(Key::Esc),
                VK_BACK => Some(Key::Back),
                VK_DELETE => Some(Key::Delete),
                VK_LEFT => Some(Key::Left),
                VK_RIGHT => Some(Key::Right),
                VK_UP => Some(Key::Up),
                VK_DOWN => Some(Key::Down),
                VK_HOME => Some(Key::Home),
                VK_END => Some(Key::End),
                VK_TAB => Some(Key::Tab),
                _ => None,
            };
            if let Some(k) = k {
                push(WinEvent::PanelKey(k));
                return LRESULT(0);
            }
            if ctrl && vk == VK_V {
                push(WinEvent::PanelPaste);
                return LRESULT(0);
            }
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        WM_CHAR => {
            let c = wp.0 as u32;
            if c >= 0x20 && c != 0x7F {
                if let Some(ch) = char::from_u32(c) {
                    push(WinEvent::PanelKey(Key::Char(ch)));
                }
            }
        }
        WM_LBUTTONDOWN => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            push(WinEvent::PanelClick { x, y });
        }
        WM_ACTIVATE => {
            if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE {
                push(WinEvent::PanelInactive);
            }
        }
        WM_CLOSE => {
            push(WinEvent::PanelKey(Key::Esc));
            return LRESULT(0);
        }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}

pub fn register_classes() -> anyhow::Result<()> {
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None)?.into();
        let cursor = LoadCursorW(None, IDC_HAND).unwrap_or_default();
        let arrow = LoadCursorW(None, IDC_IBEAM).unwrap_or_default();
        for (name, proc_, cur, style) in [
            (w!("RustpawOverlay"), Some(overlay_proc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT), cursor, CS_DBLCLKS),
            (w!("RustpawPanel"), Some(panel_proc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT), arrow, CS_DBLCLKS),
        ] {
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style,
                lpfnWndProc: proc_,
                hInstance: hinst,
                hCursor: cur,
                lpszClassName: name,
                ..Default::default()
            };
            if RegisterClassExW(&wc) == 0 {
                anyhow::bail!("RegisterClassExW failed");
            }
        }
        let tc = RegisterWindowMessageW(w!("TaskbarCreated"));
        TASKBAR_CREATED.with(|t| *t.borrow_mut() = tc);
    }
    Ok(())
}

pub fn set_dpi_aware() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

// ---------------- layered windows ----------------

/// A topmost layered window drawn with UpdateLayeredWindow (true per-pixel alpha).
pub struct Layered {
    pub hwnd: HWND,
    mem_dc: HDC,
    dib: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
    w: i32,
    h: i32,
    click_through: bool,
}

impl Layered {
    pub fn create(panel: bool) -> anyhow::Result<Layered> {
        unsafe {
            let hinst: HINSTANCE = GetModuleHandleW(None)?.into();
            let mut ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
            if !panel {
                ex |= WS_EX_NOACTIVATE | WS_EX_TRANSPARENT;
            }
            let class = if panel { w!("RustpawPanel") } else { w!("RustpawOverlay") };
            let hwnd = CreateWindowExW(ex, class, w!("Rustpaw"), WS_POPUP, 0, 0, 1, 1, None, None, Some(hinst), None)?;
            let screen = GetDC(None);
            let mem_dc = CreateCompatibleDC(Some(screen));
            ReleaseDC(None, screen);
            Ok(Layered { hwnd, mem_dc, dib: HBITMAP::default(), old: HGDIOBJ::default(), bits: std::ptr::null_mut(), w: 0, h: 0, click_through: !panel })
        }
    }

    fn ensure_size(&mut self, w: i32, h: i32) -> anyhow::Result<()> {
        if w == self.w && h == self.h && !self.bits.is_null() {
            return Ok(());
        }
        unsafe {
            if !self.dib.is_invalid() {
                SelectObject(self.mem_dc, self.old);
                let _ = DeleteObject(self.dib.into());
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let dib = CreateDIBSection(Some(self.mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)?;
            self.old = SelectObject(self.mem_dc, dib.into());
            self.dib = dib;
            self.bits = bits as *mut u32;
            self.w = w;
            self.h = h;
        }
        Ok(())
    }

    /// Draw `canvas` and move the window to (x, y) in one call.
    pub fn present(&mut self, canvas: &Canvas, x: i32, y: i32) -> anyhow::Result<()> {
        self.ensure_size(canvas.w, canvas.h)?;
        unsafe {
            let out = std::slice::from_raw_parts_mut(self.bits, (self.w * self.h) as usize);
            canvas.write_premultiplied(out);
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
            let screen = GetDC(None);
            let r = UpdateLayeredWindow(
                self.hwnd,
                Some(screen),
                Some(&POINT { x, y }),
                Some(&SIZE { cx: self.w, cy: self.h }),
                Some(self.mem_dc),
                Some(&POINT { x: 0, y: 0 }),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
            ReleaseDC(None, screen);
            r?;
        }
        Ok(())
    }

    /// Only move (content unchanged).
    pub fn move_to(&self, x: i32, y: i32) {
        unsafe {
            let _ = UpdateLayeredWindow(self.hwnd, None, Some(&POINT { x, y }), None, None, None, COLORREF(0), None, UPDATE_LAYERED_WINDOW_FLAGS(0));
        }
    }

    pub fn show(&self, activate: bool) {
        unsafe {
            let _ = ShowWindow(self.hwnd, if activate { SW_SHOW } else { SW_SHOWNOACTIVATE });
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | if activate { SET_WINDOW_POS_FLAGS(0) } else { SWP_NOACTIVATE });
            if activate {
                let _ = SetForegroundWindow(self.hwnd);
                let _ = SetFocus(Some(self.hwnd));
            }
        }
    }

    /// Re-assert topmost (other topmost windows can cover the cat).
    pub fn raise(&self) {
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }

    /// Toggle WS_EX_TRANSPARENT: the overlay ignores the mouse except over the cat.
    pub fn set_click_through(&mut self, on: bool) {
        if on == self.click_through {
            return;
        }
        self.click_through = on;
        unsafe {
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            let t = WS_EX_TRANSPARENT.0 as isize;
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, if on { ex | t } else { ex & !t });
        }
    }

    pub fn size(&self) -> (i32, i32) {
        (self.w, self.h)
    }
}

impl Drop for Layered {
    fn drop(&mut self) {
        unsafe {
            if !self.dib.is_invalid() {
                SelectObject(self.mem_dc, self.old);
                let _ = DeleteObject(self.dib.into());
            }
            let _ = DeleteDC(self.mem_dc);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

// ---------------- system info ----------------

pub fn cursor_pos() -> (i32, i32) {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

pub fn mouse_down() -> bool {
    unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 }
}

/// Seconds since the last keyboard or mouse input anywhere.
pub fn idle_secs() -> f32 {
    unsafe {
        let mut li = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        if GetLastInputInfo(&mut li).as_bool() {
            GetTickCount().wrapping_sub(li.dwTime) as f32 / 1000.0
        } else {
            0.0
        }
    }
}

pub struct Monitor {
    pub work: RECT,
    pub full: RECT,
    pub dpi_scale: f32,
}

pub fn monitor_at(x: i32, y: i32) -> Monitor {
    unsafe {
        let hm = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(hm, &mut mi);
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(hm, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        Monitor { work: mi.rcWork, full: mi.rcMonitor, dpi_scale: dx as f32 / 96.0 }
    }
}

/// Is (x, y) on any connected monitor? (False after the cat's monitor was unplugged.)
pub fn on_some_monitor(x: i32, y: i32) -> bool {
    unsafe { !MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL).is_invalid() }
}

/// The primary monitor (the one at 0,0).
pub fn primary_monitor() -> Monitor {
    monitor_at(0, 0)
}

/// Ask Windows to tell us about lock/unlock (WM_WTSSESSION_CHANGE).
pub fn watch_session(hwnd: HWND) {
    unsafe {
        let _ = windows::Win32::System::RemoteDesktop::WTSRegisterSessionNotification(hwnd, windows::Win32::System::RemoteDesktop::NOTIFY_FOR_THIS_SESSION);
    }
}

/// Start another copy of rustpaw.exe with `args` (the settings window, a restart).
pub fn spawn_self(args: &[&str]) -> bool {
    match std::env::current_exe() {
        Ok(exe) => std::process::Command::new(exe).args(args).spawn().is_ok(),
        Err(_) => false,
    }
}

/// From the settings process: ask the running cat to clear history.
pub fn notify_running_clear() -> bool {
    unsafe {
        match FindWindowW(w!("RustpawOverlay"), PCWSTR::null()) {
            Ok(h) => PostMessageW(Some(h), WM_APP_CLEAR, WPARAM(0), LPARAM(0)).is_ok(),
            Err(_) => false,
        }
    }
}

/// From the settings process: tell the running cat to reload its config.
pub fn notify_running_reload() -> bool {
    unsafe {
        match FindWindowW(w!("RustpawOverlay"), PCWSTR::null()) {
            Ok(h) => PostMessageW(Some(h), WM_APP_RELOAD, WPARAM(0), LPARAM(0)).is_ok(),
            Err(_) => false,
        }
    }
}

/// The virtual desktop: (left, top, right, bottom).
pub fn virtual_screen() -> (i32, i32, i32, i32) {
    unsafe {
        let l = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let t = GetSystemMetrics(SM_YVIRTUALSCREEN);
        (l, t, l + GetSystemMetrics(SM_CXVIRTUALSCREEN), t + GetSystemMetrics(SM_CYVIRTUALSCREEN))
    }
}

/// The visible frame of a window (without the invisible resize borders).
pub fn window_frame(hwnd: HWND) -> Option<RECT> {
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() || !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return None;
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut _ as _, 4);
        if cloaked != 0 {
            return None;
        }
        let mut r = RECT::default();
        if DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as _, std::mem::size_of::<RECT>() as u32).is_err() {
            GetWindowRect(hwnd, &mut r).ok()?;
        }
        Some(r)
    }
}

/// A window whose title bar the cat could sit on: the foreground window, if it is a normal,
/// wide-enough window with its top edge on screen.
pub fn perch_candidate(own: &[HWND], work: RECT) -> Option<(HWND, RECT)> {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_invalid() || own.contains(&fg) {
            return None;
        }
        let style = GetWindowLongW(fg, GWL_STYLE) as u32;
        if style & WS_CAPTION.0 != WS_CAPTION.0 || IsZoomed(fg).as_bool() {
            return None;
        }
        let r = window_frame(fg)?;
        let ok = r.right - r.left > 320 && r.top > work.top + 60 && r.top < work.bottom - 160 && r.left > work.left - 50 && r.right < work.right + 50;
        ok.then_some((fg, r))
    }
}

// ---------------- hotkey ----------------

/// Parse "Ctrl+Space", "Alt+Shift+K", "Win+F9".
pub fn parse_hotkey(s: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let mut mods = MOD_NOREPEAT;
    let mut key = None;
    for part in s.split('+').map(|p| p.trim().to_lowercase()) {
        match part.as_str() {
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "alt" => mods |= MOD_ALT,
            "shift" => mods |= MOD_SHIFT,
            "win" | "super" | "cmd" => mods |= MOD_WIN,
            "space" => key = Some(VK_SPACE.0 as u32),
            "enter" | "return" => key = Some(VK_RETURN.0 as u32),
            "tab" => key = Some(VK_TAB.0 as u32),
            "`" | "backtick" => key = Some(VK_OEM_3.0 as u32),
            k if k.len() == 1 && k.chars().all(|c| c.is_ascii_alphanumeric()) => key = Some(k.to_ascii_uppercase().as_bytes()[0] as u32),
            k if k.starts_with('f') && k[1..].parse::<u32>().map(|n| (1..=24).contains(&n)).unwrap_or(false) => {
                key = Some(VK_F1.0 as u32 + k[1..].parse::<u32>().unwrap() - 1)
            }
            _ => return None,
        }
    }
    key.map(|k| (mods, k))
}

pub fn register_hotkey(hwnd: HWND, spec: &str) -> bool {
    unsafe {
        let _ = UnregisterHotKey(Some(hwnd), HOTKEY_ID);
        match parse_hotkey(spec) {
            Some((m, k)) => RegisterHotKey(Some(hwnd), HOTKEY_ID, m, k).is_ok(),
            None => false,
        }
    }
}

// ---------------- clipboard ----------------

pub fn clipboard_text(hwnd: HWND) -> Option<String> {
    unsafe {
        OpenClipboard(Some(hwnd)).ok()?;
        let out = (|| {
            let h = GetClipboardData(13 /* CF_UNICODETEXT */).ok()?;
            let hg = HGLOBAL(h.0);
            let p = GlobalLock(hg) as *const u16;
            if p.is_null() {
                return None;
            }
            let mut n = 0;
            while *p.add(n) != 0 && n < 4096 {
                n += 1;
            }
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
            let _ = GlobalUnlock(hg);
            Some(s)
        })();
        let _ = CloseClipboard();
        out
    }
}

// ---------------- tray ----------------

/// Build an HICON from a straight-alpha ARGB frame.
pub fn make_icon(argb: &[u32], w: i32, h: i32) -> Option<HICON> {
    unsafe {
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let screen = GetDC(None);
        let mut bits = std::ptr::null_mut();
        let color = CreateDIBSection(Some(screen), &bmi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        ReleaseDC(None, screen);
        std::ptr::copy_nonoverlapping(argb.as_ptr(), bits as *mut u32, (w * h) as usize);
        let mask = CreateBitmap(w, h, 1, 1, None);
        let info = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&info).ok();
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        icon
    }
}

pub struct Tray {
    hwnd: HWND,
    icon: HICON,
}

impl Tray {
    pub fn add(hwnd: HWND, icon: HICON, tip: &str) -> Tray {
        let t = Tray { hwnd, icon };
        t.notify(NIM_ADD, tip);
        t
    }
    fn data(&self, tip: &str) -> NOTIFYICONDATAW {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_APP_TRAY,
            hIcon: self.icon,
            ..Default::default()
        };
        for (i, c) in tip.encode_utf16().take(127).enumerate() {
            nid.szTip[i] = c;
        }
        nid
    }
    fn notify(&self, op: NOTIFY_ICON_MESSAGE, tip: &str) {
        unsafe {
            let nid = self.data(tip);
            let _ = Shell_NotifyIconW(op, &nid);
        }
    }
    pub fn readd(&self, tip: &str) {
        self.notify(NIM_ADD, tip);
    }
    pub fn set_tip(&self, tip: &str) {
        self.notify(NIM_MODIFY, tip);
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.notify(NIM_DELETE, "");
        unsafe {
            let _ = DestroyIcon(self.icon);
        }
    }
}

/// A popup menu item: (id, label, checked) or a submenu or separator.
pub enum MenuItem {
    Item(u32, String, bool),
    Sub(String, Vec<MenuItem>),
    Sep,
}

fn build_menu(items: &[MenuItem]) -> HMENU {
    unsafe {
        let m = CreatePopupMenu().unwrap_or_default();
        for it in items {
            match it {
                MenuItem::Item(id, label, checked) => {
                    let flags = MF_STRING | if *checked { MF_CHECKED } else { MF_UNCHECKED };
                    let _ = AppendMenuW(m, flags, *id as usize, &HSTRING::from(label.as_str()));
                }
                MenuItem::Sub(label, kids) => {
                    let sub = build_menu(kids);
                    let _ = AppendMenuW(m, MF_POPUP, sub.0 as usize, &HSTRING::from(label.as_str()));
                }
                MenuItem::Sep => {
                    let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
                }
            }
        }
        m
    }
}

/// Show a popup menu at the cursor; returns the chosen id (0 = none).
pub fn popup_menu(hwnd: HWND, items: &[MenuItem]) -> u32 {
    unsafe {
        let m = build_menu(items);
        let (x, y) = cursor_pos();
        let _ = SetForegroundWindow(hwnd);
        let r = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_RIGHTALIGN, x, y, None, hwnd, None);
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(m);
        r.0 as u32
    }
}

// ---------------- message loop ----------------

/// Wait for input or `timeout_ms`, then pump messages. Returns false on WM_QUIT.
pub fn pump(timeout_ms: u32) -> bool {
    unsafe {
        MsgWaitForMultipleObjectsEx(None, timeout_ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            if msg.message == WM_QUIT {
                return false;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    true
}

pub fn post_quit() {
    unsafe { PostQuitMessage(0) }
}

/// A wake-up handle the brain thread can use (HWND is not Send, so it travels as an isize).
#[derive(Clone, Copy)]
pub struct Waker(pub isize);

impl Waker {
    pub fn wake(&self) {
        unsafe {
            let _ = PostMessageW(Some(HWND(self.0 as _)), WM_APP_WAKE, WPARAM(0), LPARAM(0));
        }
    }
}

/// Single instance: returns false if Rustpaw is already running (and asks it to open the bar).
/// After a crash the restarted copy waits up to `wait_ms` for the old one to finish dying.
pub fn claim_single_instance(wait_ms: u32) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(wait_ms as u64);
    loop {
        unsafe {
            let m = windows::Win32::System::Threading::CreateMutexW(None, true, w!("Local\\RustpawSingleInstance"));
            if GetLastError() != ERROR_ALREADY_EXISTS {
                // keep the mutex for the life of the process
                std::mem::forget(m);
                return true;
            }
            if let Ok(h) = m {
                let _ = CloseHandle(h);
            }
            if std::time::Instant::now() >= deadline {
                if let Ok(h) = FindWindowW(w!("RustpawOverlay"), PCWSTR::null()) {
                    let _ = PostMessageW(Some(h), WM_APP_SUMMON, WPARAM(0), LPARAM(0));
                }
                return false;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

pub fn message_box(text: &str) {
    unsafe {
        MessageBoxW(None, &HSTRING::from(text), w!("Rustpaw"), MB_OK | MB_ICONINFORMATION);
    }
}

pub fn open_in_editor(path: &std::path::Path) {
    unsafe {
        let r = ShellExecuteW(None, w!("open"), &HSTRING::from(path.as_os_str()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
        if r.0 as isize <= 32 {
            let _ = ShellExecuteW(None, w!("open"), w!("notepad.exe"), &HSTRING::from(path.as_os_str()), PCWSTR::null(), SW_SHOWNORMAL);
        }
    }
}

#[allow(dead_code)]
pub fn bool_ok(b: BOOL) -> bool {
    b.as_bool()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkeys_parse() {
        assert_eq!(parse_hotkey("Ctrl+Space"), Some((MOD_NOREPEAT | MOD_CONTROL, VK_SPACE.0 as u32)));
        assert_eq!(parse_hotkey("alt+shift+k"), Some((MOD_NOREPEAT | MOD_ALT | MOD_SHIFT, 'K' as u32)));
        assert_eq!(parse_hotkey("Win+F9").map(|h| h.1), Some(VK_F9.0 as u32));
        assert_eq!(parse_hotkey("Ctrl+Banana"), None);
    }
}

// ---------------- start with Windows ----------------

const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");

pub fn autostart_enabled() -> bool {
    use windows::Win32::System::Registry::*;
    unsafe {
        let mut size = 0u32;
        RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, w!("Rustpaw"), RRF_RT_REG_SZ, None, None, Some(&mut size)).is_ok()
    }
}

/// Add or remove Rustpaw from HKCU\...\Run (per user, no admin needed).
pub fn set_autostart(on: bool) -> bool {
    use windows::Win32::System::Registry::*;
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, None, KEY_SET_VALUE, &mut key).is_err() {
            return false;
        }
        let ok = if on {
            let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
            let val: Vec<u16> = format!("\"{exe}\"").encode_utf16().chain(std::iter::once(0)).collect();
            let bytes = std::slice::from_raw_parts(val.as_ptr() as *const u8, val.len() * 2);
            RegSetValueExW(key, w!("Rustpaw"), None, REG_SZ, Some(bytes)).is_ok()
        } else {
            let r = RegDeleteValueW(key, w!("Rustpaw"));
            r.is_ok() || r == ERROR_FILE_NOT_FOUND
        };
        let _ = RegCloseKey(key);
        ok
    }
}
