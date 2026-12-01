//! Safe Windows Taskbar & Desktop Icon hiding, crash-recovery watchdog
//! (`--taskbar-guard`), and primary-monitor top/bottom AppBar work-area reservation.
use crate::model::wide;
use std::{
    mem::{size_of, zeroed},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::atomic::{AtomicIsize, AtomicU64, Ordering},
};
use windows_sys::Win32::{
    Foundation::*,
    System::Threading::*,
    UI::{Shell::*, WindowsAndMessaging::*},
};

pub const SHELL_EVENT_MSG: u32 = WM_APP + 255;

#[link(name = "wtsapi32")]
extern "system" {
    fn WTSRegisterSessionNotification(hwnd: HWND, dwflags: u32) -> BOOL;
    fn WTSUnRegisterSessionNotification(hwnd: HWND) -> BOOL;
}

#[link(name = "user32")]
extern "system" {
    fn SetWinEventHook(
        event_min: u32,
        event_max: u32,
        hmod_win_event_proc: HMODULE,
        pfn_win_event_proc: Option<
            unsafe extern "system" fn(
                hwineventhook: isize,
                event: u32,
                hwnd: HWND,
                id_object: i32,
                id_child: i32,
                id_event_thread: u32,
                dwms_event_time: u32,
            ),
        >,
        id_process: u32,
        id_thread: u32,
        dw_flags: u32,
    ) -> isize;
    fn UnhookWinEvent(hwineventhook: isize) -> BOOL;
}

pub unsafe fn register_session_notifications(hwnd: HWND) {
    if !hwnd.is_null() {
        let _ = WTSRegisterSessionNotification(hwnd, 0 /* NOTIFY_FOR_THIS_SESSION */);
    }
}

pub unsafe fn unregister_session_notifications(hwnd: HWND) {
    if !hwnd.is_null() {
        let _ = WTSUnRegisterSessionNotification(hwnd);
    }
}

static SHELL_HOOK_TARGET: AtomicIsize = AtomicIsize::new(0);
static SHELL_HOOK_LAST_FG: AtomicIsize = AtomicIsize::new(0);
static SHELL_HOOK_LAST_MS: AtomicU64 = AtomicU64::new(0);

unsafe extern "system" fn win_event_proc(
    _hook: isize,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _thread: u32,
    ms: u32,
) {
    if id_object != 0 /* OBJID_WINDOW */ || hwnd.is_null() {
        return;
    }
    let target = SHELL_HOOK_TARGET.load(Ordering::Relaxed) as HWND;
    if target.is_null() {
        return;
    }
    if event == 0x0003 /* EVENT_SYSTEM_FOREGROUND */ {
        SHELL_HOOK_LAST_FG.store(hwnd as isize, Ordering::Release);
    }
    // Debounce burst events to <= ~33Hz so WinEventHook stays near 0% CPU.
    let prev = SHELL_HOOK_LAST_MS.load(Ordering::Relaxed);
    let now = ms as u64;
    if now.wrapping_sub(prev) >= 30 || event == 0x0003 {
        SHELL_HOOK_LAST_MS.store(now, Ordering::Relaxed);
        PostMessageW(target, SHELL_EVENT_MSG, event as usize, hwnd as isize);
    }
}

/// Zero-polling `SetWinEventHook` listener for `EVENT_SYSTEM_FOREGROUND` (Alt+Tab / focus / fullscreen)
/// and `EVENT_SYSTEM_MOVESIZEEND` (Snap / Maximize / Fullscreen transitions).
pub struct ShellEventHook {
    h_fg: isize,
    h_move: isize,
}

impl ShellEventHook {
    pub unsafe fn start(target_hwnd: HWND) -> Self {
        SHELL_HOOK_TARGET.store(target_hwnd as isize, Ordering::Release);
        const WINEVENT_OUTOFCONTEXT: u32 = 0x0000;
        const WINEVENT_SKIPOWNPROCESS: u32 = 0x0002;
        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        let h_fg = SetWinEventHook(0x0003, 0x0003, null_mut(), Some(win_event_proc), 0, 0, flags);
        let h_move = SetWinEventHook(0x000B, 0x000B, null_mut(), Some(win_event_proc), 0, 0, flags);
        Self { h_fg, h_move }
    }
}

impl Drop for ShellEventHook {
    fn drop(&mut self) {
        unsafe {
            SHELL_HOOK_TARGET.store(0, Ordering::Release);
            if self.h_fg != 0 {
                UnhookWinEvent(self.h_fg);
            }
            if self.h_move != 0 {
                UnhookWinEvent(self.h_move);
            }
        }
    }
}

/// UIPI-safe window activation: restores if minimized and brings to foreground without
/// blocking or crashing when the current foreground window runs as Administrator (UAC).
pub unsafe fn focus_window_safe(hwnd: HWND) -> bool {
    if hwnd.is_null() || IsWindow(hwnd) == 0 {
        return false;
    }
    if IsIconic(hwnd) != 0 {
        ShowWindowAsync(hwnd, SW_RESTORE);
    }
    let _ = AllowSetForegroundWindow(ASFW_ANY);
    let _ = BringWindowToTop(hwnd);
    SetForegroundWindow(hwnd) != 0
}

const GUARD_FLAG: &str = "--taskbar-guard";
const RESTORE_FLAG: &str = "--restore";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const PROCESS_SYNCHRONIZE: u32 = 0x0010_0000;

fn lock_file_path(root: &Path) -> PathBuf {
    root.join("config/taskbar-hidden.lock")
}

/// Called at the very start of `main()`.
/// - `lumen.exe --restore`: immediately restores `Shell_TrayWnd`, `SysListView32`, and workarea.
/// - `lumen.exe --taskbar-guard <pid> <lock_path>`: blocks silently until `<pid>` exits;
///   if `<lock_path>` still exists, immediately restores the Windows shell and exits.
pub fn dispatch_guard() -> bool {
    let mut args = std::env::args_os();
    let _exe = args.next();
    let Some(flag) = args.next() else {
        return false;
    };
    if flag == RESTORE_FLAG {
        let root = crate::model::root();
        let lock = lock_file_path(&root);
        if let Ok(text) = std::fs::read_to_string(&lock) {
            if let Some(rc) = parse_saved_workarea(&text) {
                unsafe {
                    restore_workarea_rect(rc);
                }
            }
        }
        unsafe {
            restore_shell_now();
        }
        let _ = std::fs::remove_file(&lock);
        return true;
    }
    if flag != GUARD_FLAG {
        return false;
    }
    let Some(pid_arg) = args.next() else {
        return true;
    };
    let Ok(pid) = pid_arg.to_string_lossy().parse::<u32>() else {
        return true;
    };
    let lock_path = args.next().map(PathBuf::from);
    unsafe {
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !handle.is_null() {
            WaitForSingleObject(handle, INFINITE);
            CloseHandle(handle);
        }
        let should_restore = lock_path.as_ref().map(|p| p.exists()).unwrap_or(true);
        if should_restore {
            if let Some(p) = &lock_path {
                if let Ok(text) = std::fs::read_to_string(p) {
                    if let Some(rc) = parse_saved_workarea(&text) {
                        restore_workarea_rect(rc);
                    }
                }
            }
            restore_shell_now();
            if let Some(p) = lock_path {
                let _ = std::fs::remove_file(p);
            }
        }
    }
    true
}

/// Finds the Windows Desktop icon ListView (`SHELLDLL_DefView` -> `SysListView32`)
/// without modifying or deleting any shortcut files on disk.
unsafe fn find_desktop_listview() -> HWND {
    let progman = FindWindowW(wide("Progman").as_ptr(), null());
    if !progman.is_null() {
        let def = FindWindowExW(progman, null_mut(), wide("SHELLDLL_DefView").as_ptr(), null());
        if !def.is_null() {
            let lv = FindWindowExW(def, null_mut(), wide("SysListView32").as_ptr(), null());
            if !lv.is_null() {
                return lv;
            }
        }
    }
    let mut found: HWND = null_mut();
    extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        unsafe {
            let def = FindWindowExW(hwnd, null_mut(), wide("SHELLDLL_DefView").as_ptr(), null());
            if !def.is_null() {
                let lv = FindWindowExW(def, null_mut(), wide("SysListView32").as_ptr(), null());
                if !lv.is_null() {
                    *(lparam as *mut HWND) = lv;
                    return 0;
                }
            }
            1
        }
    }
    EnumWindows(Some(cb), &mut found as *mut HWND as LPARAM);
    found
}

/// Restores the primary Windows taskbar immediately and idempotently.
pub unsafe fn restore_taskbar_now() {
    let tray = FindWindowW(wide("Shell_TrayWnd").as_ptr(), null_mut());
    if !tray.is_null() {
        ShowWindow(tray, SW_SHOW);
    }
}

/// Restores the Windows Desktop icons (`SysListView32`) immediately and idempotently.
pub unsafe fn restore_desktop_icons_now() {
    let lv = find_desktop_listview();
    if !lv.is_null() {
        ShowWindow(lv, SW_SHOW);
    }
}

/// Restores both the Windows taskbar and Desktop icons.
pub unsafe fn restore_shell_now() {
    restore_taskbar_now();
    restore_desktop_icons_now();
}

/// Restores Taskbar, Desktop icons, AND saved `SPI_SETWORKAREA` from lock file (panic / crash recovery).
pub unsafe fn restore_shell_and_workarea(root: &Path) {
    let lock = lock_file_path(root);
    if let Ok(text) = std::fs::read_to_string(&lock) {
        if let Some(rc) = parse_saved_workarea(&text) {
            restore_workarea_rect(rc);
        }
    }
    restore_shell_now();
    let _ = std::fs::remove_file(&lock);
}

/// Checks for a stale shell-hidden lock file left by a **dead** previous process and restores.
/// Safe even if invoked while another live instance holds the lock: checks whether the recorded
/// PID is still running before touching `Shell_TrayWnd` or Desktop icons!
pub fn recover_on_startup(root: &Path) {
    let lock = lock_file_path(root);
    let Ok(text) = std::fs::read_to_string(&lock) else {
        return;
    };
    if let Ok(pid) = text.trim().parse::<u32>() {
        if pid != 0 && pid != std::process::id() {
            unsafe {
                let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
                if !h.is_null() {
                    let wait = WaitForSingleObject(h, 0);
                    CloseHandle(h);
                    if wait == WAIT_TIMEOUT {
                        // Recorded PID is still alive — do NOT restore its shell state!
                        return;
                    }
                }
            }
        }
    }
    if let Some(rc) = parse_saved_workarea(&text) {
        unsafe {
            restore_workarea_rect(rc);
        }
    }
    unsafe {
        restore_shell_now();
    }
    let _ = std::fs::remove_file(lock);
}

fn parse_saved_workarea(text: &str) -> Option<RECT> {
    let line = text.lines().nth(1)?;
    let nums: Vec<i32> = line.split(',').filter_map(|s| s.trim().parse().ok()).collect();
    if nums.len() == 4 && nums[2] > nums[0] && nums[3] > nums[1] {
        Some(RECT {
            left: nums[0],
            top: nums[1],
            right: nums[2],
            bottom: nums[3],
        })
    } else {
        None
    }
}

unsafe fn restore_workarea_rect(mut rc: RECT) {
    SystemParametersInfoW(SPI_SETWORKAREA, 0, &mut rc as *mut RECT as _, 0);
    SendNotifyMessageW(HWND_BROADCAST, WM_SETTINGCHANGE, SPI_SETWORKAREA as usize, 0);
}

/// Runs `SPI_SETWORKAREA` + broadcast on a dedicated background worker so toggling
/// Windows Taskbar hiding NEVER freezes the UI thread for 500–2000ms.
fn apply_workarea_async(rc: RECT) {
    use std::sync::{mpsc, OnceLock};
    static TX: OnceLock<mpsc::Sender<RECT>> = OnceLock::new();
    let tx = TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<RECT>();
        let _ = std::thread::Builder::new()
            .name("lumen-shell-workarea".into())
            .spawn(move || {
                while let Ok(mut latest) = rx.recv() {
                    while let Ok(newer) = rx.try_recv() {
                        latest = newer;
                    }
                    unsafe {
                        restore_workarea_rect(latest);
                    }
                }
            });
        tx
    });
    let _ = tx.send(rc);
}

/// Manages hiding/restoring the primary Windows taskbar & Desktop icons with a crash-recovery guard.
pub struct TaskbarController {
    root: PathBuf,
    taskbar_hidden: bool,
    peek_active: bool,
    desktop_icons_hidden: bool,
    saved_workarea: Option<RECT>,
    guard_spawned: bool,
}

impl TaskbarController {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            taskbar_hidden: false,
            peek_active: false,
            desktop_icons_hidden: false,
            saved_workarea: None,
            guard_spawned: false,
        }
    }

    pub fn is_peeking(&self) -> bool {
        self.peek_active
    }

    pub fn is_taskbar_hidden(&self) -> bool {
        self.taskbar_hidden
    }

    /// Temporarily shows or re-hides the Windows Taskbar for quick access to Unikey/EVKey/Zalo/USB
    /// without altering the user's saved `hide_taskbar` setting or crash-guard lock.
    pub unsafe fn set_peek(&mut self, peek: bool) {
        if !self.taskbar_hidden {
            self.peek_active = false;
            return;
        }
        if self.peek_active == peek {
            return;
        }
        self.peek_active = peek;
        let tray = FindWindowW(wide("Shell_TrayWnd").as_ptr(), null_mut());
        if !tray.is_null() {
            if peek {
                ShowWindow(tray, SW_SHOW);
                SetForegroundWindow(tray);
            } else {
                ShowWindow(tray, SW_HIDE);
            }
        }
    }

    /// Re-applies hiding cleanly after `explorer.exe` restarts (`TaskbarCreated`).
    pub unsafe fn reapply_after_explorer_restart(
        &mut self,
        hide_taskbar: bool,
        reserve_bottom: bool,
        hide_desktop_icons: bool,
    ) {
        self.taskbar_hidden = false;
        self.peek_active = false;
        self.desktop_icons_hidden = false;
        self.set_hidden(hide_taskbar, reserve_bottom);
        self.set_desktop_icons_hidden(hide_desktop_icons);
    }

    unsafe fn ensure_guard_and_lock(&mut self) {
        let lock = lock_file_path(&self.root);
        if let Some(parent) = lock.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let body = if let Some(rc) = self.saved_workarea {
            format!(
                "{}\n{},{},{},{}\n",
                std::process::id(),
                rc.left,
                rc.top,
                rc.right,
                rc.bottom
            )
        } else {
            format!("{}\n", std::process::id())
        };
        let _ = std::fs::write(&lock, body);
        if !self.guard_spawned {
            self.spawn_guard(&lock);
        }
    }

    unsafe fn cleanup_lock_if_idle(&mut self) {
        if !self.taskbar_hidden && !self.desktop_icons_hidden {
            let _ = std::fs::remove_file(lock_file_path(&self.root));
        }
    }

    pub unsafe fn set_hidden(&mut self, hide: bool, reserve_bottom: bool) {
        if hide == self.taskbar_hidden {
            return;
        }
        if hide {
            if self.saved_workarea.is_none() {
                let mut cur: RECT = zeroed();
                if SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut cur as *mut _ as _, 0) != 0 {
                    self.saved_workarea = Some(cur);
                }
            }
            self.ensure_guard_and_lock();
            let tray = FindWindowW(wide("Shell_TrayWnd").as_ptr(), null_mut());
            if !tray.is_null() {
                ShowWindow(tray, SW_HIDE);
                self.taskbar_hidden = true;
            }
            if !reserve_bottom {
                self.expand_workarea_bottom();
            }
        } else {
            restore_taskbar_now();
            if let Some(rc) = self.saved_workarea.take() {
                apply_workarea_async(rc);
            }
            self.taskbar_hidden = false;
            self.cleanup_lock_if_idle();
        }
    }

    unsafe fn expand_workarea_bottom(&self) {
        let (mon, _) = primary_monitor_rect();
        let mut cur: RECT = zeroed();
        if SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut cur as *mut _ as _, 0) != 0
            && cur.bottom < mon.bottom
        {
            cur.bottom = mon.bottom;
            apply_workarea_async(cur);
        }
    }

    pub unsafe fn set_desktop_icons_hidden(&mut self, hide: bool) {
        if hide == self.desktop_icons_hidden {
            return;
        }
        if hide {
            self.ensure_guard_and_lock();
            let lv = find_desktop_listview();
            if !lv.is_null() {
                ShowWindow(lv, SW_HIDE);
                self.desktop_icons_hidden = true;
            }
        } else {
            restore_desktop_icons_now();
            self.desktop_icons_hidden = false;
            self.cleanup_lock_if_idle();
        }
    }

    pub unsafe fn restore(&mut self) {
        restore_shell_now();
        if let Some(rc) = self.saved_workarea.take() {
            restore_workarea_rect(rc);
        }
        let _ = std::fs::remove_file(lock_file_path(&self.root));
        self.taskbar_hidden = false;
        self.peek_active = false;
        self.desktop_icons_hidden = false;
    }

    fn spawn_guard(&mut self, lock: &Path) {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let pid = std::process::id().to_string();
        if std::process::Command::new(exe)
            .arg(GUARD_FLAG)
            .arg(pid)
            .arg(lock)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .is_ok()
        {
            self.guard_spawned = true;
        }
    }
}

impl Drop for TaskbarController {
    fn drop(&mut self) {
        if self.taskbar_hidden || self.desktop_icons_hidden {
            unsafe {
                self.restore();
            }
        }
    }
}

/// Reserves a top or bottom strip on the primary monitor via `SHAppBarMessage` so
/// maximized windows never sit underneath the Menu Bar or Glass Dock.
pub struct EdgeAppBar {
    hwnd: HWND,
    edge: u32,
    registered: bool,
    last_rect: Option<RECT>,
    callback_msg: u32,
}

pub type TopAppBar = EdgeAppBar;

impl EdgeAppBar {
    pub fn new(hwnd: HWND, callback_msg: u32) -> Self {
        Self::with_edge(hwnd, ABE_TOP, callback_msg)
    }

    pub fn bottom(hwnd: HWND, callback_msg: u32) -> Self {
        Self::with_edge(hwnd, ABE_BOTTOM, callback_msg)
    }

    fn with_edge(hwnd: HWND, edge: u32, callback_msg: u32) -> Self {
        Self {
            hwnd,
            edge,
            registered: false,
            last_rect: None,
            callback_msg,
        }
    }

    pub unsafe fn register(&mut self, rect: RECT) {
        if self.hwnd.is_null() {
            return;
        }
        // Skip synchronous SHAppBarMessage(ABM_SETPOS) broadcast (1.5-2.0s stall!) when unchanged!
        if self.registered {
            if let Some(prev) = self.last_rect {
                if prev.left == rect.left
                    && prev.top == rect.top
                    && prev.right == rect.right
                    && prev.bottom == rect.bottom
                {
                    return;
                }
            }
        }
        let mut abd: APPBARDATA = zeroed();
        abd.cbSize = size_of::<APPBARDATA>() as u32;
        abd.hWnd = self.hwnd;
        abd.uCallbackMessage = self.callback_msg;
        if !self.registered {
            if SHAppBarMessage(ABM_NEW, &mut abd) != 0 {
                self.registered = true;
            }
        }
        if self.registered {
            abd.uEdge = self.edge;
            abd.rc = rect;
            SHAppBarMessage(ABM_QUERYPOS, &mut abd);
            let h = rect.bottom - rect.top;
            if self.edge == ABE_TOP {
                abd.rc.bottom = abd.rc.top + h;
            } else {
                abd.rc.top = abd.rc.bottom - h;
            }
            SHAppBarMessage(ABM_SETPOS, &mut abd);
            self.last_rect = Some(rect);
        }
    }

    pub unsafe fn unregister(&mut self) {
        self.last_rect = None;
        if self.registered && !self.hwnd.is_null() {
            let mut abd: APPBARDATA = zeroed();
            abd.cbSize = size_of::<APPBARDATA>() as u32;
            abd.hWnd = self.hwnd;
            SHAppBarMessage(ABM_REMOVE, &mut abd);
            self.registered = false;
        }
    }
}

impl Drop for EdgeAppBar {
    fn drop(&mut self) {
        unsafe {
            self.unregister();
        }
    }
}

/// Returns the physical bounding rectangle and DPI of the primary monitor.
pub unsafe fn primary_monitor_rect() -> (RECT, f32) {
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    let pt = POINT { x: 0, y: 0 };
    let monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY);
    let mut info: MONITORINFO = zeroed();
    info.cbSize = size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(monitor, &mut info);
    let mut dx = 96u32;
    let mut dy = 96u32;
    let dpi = if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) == 0 && dx > 0 {
        dx as f32 / 96.0
    } else {
        1.0
    };
    (info.rcMonitor, dpi)
}

/// Detects whether a fullscreen app or game is currently covering the primary monitor.
/// Uses `SHQueryUserNotificationState` + foreground window geometry (zero hooks).
pub unsafe fn is_primary_fullscreen(ignore_hwnds: &[HWND]) -> bool {
    let mut state: QUERY_USER_NOTIFICATION_STATE = 0;
    if SHQueryUserNotificationState(&mut state) == 0 {
        if state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_BUSY {
            return true;
        }
    }
    let fg = GetForegroundWindow();
    if fg.is_null() || ignore_hwnds.contains(&fg) {
        return false;
    }
    let mut cls = [0u16; 64];
    let len = GetClassNameW(fg, cls.as_mut_ptr(), cls.len() as i32) as usize;
    let class_name = String::from_utf16_lossy(&cls[..len]);
    if matches!(
        class_name.as_str(),
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
    ) {
        return false;
    }
    let (mon, _) = primary_monitor_rect();
    let mut rc: RECT = zeroed();
    if GetWindowRect(fg, &mut rc) == 0 {
        return false;
    }
    rc.left <= mon.left + 1
        && rc.top <= mon.top + 1
        && rc.right >= mon.right - 1
        && rc.bottom >= mon.bottom - 1
}

/// Returns `true` when the user has focused a native Windows shell overlay
/// (Start Menu, Windows Search, Taskbar, System Tray overflow flyout,
/// Snipping Tool `Win+Shift+S`, or Emoji/Clipboard `Win+.` / `Win+V`).
/// Used for mutual exclusion so the Mac Dock slides away and never steals focus.
pub unsafe fn is_windows_shell_foreground() -> bool {
    let fg = GetForegroundWindow();
    if fg.is_null() {
        return false;
    }
    let mut cls = [0u16; 96];
    let len = GetClassNameW(fg, cls.as_mut_ptr(), cls.len() as i32) as usize;
    let cname = String::from_utf16_lossy(&cls[..len]);
    if matches!(
        cname.as_str(),
        "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "NotifyIconOverflowWindow"
            | "TopLevelWindowForOverflowXamlIsland"
            | "TrayNotifyWnd"
            | "Shell_InputSwitchTopLevelWindow"
            | "XamlExplorerHostIslandWindow"
            | "Microsoft-Windows-SnipperToolbar"
            | "Microsoft-Windows-SnipperCaptureForm"
    ) {
        return true;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(fg, &mut pid);
    if pid != 0 {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if !h.is_null() {
            let mut buf = [0u16; 260];
            let mut blen = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut blen) != 0;
            CloseHandle(h);
            if ok && blen > 0 {
                let exe = String::from_utf16_lossy(&buf[..blen as usize]).to_ascii_lowercase();
                if exe.ends_with("\\startmenuexperiencehost.exe")
                    || exe.ends_with("\\searchhost.exe")
                    || exe.ends_with("\\shellexperiencehost.exe")
                    || exe.ends_with("\\searchapp.exe")
                    || exe.ends_with("\\screenclippinghost.exe")
                    || exe.ends_with("\\textinputhost.exe")
                {
                    return true;
                }
            }
        }
    }
    false
}
