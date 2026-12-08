//! Operating-system actions and screen targets. Windows is implemented through the `windows`
//! crate; other platforms get stubs until the macOS port (objc2) lands.

use crate::protocol::{Target, TargetKind};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub name: String,
    /// What to hand to ShellExecute: `shell:AppsFolder\<AppUserModelID or path>`.
    pub launch: String,
}

/// Desktop folders (the local one and OneDrive's).
pub fn desktop_dirs() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = dirs::desktop_dir().into_iter().collect();
    if let Some(h) = dirs::home_dir() {
        let od = h.join("OneDrive").join("Desktop");
        if od.exists() && !v.contains(&od) {
            v.push(od);
        }
    }
    v
}

pub fn is_on_desktop(p: &Path) -> bool {
    let parent = p.parent().map(|x| x.to_string_lossy().to_lowercase());
    desktop_dirs().iter().any(|d| Some(d.to_string_lossy().to_lowercase()) == parent)
}

#[cfg(windows)]
mod imp {
    use super::*;
    use windows::core::{Interface, HSTRING, PCWSTR, PWSTR};
    use windows::Win32::Foundation::{HWND, POINT, RECT};
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::Common::*;
    use windows::Win32::UI::Shell::*;
    use windows::Win32::UI::WindowsAndMessaging::*;

    struct ComGuard;
    impl ComGuard {
        fn new() -> Self {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            }
            ComGuard
        }
    }
    impl Drop for ComGuard {
        fn drop(&mut self) {
            unsafe { CoUninitialize() }
        }
    }

    pub fn shell_open(target: &str) -> Result<(), String> {
        let _com = ComGuard::new();
        let r = unsafe { ShellExecuteW(None, &HSTRING::from("open"), &HSTRING::from(target), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
        if r.0 as isize > 32 {
            Ok(())
        } else {
            Err(format!("Windows couldn't open {target} (code {})", r.0 as isize))
        }
    }

    pub fn reveal(path: &Path) -> Result<(), String> {
        let _com = ComGuard::new();
        unsafe {
            let pidl = ILCreateFromPathW(&HSTRING::from(path.as_os_str()));
            if pidl.is_null() {
                return Err(format!("couldn't find {}", path.display()));
            }
            let r = SHOpenFolderAndSelectItems(pidl, None, 0);
            ILFree(Some(pidl));
            r.map_err(|e| e.message().to_string())
        }
    }

    pub fn taskbar_rect() -> Option<(i32, i32, i32, i32)> {
        unsafe {
            let mut abd = APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, ..Default::default() };
            if SHAppBarMessage(ABM_GETTASKBARPOS, &mut abd) != 0 {
                let r = abd.rc;
                return Some((r.left, r.top, r.right, r.bottom));
            }
        }
        None
    }

    fn pwstr_take(p: PWSTR) -> String {
        unsafe {
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as _));
            s
        }
    }

    /// Every launchable app, from the shell's AppsFolder (Start menu apps, including Store apps).
    pub fn list_apps() -> Vec<App> {
        let _com = ComGuard::new();
        let mut out = Vec::new();
        unsafe {
            let Ok(folder) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from("shell:AppsFolder"), None) else { return out };
            let Ok(en) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else { return out };
            loop {
                let mut items = [None];
                let mut fetched = 0u32;
                if en.Next(&mut items, Some(&mut fetched)).is_err() || fetched == 0 {
                    break;
                }
                let Some(item) = items[0].take() else { break };
                let name = item.GetDisplayName(SIGDN_NORMALDISPLAY).map(pwstr_take).unwrap_or_default();
                let id = item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING).map(pwstr_take).unwrap_or_default();
                if !name.is_empty() && !id.is_empty() {
                    out.push(App { name, launch: format!("shell:AppsFolder\\{id}") });
                }
            }
        }
        out
    }

    /// Screen position of a desktop icon by file name, through the desktop's IFolderView.
    pub fn desktop_icon_pos(file_name: &str) -> Option<(i32, i32)> {
        let _com = ComGuard::new();
        unsafe {
            let sw: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER).ok()?;
            let loc = windows::Win32::System::Variant::VARIANT::from(CSIDL_DESKTOP as i32);
            let empty = windows::Win32::System::Variant::VARIANT::default();
            let mut hwnd = 0i32;
            let disp = sw.FindWindowSW(&loc, &empty, SWC_DESKTOP, &mut hwnd, SWFO_NEEDDISPATCH).ok()?;
            let sp: IServiceProvider = disp.cast().ok()?;
            let browser: IShellBrowser = sp.QueryService(&SID_STopLevelBrowser).ok()?;
            let view = browser.QueryActiveShellView().ok()?;
            let fv: IFolderView = view.cast().ok()?;
            let folder: IShellFolder = fv.GetFolder().ok()?;
            let items: IEnumIDList = fv.Items(SVGIO_ALLVIEW).ok()?;
            let want = file_name.to_lowercase();
            let want_stem = Path::new(&want).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let mut found = None;
            loop {
                let mut pidl = [std::ptr::null_mut()];
                let mut n = 0u32;
                if items.Next(&mut pidl, Some(&mut n)).is_err() || n == 0 {
                    break;
                }
                let child = pidl[0];
                let mut sr = STRRET::default();
                let name = if folder.GetDisplayNameOf(child, SHGDNF(SHGDN_INFOLDER.0 | SHGDN_FORPARSING.0), &mut sr).is_ok() {
                    let mut out = PWSTR::null();
                    if StrRetToStrW(&mut sr, Some(child), &mut out).is_ok() {
                        pwstr_take(out)
                    } else {
                        String::new()
                    }
                } else {
                    String::new()
                };
                let lname = name.to_lowercase();
                if found.is_none() && (lname == want || lname == want_stem) {
                    if let Ok(pt) = fv.GetItemPosition(child) {
                        found = Some(pt);
                    }
                }
                CoTaskMemFree(Some(child as _));
                if found.is_some() {
                    break;
                }
            }
            let pt = found?;
            let mut spacing = POINT { x: 76, y: 96 };
            let _ = fv.GetSpacing(&mut spacing);
            // the icon position is relative to the desktop list view
            let lv = desktop_listview();
            let mut p = POINT { x: pt.x + spacing.x / 2, y: pt.y + spacing.y / 3 };
            if let Some(lv) = lv {
                let _ = windows::Win32::Graphics::Gdi::ClientToScreen(lv, &mut p);
            }
            Some((p.x, p.y))
        }
    }

    fn desktop_listview() -> Option<HWND> {
        unsafe {
            let progman = FindWindowW(&HSTRING::from("Progman"), PCWSTR::null()).ok()?;
            let mut defview = FindWindowExW(Some(progman), None, &HSTRING::from("SHELLDLL_DefView"), PCWSTR::null()).ok();
            if defview.is_none() {
                // with a slideshow wallpaper the view lives under a WorkerW
                let mut worker = FindWindowExW(None, None, &HSTRING::from("WorkerW"), PCWSTR::null()).ok();
                while let Some(w) = worker {
                    if let Ok(d) = FindWindowExW(Some(w), None, &HSTRING::from("SHELLDLL_DefView"), PCWSTR::null()) {
                        defview = Some(d);
                        break;
                    }
                    worker = FindWindowExW(None, Some(w), &HSTRING::from("WorkerW"), PCWSTR::null()).ok();
                }
            }
            FindWindowExW(defview, None, &HSTRING::from("SysListView32"), PCWSTR::null()).ok()
        }
    }

    pub fn primary_work_area() -> (i32, i32, i32, i32) {
        unsafe {
            let mut r = RECT::default();
            if SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut r as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)).is_ok() {
                (r.left, r.top, r.right, r.bottom)
            } else {
                (0, 0, 1920, 1040)
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;
    pub fn shell_open(target: &str) -> Result<(), String> {
        std::process::Command::new("open").arg(target).spawn().map(|_| ()).map_err(|e| e.to_string())
    }
    pub fn reveal(path: &Path) -> Result<(), String> {
        std::process::Command::new("open").arg("-R").arg(path).spawn().map(|_| ()).map_err(|e| e.to_string())
    }
    pub fn taskbar_rect() -> Option<(i32, i32, i32, i32)> {
        None
    }
    pub fn list_apps() -> Vec<App> {
        vec![]
    }
    pub fn desktop_icon_pos(_file_name: &str) -> Option<(i32, i32)> {
        None
    }
    pub fn primary_work_area() -> (i32, i32, i32, i32) {
        (0, 0, 1440, 900)
    }
}

pub use imp::{desktop_icon_pos, list_apps, primary_work_area, reveal, shell_open, taskbar_rect};

/// This process's working set (resident RAM) in MB.
#[cfg(windows)]
pub fn process_ram_mb() -> Option<f64> {
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::GetCurrentProcess;
    unsafe {
        let mut c = PROCESS_MEMORY_COUNTERS { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
        GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb).ok()?;
        Some(c.WorkingSetSize as f64 / (1024.0 * 1024.0))
    }
}

#[cfg(not(windows))]
pub fn process_ram_mb() -> Option<f64> {
    None
}

/// Where the cat should walk for an app launch: the middle of the taskbar.
pub fn taskbar_target() -> Target {
    match taskbar_rect() {
        Some((l, t, r, b)) => Target { x: (l + r) / 2, y: (t + b) / 2, kind: TargetKind::Taskbar },
        None => {
            let (l, _, r, b) = primary_work_area();
            Target { x: (l + r) / 2, y: b, kind: TargetKind::Taskbar }
        }
    }
}

/// Where a file "is" on screen: its desktop icon if it has one, else the taskbar (where the
/// Explorer window will open). Blocking: call from a blocking task.
pub fn locate(path: &Path) -> Target {
    if is_on_desktop(path) {
        if let Some(name) = path.file_name() {
            if let Some((x, y)) = desktop_icon_pos(&name.to_string_lossy()) {
                return Target { x, y, kind: TargetKind::DesktopIcon };
            }
        }
    }
    taskbar_target()
}
