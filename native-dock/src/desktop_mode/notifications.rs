//! macOS-style Notification System for Lumina Desktop Mode (Pro).
//! - Live WinRT `UserNotificationListener` worker thread (0% idle CPU, zero hooks).
//! - 120Hz VSync Top-Right Glass Notification Banner (5s auto-dismiss, hover-pause).
//! - Notification Center Popover anchored below the Menu Bar Bell icon (up to 25 recent).
//! - Optional duplicate Windows bottom-right Toast suppression + 1-click permission helper.
use super::{
    config::{Config, NotificationStyle},
    dock::extract_clean_icon_rgba,
    icons,
    menubar::{open_uri, BAR_HEIGHT_DIP},
    rgb,
    taskbar::{focus_window_safe, primary_monitor_rect},
};
use crate::{
    compositor::Buffer,
    model::wide,
    motion::{pace_vsync, FrameClock},
    render::{self, Canvas, Image},
};
use std::{
    cell::RefCell,
    collections::HashSet,
    ffi::c_void,
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{
        Dwm::DwmSetWindowAttribute,
        Gdi::*,
    },
    System::{
        LibraryLoader::GetModuleHandleW,
        SystemInformation::GetLocalTime,
        Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION},
    },
    UI::{
        Input::KeyboardAndMouse::{
            GetCapture, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
        },
        WindowsAndMessaging::*,
    },
};

const BANNER_CARD_W: f32 = 360.0;
const BANNER_PAD_TOP: f32 = 10.0; // Space for floating 20x20 hover close button
const BANNER_PAD_LEFT: f32 = 10.0;
const BANNER_PAD_RIGHT: f32 = 8.0;
const BANNER_PAD_BOTTOM: f32 = 10.0;
const BANNER_STACK_GAP: f32 = 8.0;
const MAX_STACKED_BANNERS: usize = 3;
const CENTER_W: f32 = 356.0;
const CENTER_H: f32 = 408.0;
const TIMER_BANNER_TICK: usize = 1;
const TIMER_BANNER_ANIM: usize = 2;
const MOTION_FRAME: u32 = WM_APP + 252;
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
const VK_ESCAPE_KEY: usize = 0x1B;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotifItem {
    pub id: u32,
    pub app_name: String,
    pub title: String,
    pub body: String,
    pub time_str: String,
    pub icon_rgba: Option<Vec<u8>>,
    pub icon_size: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessState {
    Unknown,
    Allowed,
    Denied,
    Unsupported,
}

enum WorkerCmd {
    RequestAccess,
    Remove(u32),
    ClearAll,
}

enum WorkerMsg {
    Access(AccessState),
    Arrived(NotifItem),
    History(Vec<NotifItem>),
}

pub struct NotificationManager {
    style: NotificationStyle,
    suppress_windows_toast: bool,
    light: bool,
    menu_bar: bool,
    access: AccessState,
    history: Vec<NotifItem>,
    unread: usize,
    stop: Arc<AtomicBool>,
    cmd_tx: Option<Sender<WorkerCmd>>,
    ev_rx: Option<Receiver<WorkerMsg>>,
    banners: Vec<BannerWindow>,
    test_seq: u32,
    center: Option<CenterWindow>,
}

impl NotificationManager {
    pub fn new(config: &Config) -> Self {
        Self {
            style: config.notification_style,
            suppress_windows_toast: config.suppress_windows_toast,
            light: config.theme.is_light(),
            menu_bar: config.menu_bar,
            access: AccessState::Unknown,
            history: Vec::new(),
            unread: 0,
            stop: Arc::new(AtomicBool::new(false)),
            cmd_tx: None,
            ev_rx: None,
            banners: Vec::new(),
            test_seq: 0,
            center: None,
        }
    }

    pub fn unread_count(&self) -> usize {
        self.unread
    }

    pub fn access_state(&self) -> AccessState {
        self.access
    }

    pub unsafe fn start(&mut self, config: &Config) {
        self.update_config(config);
        if self.ev_rx.is_some() {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCmd>();
        let (ev_tx, ev_rx) = mpsc::channel::<WorkerMsg>();

        let _ = thread::Builder::new()
            .name("lumen-notif-worker".into())
            .spawn(move || worker_loop(stop_bg, cmd_rx, ev_tx));

        self.stop = stop;
        self.cmd_tx = Some(cmd_tx);
        self.ev_rx = Some(ev_rx);
    }

    pub unsafe fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.cmd_tx = None;
        self.ev_rx = None;
        self.banners.clear();
        if let Some(c) = &mut self.center {
            c.hide();
        }
    }

    pub unsafe fn update_config(&mut self, config: &Config) {
        self.style = config.notification_style;
        self.suppress_windows_toast = config.suppress_windows_toast;
        self.light = config.theme.is_light();
        self.menu_bar = config.menu_bar;
        for b in &mut self.banners {
            b.set_theme(self.light, self.menu_bar);
        }
        if self.style != NotificationStyle::Banner {
            self.banners.clear();
        }
        if let Some(c) = &mut self.center {
            c.set_theme(self.light, self.menu_bar);
        }
    }

    pub unsafe fn push_test_notification(&mut self) {
        use crate::locale::tr;
        self.test_seq = self.test_seq.wrapping_add(1);
        let samples = [
            (
                "Zalo",
                tr("New message from Minh Anh", "Tin nhắn mới từ Minh Anh"),
                tr(
                    "Hey! Are we still shipping the macOS Sequoia glass banner update tonight?",
                    "Ê tối nay nhớ test thử giao diện thông báo kính mờ macOS Sonoma mới nha, nhìn xịn lắm!",
                ),
            ),
            (
                "Visual Studio Code",
                tr("Release Build Succeeded", "Build Release thành công"),
                tr(
                    "lumen.exe compiled cleanly in 6.2s with 0 errors and < 0.3% idle CPU.",
                    "Biên dịch lumen.exe hoàn tất không lỗi, mức CPU nhàn rỗi chỉ còn dưới 0.3%.",
                ),
            ),
            (
                "Lumina",
                tr("Desktop Mode Ready", "Chế độ Desktop đã sẵn sàng"),
                tr(
                    "Hover to pause & reveal close button, or click to focus the app window.",
                    "Di chuột để tạm dừng và hiện nút đóng × góc trái, bấm vào để mở cửa sổ ứng dụng.",
                ),
            ),
        ];
        let (app, title, body) = samples[(self.test_seq as usize) % samples.len()];
        let icon_rgba = resolve_app_icon_rgba(app);
        let item = NotifItem {
            id: 900_000 + self.test_seq,
            app_name: app.into(),
            title: title.into(),
            body: body.into(),
            time_str: tr("now", "bây giờ").into(),
            icon_rgba,
            icon_size: 96,
        };
        self.history.retain(|n| n.id != item.id);
        self.history.insert(0, item.clone());
        if self.history.len() > 25 {
            self.history.truncate(25);
        }
        self.unread = self.unread.saturating_add(1);
        self.push_banner(item);
        if let Some(c) = &mut self.center {
            if c.is_visible() {
                c.refresh(&self.history, self.access);
            }
        }
    }

    unsafe fn push_banner(&mut self, item: NotifItem) {
        self.banners.retain(|b| !b.is_finished());
        while self.banners.len() >= MAX_STACKED_BANNERS {
            if let Some(mut oldest) = self.banners.pop() {
                oldest.dismiss_now();
            }
        }
        if let Ok(mut b) = BannerWindow::create(self.light, self.menu_bar) {
            b.show_item(item);
            self.banners.insert(0, b);
            self.relayout_banners();
        }
    }

    unsafe fn relayout_banners(&mut self) {
        self.banners.retain(|b| !b.is_finished());
        let top_base = if self.menu_bar {
            BAR_HEIGHT_DIP + 10.0
        } else {
            14.0
        };
        let mut cursor_y = top_base;
        for b in &mut self.banners {
            b.set_target_top_dip(cursor_y);
            cursor_y += b.card_height_dip() + BANNER_STACK_GAP;
        }
    }

    pub fn request_access(&self) {
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.send(WorkerCmd::RequestAccess);
        }
    }

    pub unsafe fn toggle_center(&mut self) {
        self.toggle_center_at(false);
    }

    pub unsafe fn toggle_center_at(&mut self, anchor_left: bool) {
        if self.center.is_none() {
            self.center = CenterWindow::create(self.light, self.menu_bar).ok();
        }
        if let Some(c) = &mut self.center {
            if c.is_visible() {
                c.hide();
            } else {
                self.unread = 0;
                c.show_at(&self.history, self.access, anchor_left);
            }
        }
    }

    /// Polls worker events and returns any newly arrived notifications that should
    /// be displayed inside Dynamic Island when `NotificationStyle::Island` is active.
    pub unsafe fn poll(&mut self) -> (Vec<NotifItem>, bool) {
        let mut island_items = Vec::new();
        let mut unread_changed = false;

        // Prune finished banners and smoothly re-stack remaining ones.
        let prev_banners = self.banners.len();
        self.banners.retain(|b| !b.is_finished());
        if self.banners.len() != prev_banners {
            self.relayout_banners();
        }

        // Suppress duplicate Windows bottom-right toast popups if enabled.
        if self.suppress_windows_toast && self.style != NotificationStyle::Off && self.access == AccessState::Allowed {
            suppress_windows_toast_window();
        }

        // Drain center actions (remove / clear all / grant access)
        let center_actions = self
            .center
            .as_mut()
            .map(|c| c.take_actions())
            .unwrap_or_default();
        for act in center_actions {
            match act {
                CenterAction::Remove(id) => {
                    self.history.retain(|n| n.id != id);
                    if let Some(tx) = &self.cmd_tx {
                        let _ = tx.send(WorkerCmd::Remove(id));
                    }
                    if let Some(c) = &mut self.center {
                        c.refresh(&self.history, self.access);
                    }
                }
                CenterAction::ClearAll => {
                    self.history.clear();
                    self.unread = 0;
                    unread_changed = true;
                    if let Some(tx) = &self.cmd_tx {
                        let _ = tx.send(WorkerCmd::ClearAll);
                    }
                    if let Some(c) = &mut self.center {
                        c.refresh(&self.history, self.access);
                    }
                }
                CenterAction::GrantAccess => {
                    self.request_access();
                    open_uri("ms-settings:notifications");
                }
            }
        }

        let mut msgs = Vec::new();
        if let Some(rx) = &self.ev_rx {
            while let Ok(m) = rx.try_recv() {
                msgs.push(m);
            }
        }
        for m in msgs {
            match m {
                WorkerMsg::Access(st) => {
                    self.access = st;
                    if let Some(c) = &mut self.center {
                        if c.is_visible() {
                            c.refresh(&self.history, self.access);
                        }
                    }
                }
                WorkerMsg::History(list) => {
                    self.history = list;
                    if let Some(c) = &mut self.center {
                        if c.is_visible() {
                            c.refresh(&self.history, self.access);
                        }
                    }
                }
                WorkerMsg::Arrived(item) => {
                    self.history.retain(|n| n.id != item.id);
                    self.history.insert(0, item.clone());
                    if self.history.len() > 25 {
                        self.history.truncate(25);
                    }
                    self.unread = self.unread.saturating_add(1);
                    unread_changed = true;
                    match self.style {
                        NotificationStyle::Banner => {
                            self.push_banner(item);
                        }
                        NotificationStyle::Island => {
                            island_items.push(item);
                        }
                        NotificationStyle::Off => {}
                    }
                    if let Some(c) = &mut self.center {
                        if c.is_visible() {
                            c.refresh(&self.history, self.access);
                        }
                    }
                }
            }
        }
        (island_items, unread_changed)
    }
}

impl Drop for NotificationManager {
    fn drop(&mut self) {
        unsafe {
            self.stop();
        }
    }
}

/// Hides the transient Windows 10/11 bottom-right toast popup window when Lumina
/// is already displaying the notification in macOS Banner / Dynamic Island mode.
unsafe fn suppress_windows_toast_window() {
    for title in ["New notification", "Thông báo mới"] {
        let hwnd = FindWindowW(
            wide("Windows.UI.Core.CoreWindow").as_ptr(),
            wide(title).as_ptr(),
        );
        if !hwnd.is_null() && IsWindowVisible(hwnd) != 0 {
            ShowWindow(hwnd, SW_HIDE);
        }
    }
}

fn await_op<T: windows::core::RuntimeType>(
    op: windows_future::IAsyncOperation<T>,
    stop: &AtomicBool,
) -> Option<T> {
    let deadline = Instant::now() + Duration::from_secs(4);
    while op.Status() == Ok(windows_future::AsyncStatus::Started) {
        if stop.load(Ordering::Relaxed) || Instant::now() >= deadline {
            return None;
        }
        thread::sleep(Duration::from_millis(12));
    }
    op.GetResults().ok()
}

fn worker_loop(stop: Arc<AtomicBool>, cmd_rx: Receiver<WorkerCmd>, ev_tx: Sender<WorkerMsg>) {
    use windows::{
        UI::Notifications::{KnownNotificationBindings, NotificationKinds},
        UI::Notifications::Management::{UserNotificationListener, UserNotificationListenerAccessStatus},
        Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
    };
    let inited = unsafe { RoInitialize(RO_INIT_MULTITHREADED).is_ok() };
    let listener = match UserNotificationListener::Current() {
        Ok(l) => l,
        Err(_) => {
            let _ = ev_tx.send(WorkerMsg::Access(AccessState::Unsupported));
            if inited {
                unsafe { RoUninitialize(); }
            }
            return;
        }
    };

    let map_access = |s: UserNotificationListenerAccessStatus| match s {
        UserNotificationListenerAccessStatus::Allowed => AccessState::Allowed,
        UserNotificationListenerAccessStatus::Denied => AccessState::Denied,
        _ => AccessState::Unknown,
    };

    let mut access = listener
        .GetAccessStatus()
        .map(map_access)
        .unwrap_or(AccessState::Unsupported);
    let _ = ev_tx.send(WorkerMsg::Access(access));

    let mut seen_ids: HashSet<u32> = HashSet::new();
    let mut initial_seeded = false;

    while !stop.load(Ordering::Relaxed) {
        match cmd_rx.recv_timeout(Duration::from_millis(2500)) {
            Ok(WorkerCmd::RequestAccess) => {
                if let Ok(op) = listener.RequestAccessAsync() {
                    if let Some(st) = await_op(op, &stop) {
                        access = map_access(st);
                        let _ = ev_tx.send(WorkerMsg::Access(access));
                    }
                }
            }
            Ok(WorkerCmd::Remove(id)) => {
                let _ = listener.RemoveNotification(id);
            }
            Ok(WorkerCmd::ClearAll) => {
                let _ = listener.ClearNotifications();
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let next_access = listener
                    .GetAccessStatus()
                    .map(map_access)
                    .unwrap_or(access);
                if next_access != access {
                    access = next_access;
                    let _ = ev_tx.send(WorkerMsg::Access(access));
                }
                if access != AccessState::Allowed {
                    continue;
                }
                let Ok(op) = listener.GetNotificationsAsync(NotificationKinds::Toast) else {
                    continue;
                };
                let Some(list) = await_op(op, &stop) else {
                    continue;
                };
                let mut current_items = Vec::new();
                let mut current_ids = HashSet::new();
                let binding_name = KnownNotificationBindings::ToastGeneric().ok();
                for notif in list {
                    let Ok(id) = notif.Id() else { continue };
                    current_ids.insert(id);
                    // Zero redundant WinRT IPC for notifications already processed!
                    if initial_seeded && seen_ids.contains(&id) {
                        continue;
                    }
                    let app_name = notif
                        .AppInfo()
                        .and_then(|a| a.DisplayInfo())
                        .and_then(|d| d.DisplayName())
                        .map(|s| s.to_string())
                        .unwrap_or_else(|_| "Windows".into());
                    let mut texts: Vec<String> = Vec::new();
                    if let Some(bn) = &binding_name {
                        if let Ok(binding) = notif
                            .Notification()
                            .and_then(|n| n.Visual())
                            .and_then(|v| v.GetBinding(bn))
                        {
                            if let Ok(elems) = binding.GetTextElements() {
                                for el in elems {
                                    if let Ok(t) = el.Text() {
                                        let s = t.to_string();
                                        if !s.trim().is_empty() {
                                            texts.push(s.trim().to_owned());
                                        }
                                    }
                                }
                            }
                        }
                    }
                    let title = texts.first().cloned().unwrap_or_else(|| app_name.clone());
                    let body = if texts.len() > 1 {
                        texts[1..].join(" · ")
                    } else {
                        String::new()
                    };
                    let icon_rgba = if initial_seeded && !seen_ids.contains(&id) {
                        unsafe { resolve_app_icon_rgba(&app_name) }
                    } else {
                        None
                    };
                    let item = NotifItem {
                        id,
                        app_name,
                        title,
                        body,
                        time_str: if initial_seeded {
                            crate::locale::tr("now", "bây giờ").into()
                        } else {
                            current_hhmm()
                        },
                        icon_rgba,
                        icon_size: 96,
                    };
                    if initial_seeded && !seen_ids.contains(&id) {
                        let _ = ev_tx.send(WorkerMsg::Arrived(item.clone()));
                    }
                    seen_ids.insert(id);
                    current_items.push(item);
                }
                if !initial_seeded {
                    initial_seeded = true;
                    current_items.reverse();
                    if current_items.len() > 25 {
                        current_items.truncate(25);
                    }
                    let _ = ev_tx.send(WorkerMsg::History(current_items));
                } else {
                    seen_ids.retain(|id| current_ids.contains(id));
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }

    if inited {
        unsafe { RoUninitialize(); }
    }
}

fn current_hhmm() -> String {
    let mut st: SYSTEMTIME = unsafe { zeroed() };
    unsafe { GetLocalTime(&mut st) };
    format!("{:02}:{:02}", st.wHour, st.wMinute)
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_owned()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

// ---------------- macOS Sonoma/Sequoia Frosted Glass Notification Banner ----------------

fn cubic_bezier_out(t: f32) -> f32 {
    // Evaluates cubic-bezier(0.22, 1.0, 0.36, 1.0) via 4 Newton-Raphson iterations.
    let x = t.clamp(0.0, 1.0);
    let mut u = x;
    for _ in 0..4 {
        let inv = 1.0 - u;
        let bx = 3.0 * inv * inv * u * 0.22 + 3.0 * inv * u * u * 0.36 + u * u * u;
        let dbx = 3.0 * inv * inv * 0.22 + 6.0 * inv * u * (0.36 - 0.22) + 3.0 * u * u * (1.0 - 0.36);
        if dbx.abs() < 1e-5 {
            break;
        }
        u = (u - (bx - x) / dbx).clamp(0.0, 1.0);
    }
    let inv = 1.0 - u;
    (3.0 * inv * inv * u * 1.0 + 3.0 * inv * u * u * 1.0 + u * u * u).clamp(0.0, 1.0)
}

fn wrap_two_lines(text: &str, max_chars_per_line: usize) -> Vec<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in trimmed.split_whitespace() {
        let next_len = if cur.is_empty() {
            word.chars().count()
        } else {
            cur.chars().count() + 1 + word.chars().count()
        };
        if next_len <= max_chars_per_line {
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur.push_str(word);
        } else if lines.is_empty() {
            if cur.is_empty() {
                lines.push(clip(word, max_chars_per_line));
            } else {
                lines.push(std::mem::take(&mut cur));
                cur.push_str(word);
            }
        } else {
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur.push_str(word);
            lines.push(clip(&cur, max_chars_per_line));
            return lines;
        }
    }
    if !cur.is_empty() {
        lines.push(clip(&cur, max_chars_per_line));
    }
    lines.truncate(2);
    lines
}

fn card_height_for_item(item: &NotifItem) -> f32 {
    let body_lines = wrap_two_lines(&item.body, 40).len();
    match body_lines {
        0 => 72.0,
        1 => 86.0,
        _ => 104.0,
    }
}

fn gradient_accent_for_app(app: &str) -> u32 {
    let mut h = 2166136261u32;
    for b in app.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(16777619);
    }
    const PALETTE: [u32; 6] = [
        rgb(59, 130, 246),  // Sonoma Blue
        rgb(16, 185, 129),  // Emerald
        rgb(139, 92, 246),  // Indigo/Violet
        rgb(245, 158, 11),  // Amber
        rgb(236, 72, 153),  // Rose
        rgb(14, 165, 233),  // Sky
    ];
    PALETTE[(h as usize) % PALETTE.len()]
}

fn round_rgba_to_squircle(rgba: &mut [u8], size: u32, radius_frac: f32) {
    let s = size as f32;
    let r = (s * radius_frac).max(1.0);
    for y in 0..size {
        for x in 0..size {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let dx = if fx < r {
                r - fx
            } else if fx > s - r {
                fx - (s - r)
            } else {
                0.0
            };
            let dy = if fy < r {
                r - fy
            } else if fy > s - r {
                fy - (s - r)
            } else {
                0.0
            };
            if dx > 0.0 && dy > 0.0 {
                let dist = (dx * dx + dy * dy).sqrt();
                let cov = (r + 0.5 - dist).clamp(0.0, 1.0);
                let idx = ((y * size + x) * 4) as usize;
                rgba[idx + 3] = ((rgba[idx + 3] as f32) * cov).round() as u8;
            }
        }
    }
}

/// Finds a visible top-level window matching `app_name` (by process stem or window title)
/// and returns its `(HWND, exe_path)` for real icon extraction and click-to-focus.
unsafe fn find_window_for_app(app_name: &str) -> Option<(HWND, String)> {
    let needle = app_name.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return None;
    }
    struct Search {
        needle: String,
        found: Option<(HWND, String)>,
    }
    extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        unsafe {
            if IsWindowVisible(hwnd) == 0 {
                return 1;
            }
            let search = &mut *(lparam as *mut Search);
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == 0 || pid == std::process::id() {
                return 1;
            }
            let mut exe = String::new();
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if !h.is_null() {
                let mut buf = [0u16; 260];
                let mut len = buf.len() as u32;
                if QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0 && len > 0 {
                    exe = String::from_utf16_lossy(&buf[..len as usize]);
                }
                CloseHandle(h);
            }
            let stem = std::path::Path::new(&exe)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let mut tbuf = [0u16; 128];
            let tlen = GetWindowTextW(hwnd, tbuf.as_mut_ptr(), tbuf.len() as i32);
            let title = if tlen > 0 {
                String::from_utf16_lossy(&tbuf[..tlen as usize]).to_ascii_lowercase()
            } else {
                String::new()
            };
            let matched = (!stem.is_empty()
                && (search.needle.contains(&stem)
                    || stem.contains(&search.needle)
                    || (search.needle.contains("visual studio code") && stem == "code")
                    || (search.needle.contains("cốc cốc") && stem == "browser")))
                || (!title.is_empty() && title.contains(&search.needle));
            if matched {
                search.found = Some((hwnd, exe));
                return 0;
            }
            1
        }
    }
    let mut search = Search { needle, found: None };
    EnumWindows(Some(cb), &mut search as *mut Search as LPARAM);
    search.found
}

unsafe fn resolve_app_icon_rgba(app_name: &str) -> Option<Vec<u8>> {
    let (_, exe) = find_window_for_app(app_name)?;
    if exe.is_empty() {
        return None;
    }
    let mut rgba = extract_clean_icon_rgba(&exe, 96)?;
    round_rgba_to_squircle(&mut rgba, 96, 9.0 / 38.0);
    Some(rgba)
}

unsafe fn apply_dwm_acrylic_backdrop(hwnd: HWND) {
    // Windows 11 22H2+ DWMWA_SYSTEMBACKDROP_TYPE (38) = DWMSBT_TRANSIENTWINDOW (3 = Acrylic)
    let backdrop: u32 = 3;
    let _ = DwmSetWindowAttribute(
        hwnd,
        38,
        &backdrop as *const u32 as *const c_void,
        size_of::<u32>() as u32,
    );
    // DWMWA_WINDOW_CORNER_PREFERENCE (33) = DWMWCP_ROUND (2)
    let corner: u32 = 2;
    let _ = DwmSetWindowAttribute(
        hwnd,
        33,
        &corner as *const u32 as *const c_void,
        size_of::<u32>() as u32,
    );
}

struct BannerWindow {
    state: Box<RefCell<BannerState>>,
    hwnd: HWND,
}

struct BannerState {
    hwnd: HWND,
    dpi: f32,
    light: bool,
    menu_bar: bool,
    item: Option<NotifItem>,
    icon_img: Option<Image>,
    card_h: f32,
    // 260ms cubic-bezier(0.22, 1, 0.36, 1) slide-in & fade-in / slide-out
    anim_start: Instant,
    anim_from: f32,
    anim_to: f32,
    slide: f32, // 0.0 = off-screen right + transparent, 1.0 = visible
    top_dip: f32,
    target_top_dip: f32,
    hover: bool,
    hover_close: bool,
    finished: bool,
    dismiss_at: Option<Instant>,
    frame_clock: Option<FrameClock>,
    frame_queued: bool,
    animating: bool,
    frame: Option<Buffer>,
}

impl BannerWindow {
    unsafe fn create(light: bool, menu_bar: bool) -> Result<Self, String> {
        let class = wide("LumenDesktopModeNotifBanner");
        let instance = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(banner_proc),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..zeroed()
        };
        if RegisterClassW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let (_, dpi) = primary_monitor_rect();
        let init_top = if menu_bar { BAR_HEIGHT_DIP + 10.0 } else { 14.0 };
        let mut state = Box::new(RefCell::new(BannerState {
            hwnd: null_mut(),
            dpi,
            light,
            menu_bar,
            item: None,
            icon_img: None,
            card_h: 86.0,
            anim_start: Instant::now(),
            anim_from: 0.0,
            anim_to: 0.0,
            slide: 0.0,
            top_dip: init_top,
            target_top_dip: init_top,
            hover: false,
            hover_close: false,
            finished: false,
            dismiss_at: None,
            frame_clock: None,
            frame_queued: false,
            animating: false,
            frame: None,
        }));
        let ex = crate::gpu::window_ex_style() | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE;
        let win_w = ((BANNER_CARD_W + BANNER_PAD_LEFT + BANNER_PAD_RIGHT) * dpi).round() as i32;
        let win_h = ((86.0 + BANNER_PAD_TOP + BANNER_PAD_BOTTOM) * dpi).round() as i32;
        let hwnd = CreateWindowExW(
            ex,
            class.as_ptr(),
            wide("Lumina Notification").as_ptr(),
            WS_POPUP,
            0,
            0,
            win_w,
            win_h,
            null_mut(),
            null_mut(),
            instance,
            &mut *state as *mut _ as _,
        );
        if hwnd.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        state.borrow_mut().hwnd = hwnd;
        Ok(Self { state, hwnd })
    }

    fn is_finished(&self) -> bool {
        self.state.borrow().finished
    }

    fn card_height_dip(&self) -> f32 {
        self.state.borrow().card_h
    }

    unsafe fn set_target_top_dip(&mut self, top_dip: f32) {
        let mut s = self.state.borrow_mut();
        if (s.target_top_dip - top_dip).abs() > 0.5 {
            s.target_top_dip = top_dip;
            s.arm_anim();
        }
    }

    unsafe fn set_theme(&mut self, light: bool, menu_bar: bool) {
        let mut s = self.state.borrow_mut();
        s.light = light;
        s.menu_bar = menu_bar;
        if s.item.is_some() {
            InvalidateRect(self.hwnd, null(), 0);
        }
    }

    unsafe fn show_item(&mut self, item: NotifItem) {
        let mut s = self.state.borrow_mut();
        s.card_h = card_height_for_item(&item);
        s.icon_img = item
            .icon_rgba
            .clone()
            .and_then(|px| Image::from_rgba(item.icon_size, item.icon_size, px));
        s.item = Some(item);
        s.finished = false;
        s.anim_start = Instant::now();
        s.anim_from = 0.0;
        s.anim_to = 1.0;
        s.slide = 0.0;
        s.dismiss_at = Some(Instant::now() + Duration::from_secs(5));
        s.reposition();
        ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        SetTimer(self.hwnd, TIMER_BANNER_TICK, 250, None);
        s.arm_anim();
    }

    unsafe fn dismiss_now(&mut self) {
        let mut s = self.state.borrow_mut();
        s.start_dismiss();
    }
}

impl Drop for BannerWindow {
    fn drop(&mut self) {
        unsafe {
            KillTimer(self.hwnd, TIMER_BANNER_TICK);
            KillTimer(self.hwnd, TIMER_BANNER_ANIM);
            DestroyWindow(self.hwnd);
        }
    }
}

impl BannerState {
    fn close_btn_rect(&self) -> [f32; 4] {
        // Floating 20x20px circular close button overlapping the top-left corner of the card!
        let cx = BANNER_PAD_LEFT + 4.0;
        let cy = BANNER_PAD_TOP + 4.0;
        [cx - 10.0, cy - 10.0, cx + 10.0, cy + 10.0]
    }

    fn hit_close_btn(&self, px: i32, py: i32) -> bool {
        let x = px as f32 / self.dpi;
        let y = py as f32 / self.dpi;
        let r = self.close_btn_rect();
        x >= r[0] && x <= r[2] && y >= r[1] && y <= r[3]
    }

    unsafe fn start_dismiss(&mut self) {
        if self.anim_to <= 0.01 {
            return;
        }
        self.anim_from = self.slide;
        self.anim_to = 0.0;
        self.anim_start = Instant::now();
        self.dismiss_at = None;
        self.arm_anim();
    }

    unsafe fn reposition(&mut self) {
        let (mon, dpi) = primary_monitor_rect();
        self.dpi = dpi;
        let win_w = ((BANNER_CARD_W + BANNER_PAD_LEFT + BANNER_PAD_RIGHT) * dpi).round() as i32;
        let win_h = ((self.card_h + BANNER_PAD_TOP + BANNER_PAD_BOTTOM) * dpi).round() as i32;
        let y = mon.top + ((self.top_dip - BANNER_PAD_TOP) * dpi).round() as i32;
        let shown_x = mon.right - ((BANNER_CARD_W + 14.0 + BANNER_PAD_LEFT) * dpi).round() as i32;
        let hidden_x = mon.right + (20.0 * dpi).round() as i32;
        let x = hidden_x + ((shown_x - hidden_x) as f32 * self.slide).round() as i32;
        SetWindowPos(self.hwnd, HWND_TOPMOST, x, y, win_w, win_h, SWP_NOACTIVATE);
    }

    unsafe fn arm_anim(&mut self) {
        if !self.animating {
            self.animating = true;
            if self.frame_clock.is_none() {
                self.frame_clock = Some(FrameClock::start());
            }
            SetTimer(self.hwnd, TIMER_BANNER_ANIM, 10, None);
        }
        InvalidateRect(self.hwnd, null(), 0);
    }

    unsafe fn step_anim(&mut self) {
        self.frame_queued = false;
        let mut moving = false;

        let elapsed = self.anim_start.elapsed().as_secs_f32() / 0.260; // 260ms cubic-bezier(0.22, 1, 0.36, 1)
        if elapsed < 1.0 {
            let eased = cubic_bezier_out(elapsed);
            self.slide = self.anim_from + (self.anim_to - self.anim_from) * eased;
            moving = true;
        } else {
            self.slide = self.anim_to;
        }

        if (self.top_dip - self.target_top_dip).abs() > 0.4 {
            self.top_dip += (self.target_top_dip - self.top_dip) * 0.24;
            moving = true;
        } else {
            self.top_dip = self.target_top_dip;
        }

        self.reposition();
        InvalidateRect(self.hwnd, null(), 0);

        if !moving {
            self.animating = false;
            self.frame_clock = None;
            KillTimer(self.hwnd, TIMER_BANNER_ANIM);
            if self.anim_to <= 0.01 {
                self.item = None;
                self.finished = true;
                KillTimer(self.hwnd, TIMER_BANNER_TICK);
                ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }

    unsafe fn paint(&mut self) {
        let Some(item) = &self.item else { return };
        let mut r: RECT = zeroed();
        GetClientRect(self.hwnd, &mut r);
        if r.right <= 0 || r.bottom <= 0 {
            return;
        }

        let Some(mut frame) = self
            .frame
            .take()
            .filter(|b| b.width == r.right && b.height == r.bottom && b.dpi == self.dpi)
            .or_else(|| Buffer::plain(r.right, r.bottom, self.dpi))
        else {
            return;
        };

        frame.pixels_mut().fill(0);
        let batch = render::AlphaBatch::new(frame.dc, self.dpi);
        let c = Canvas::new(frame.dc, self.dpi);

        let fade = self.slide.clamp(0.0, 1.0);
        let a_scale = |alpha: u8| ((alpha as f32) * fade).round().clamp(0.0, 255.0) as u8;

        let card = [
            BANNER_PAD_LEFT,
            BANNER_PAD_TOP,
            BANNER_PAD_LEFT + BANNER_CARD_W,
            BANNER_PAD_TOP + self.card_h,
        ];
        let radius = 18.0;

        // Soft macOS Sequoia multi-layer Drop Shadow (no DWM gray box!)
        for (ex, dy, a) in [(6.0, 5.0, 14u8), (3.0, 2.5, 24u8), (1.0, 1.0, 34u8)] {
            c.round(
                [card[0] - ex, card[1] - ex + dy, card[2] + ex, card[3] + ex + dy],
                radius + ex,
                rgb(0, 0, 0),
                a_scale(a),
                false,
                false,
            );
        }

        // Authentic macOS Sequoia Liquid Glass surface
        let bg = if self.light { rgb(248, 249, 252) } else { rgb(24, 27, 36) };
        let bg_alpha = if self.light { 228u8 } else { 222u8 };
        c.round(card, radius, bg, a_scale(bg_alpha), false, false);
        c.coating(card, radius);

        // 1px Inner Specular Border (top/left 0.18, bottom/right 0.08)
        let rim_col = if self.light { rgb(0, 0, 0) } else { rgb(255, 255, 255) };
        c.stroke(card, radius, rim_col, a_scale(if self.light { 24 } else { 22 }), 1.0);
        c.line(
            &[(card[0] + radius, card[1] + 0.8), (card[2] - radius, card[1] + 0.8)],
            rgb(255, 255, 255),
            a_scale(if self.light { 160 } else { 46 }),
            1.0,
        );
        c.line(
            &[(card[0] + 0.8, card[1] + radius), (card[0] + 0.8, card[3] - radius)],
            rgb(255, 255, 255),
            a_scale(if self.light { 130 } else { 42 }),
            1.0,
        );

        // Left: 38x38px macOS Squircle App Icon (radius 9px, centered vertically)
        let pad_x = 14.0;
        let pad_y = 12.0;
        let icon_sz = 38.0;
        let ix = card[0] + pad_x;
        let iy = card[1] + (self.card_h - icon_sz) * 0.5;
        let icon_rect = [ix, iy, ix + icon_sz, iy + icon_sz];
        if let Some(img) = &self.icon_img {
            c.image(img, icon_rect);
        } else {
            let accent = gradient_accent_for_app(&item.app_name);
            c.round(icon_rect, 9.0, accent, a_scale(238), false, false);
            c.stroke(icon_rect, 9.0, rgb(255, 255, 255), a_scale(48), 0.9);
            let ch = item
                .app_name
                .chars()
                .next()
                .unwrap_or('L')
                .to_uppercase()
                .to_string();
            c.text_weighted(&ch, icon_rect, 18.0, 700, rgb(255, 255, 255), 1);
        }

        // Right Text Block: 12px gap from icon, 3 clear typography tiers
        let tx = ix + icon_sz + 12.0;
        let tr = card[2] - pad_x;
        let mut ty = card[1] + pad_y - 1.0;

        let app_col = if self.light { rgb(84, 90, 102) } else { rgb(156, 160, 170) };
        let time_col = if self.light { rgb(112, 118, 130) } else { rgb(128, 132, 142) };
        let title_col = if self.light { rgb(20, 22, 28) } else { rgb(255, 255, 255) };
        let body_col = if self.light { rgb(48, 52, 62) } else { rgb(214, 218, 226) };

        // Tier 1: App Name (11.5px SemiBold) + Time (11px Regular, right-aligned)
        c.text_weighted(&clip(&item.app_name, 26), [tx, ty, tr - 56.0, ty + 15.0], 11.5, 600, app_col, 0);
        c.text_weighted(&item.time_str, [tr - 54.0, ty, tr, ty + 15.0], 11.0, 400, time_col, 2);
        ty += 16.5;

        // Tier 2: Title (13.5px Bold, #FFFFFF, 1 line ellipsis)
        c.text_weighted(&clip(&item.title, 34), [tx, ty, tr, ty + 18.0], 13.5, 700, title_col, 0);
        ty += 19.5;

        // Tier 3: Body (12.5px Regular, line-height ~17px, up to 2 lines ellipsis)
        let lines = wrap_two_lines(&item.body, 40);
        for line in lines {
            c.text_weighted(&line, [tx, ty, tr, ty + 17.0], 12.5, 400, body_col, 0);
            ty += 16.8;
        }

        // Hover floating 20x20px circular close button `×` at top-left corner
        if self.hover {
            let br = self.close_btn_rect();
            let btn_bg = if self.hover_close {
                rgb(239, 68, 68)
            } else if self.light {
                rgb(232, 234, 240)
            } else {
                rgb(54, 58, 68)
            };
            c.round(br, 10.0, btn_bg, a_scale(242), false, false);
            c.stroke(br, 10.0, rgb(255, 255, 255), a_scale(if self.light { 160 } else { 72 }), 1.0);
            let x_col = if self.hover_close || !self.light {
                rgb(255, 255, 255)
            } else {
                rgb(32, 36, 44)
            };
            c.text_weighted("×", [br[0], br[1] - 1.0, br[2], br[3]], 13.0, 600, x_col, 1);
        }

        drop(c);
        drop(batch);
        frame.upload(self.hwnd);
        self.frame = Some(frame);
    }
}

unsafe extern "system" fn banner_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = &*(lparam as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return 1;
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<BannerState>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let cell = &*ptr;
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let t0 = Instant::now();
            let mut ps: PAINTSTRUCT = zeroed();
            BeginPaint(hwnd, &mut ps);
            let anim = if let Ok(mut s) = cell.try_borrow_mut() {
                s.paint();
                s.animating
            } else {
                false
            };
            EndPaint(hwnd, &ps);
            if anim {
                if let Ok(mut s) = cell.try_borrow_mut() {
                    pace_vsync(hwnd, t0, &mut s.frame_queued, MOTION_FRAME);
                }
            }
            0
        }
        m if m == MOTION_FRAME => {
            if let Ok(mut s) = cell.try_borrow_mut() {
                if s.animating {
                    s.step_anim();
                }
            }
            0
        }
        WM_TIMER if wparam == TIMER_BANNER_ANIM => {
            if let Ok(mut s) = cell.try_borrow_mut() {
                if s.animating {
                    s.step_anim();
                }
            }
            0
        }
        WM_TIMER if wparam == TIMER_BANNER_TICK => {
            if let Ok(mut s) = cell.try_borrow_mut() {
                if !s.hover {
                    if let Some(until) = s.dismiss_at {
                        if Instant::now() >= until {
                            s.start_dismiss();
                        }
                    }
                }
            }
            0
        }
        WM_MOUSEMOVE => {
            let px = (lparam & 0xffff) as i16 as i32;
            let py = ((lparam >> 16) & 0xffff) as i16 as i32;
            if let Ok(mut s) = cell.try_borrow_mut() {
                let was_hover = s.hover;
                let was_close = s.hover_close;
                s.hover = true;
                s.hover_close = s.hit_close_btn(px, py);
                if !was_hover || was_close != s.hover_close {
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            let mut tme: TRACKMOUSEEVENT = zeroed();
            tme.cbSize = size_of::<TRACKMOUSEEVENT>() as u32;
            tme.dwFlags = TME_LEAVE;
            tme.hwndTrack = hwnd;
            TrackMouseEvent(&mut tme);
            0
        }
        m if m == WM_MOUSELEAVE_MSG => {
            if let Ok(mut s) = cell.try_borrow_mut() {
                s.hover = false;
                s.hover_close = false;
                s.dismiss_at = Some(Instant::now() + Duration::from_secs(2));
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_LBUTTONUP => {
            let px = (lparam & 0xffff) as i16 as i32;
            let py = ((lparam >> 16) & 0xffff) as i16 as i32;
            let focus_app = if let Ok(mut s) = cell.try_borrow_mut() {
                let clicked_close = s.hit_close_btn(px, py);
                let app = if !clicked_close {
                    s.item.as_ref().map(|i| i.app_name.clone())
                } else {
                    None
                };
                s.start_dismiss();
                app
            } else {
                None
            };
            if let Some(app_name) = focus_app {
                if let Some((target_hwnd, _)) = find_window_for_app(&app_name) {
                    focus_window_safe(target_hwnd);
                }
            }
            0
        }
        WM_RBUTTONUP => {
            if let Ok(mut s) = cell.try_borrow_mut() {
                s.start_dismiss();
            }
            0
        }
        WM_NCDESTROY => {
            crate::gpu::remove_surface(hwnd);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

// ---------------- Notification Center Popover ----------------

enum CenterAction {
    Remove(u32),
    ClearAll,
    GrantAccess,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CenterHit {
    ClearAll,
    GrantAccess,
    Item(usize),
}

struct CenterWindow {
    state: Box<RefCell<CenterState>>,
    hwnd: HWND,
}

struct CenterState {
    hwnd: HWND,
    dpi: f32,
    light: bool,
    menu_bar: bool,
    visible: bool,
    access: AccessState,
    items: Vec<NotifItem>,
    scroll_y: f32,
    hits: Vec<(CenterHit, [f32; 4])>,
    hover: Option<CenterHit>,
    actions: Vec<CenterAction>,
    frame: Option<Buffer>,
}

impl CenterWindow {
    unsafe fn create(light: bool, menu_bar: bool) -> Result<Self, String> {
        let class = wide("LumenDesktopModeNotifCenter");
        let instance = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(center_proc),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..zeroed()
        };
        if RegisterClassW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let (_, dpi) = primary_monitor_rect();
        let mut state = Box::new(RefCell::new(CenterState {
            hwnd: null_mut(),
            dpi,
            light,
            menu_bar,
            visible: false,
            access: AccessState::Unknown,
            items: Vec::new(),
            scroll_y: 0.0,
            hits: Vec::new(),
            hover: None,
            actions: Vec::new(),
            frame: None,
        }));
        let ex = crate::gpu::window_ex_style() | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE;
        let hwnd = CreateWindowExW(
            ex,
            class.as_ptr(),
            wide("Lumina Notification Center").as_ptr(),
            WS_POPUP,
            0,
            0,
            (CENTER_W * dpi).round() as i32,
            (CENTER_H * dpi).round() as i32,
            null_mut(),
            null_mut(),
            instance,
            &mut *state as *mut _ as _,
        );
        if hwnd.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        state.borrow_mut().hwnd = hwnd;
        Ok(Self { state, hwnd })
    }

    fn is_visible(&self) -> bool {
        self.state.borrow().visible
    }

    unsafe fn set_theme(&mut self, light: bool, menu_bar: bool) {
        let mut s = self.state.borrow_mut();
        s.light = light;
        s.menu_bar = menu_bar;
        if s.visible {
            InvalidateRect(self.hwnd, null(), 0);
        }
    }

    unsafe fn show_at(&mut self, items: &[NotifItem], access: AccessState, anchor_left: bool) {
        let mut s = self.state.borrow_mut();
        s.items = items.to_vec();
        s.access = access;
        s.scroll_y = 0.0;
        s.visible = true;
        let (mon, dpi) = primary_monitor_rect();
        s.dpi = dpi;
        let w = (CENTER_W * dpi).round() as i32;
        let h = (CENTER_H * dpi).round() as i32;
        let top_pad = if s.menu_bar { BAR_HEIGHT_DIP + 8.0 } else { 12.0 };
        let x = if anchor_left {
            mon.left + (14.0 * dpi).round() as i32
        } else {
            mon.right - w - (14.0 * dpi).round() as i32
        };
        let y = mon.top + (top_pad * dpi).round() as i32;
        SetWindowPos(self.hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE);
        ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        InvalidateRect(self.hwnd, null(), 0);
        UpdateWindow(self.hwnd);
        SetCapture(self.hwnd);
    }

    unsafe fn refresh(&mut self, items: &[NotifItem], access: AccessState) {
        let mut s = self.state.borrow_mut();
        s.items = items.to_vec();
        s.access = access;
        if s.visible {
            InvalidateRect(self.hwnd, null(), 0);
        }
    }

    unsafe fn hide(&mut self) {
        self.state.borrow_mut().visible = false;
        if GetCapture() == self.hwnd {
            let _ = ReleaseCapture();
        }
        ShowWindow(self.hwnd, SW_HIDE);
    }

    fn take_actions(&mut self) -> Vec<CenterAction> {
        std::mem::take(&mut self.state.borrow_mut().actions)
    }
}

impl Drop for CenterWindow {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.hwnd);
        }
    }
}

impl CenterState {
    unsafe fn paint(&mut self) {
        let mut r: RECT = zeroed();
        GetClientRect(self.hwnd, &mut r);
        if r.right <= 0 || r.bottom <= 0 {
            return;
        }
        let w = r.right as f32 / self.dpi;
        let h = r.bottom as f32 / self.dpi;
        let radius = 18.0;

        let Some(mut frame) = self
            .frame
            .take()
            .filter(|b| b.width == r.right && b.height == r.bottom && b.dpi == self.dpi)
            .or_else(|| Buffer::plain(r.right, r.bottom, self.dpi))
        else {
            return;
        };

        frame.pixels_mut().fill(0);
        let batch = render::AlphaBatch::new(frame.dc, self.dpi);

        self.hits.clear();
        let c = Canvas::new(frame.dc, self.dpi);
        let bg = if self.light { rgb(246, 248, 253) } else { rgb(22, 26, 36) };
        let pane = [4.0, 4.0, w - 4.0, h - 4.0];
        c.round([pane[0] - 2.0, pane[1], pane[2] + 2.0, pane[3] + 3.0], radius + 2.0, rgb(0, 0, 0), 34, false, false);
        c.round(pane, radius, bg, if self.light { 236 } else { 228 }, false, false);
        c.coating(pane, radius);
        c.stroke(
            pane,
            radius,
            if self.light { rgb(0, 0, 0) } else { rgb(255, 255, 255) },
            if self.light { 28 } else { 52 },
            1.1,
        );

        let ink = if self.light { rgb(18, 22, 30) } else { rgb(245, 247, 252) };
        let muted = if self.light { rgb(92, 100, 114) } else { rgb(164, 174, 192) };
        let accent = rgb(78, 124, 246);

        // macOS Sequoia Today Date + Notification Center Header
        let mut st: SYSTEMTIME = zeroed();
        GetLocalTime(&mut st);
        let today_label = if crate::locale::vietnamese() {
            let wd = match st.wDayOfWeek {
                0 => "Chủ Nhật",
                1 => "Thứ Hai",
                2 => "Thứ Ba",
                3 => "Thứ Tư",
                4 => "Thứ Năm",
                5 => "Thứ Sáu",
                _ => "Thứ Bảy",
            };
            format!("{wd}, {} Tháng {}", st.wDay, st.wMonth)
        } else {
            let wd = match st.wDayOfWeek {
                0 => "Sunday",
                1 => "Monday",
                2 => "Tuesday",
                3 => "Wednesday",
                4 => "Thursday",
                5 => "Friday",
                _ => "Saturday",
            };
            format!("{wd}, {}/{}", st.wMonth, st.wDay)
        };
        c.text_weighted(&today_label, [18.0, 14.0, w - 110.0, 32.0], 11.0, 600, accent, 0);
        c.text_weighted(
            crate::locale::tr("Notification Center", "Trung tâm thông báo"),
            [18.0, 30.0, w - 110.0, 52.0],
            15.0,
            700,
            ink,
            0,
        );
        if !self.items.is_empty() {
            let clr_r = [w - 98.0, 22.0, w - 16.0, 44.0];
            c.round(
                clr_r,
                11.0,
                if self.light { rgb(0, 0, 0) } else { rgb(255, 255, 255) },
                if self.hover == Some(CenterHit::ClearAll) { 38 } else { 20 },
                false,
                false,
            );
            c.text_weighted(crate::locale::tr("Clear All", "Xóa tất cả"), clr_r, 10.5, 600, ink, 1);
            self.hits.push((CenterHit::ClearAll, clr_r));
        }

        c.line(
            &[(18.0, 58.0), (w - 18.0, 58.0)],
            if self.light { rgb(0, 0, 0) } else { rgb(255, 255, 255) },
            26,
            1.0,
        );

        if self.access != AccessState::Allowed {
            let icon_px = (28.0 * self.dpi * 2.0).round() as u32;
            let cx = w * 0.5;
            icons::draw_icon("nc_bell", icon_px, accent, icons::svg_bell, |img| {
                c.image(img, [cx - 14.0, 88.0, cx + 14.0, 116.0]);
            });
            c.text_weighted(
                crate::locale::tr("Allow Windows Notification Access", "Cấp quyền đọc Thông báo Windows"),
                [20.0, 128.0, w - 20.0, 150.0],
                12.5,
                600,
                ink,
                1,
            );
            c.text_weighted(
                crate::locale::tr(
                    "Enable Do Not Disturb in Windows to hide bottom-right popups.",
                    "Bật Không làm phiền (Do Not Disturb) trên Windows để ẩn popup góc dưới phải.",
                ),
                [20.0, 154.0, w - 20.0, 188.0],
                10.5,
                400,
                muted,
                1,
            );
            let btn = [48.0, 204.0, w - 48.0, 236.0];
            c.round(btn, 10.0, accent, 235, false, false);
            c.text_weighted(
                crate::locale::tr("Grant Access & Open Settings", "Cấp quyền & Mở Cài đặt"),
                btn,
                11.5,
                600,
                rgb(255, 255, 255),
                1,
            );
            self.hits.push((CenterHit::GrantAccess, btn));
        } else if self.items.is_empty() {
            c.text_weighted(
                crate::locale::tr("No recent notifications", "Không có thông báo mới"),
                [20.0, 170.0, w - 20.0, 200.0],
                12.5,
                500,
                muted,
                1,
            );
        } else {
            let mut y = 54.0 - self.scroll_y;
            for (idx, item) in self.items.iter().enumerate() {
                let card = [14.0, y, w - 14.0, y + 66.0];
                y += 74.0;
                if card[3] < 48.0 || card[1] > h - 8.0 {
                    continue;
                }
                let hit = CenterHit::Item(idx);
                c.round(
                    card,
                    12.0,
                    if self.light { rgb(0, 0, 0) } else { rgb(255, 255, 255) },
                    if self.hover == Some(hit) { 28 } else { 15 },
                    false,
                    false,
                );
                c.text_weighted(&clip(&item.app_name, 22), [card[0] + 12.0, card[1] + 7.0, card[2] - 52.0, card[1] + 22.0], 10.0, 600, muted, 0);
                c.text_weighted(&item.time_str, [card[2] - 50.0, card[1] + 7.0, card[2] - 10.0, card[1] + 22.0], 9.5, 500, muted, 2);
                c.text_weighted(&clip(&item.title, 34), [card[0] + 12.0, card[1] + 23.0, card[2] - 12.0, card[1] + 41.0], 12.0, 600, ink, 0);
                if !item.body.is_empty() {
                    c.text_weighted(&clip(&item.body, 42), [card[0] + 12.0, card[1] + 42.0, card[2] - 12.0, card[1] + 60.0], 10.8, 400, muted, 0);
                }
                self.hits.push((hit, card));
            }
        }

        drop(c);
        drop(batch);
        frame.upload(self.hwnd);
        self.frame = Some(frame);
    }

    fn hit_test(&self, px: i32, py: i32) -> Option<CenterHit> {
        let x = px as f32 / self.dpi;
        let y = py as f32 / self.dpi;
        self.hits
            .iter()
            .find(|(_, r)| x >= r[0] && x <= r[2] && y >= r[1] && y <= r[3])
            .map(|(h, _)| *h)
    }
}

unsafe extern "system" fn center_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = &*(lparam as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return 1;
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<CenterState>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let cell = &*ptr;
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = zeroed();
            BeginPaint(hwnd, &mut ps);
            if let Ok(mut s) = cell.try_borrow_mut() {
                s.paint();
            }
            EndPaint(hwnd, &ps);
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam >> 16) & 0xffff) as i16 as f32;
            if let Ok(mut s) = cell.try_borrow_mut() {
                let max_scroll = (s.items.len() as f32 * 74.0 - (CENTER_H - 64.0)).max(0.0);
                s.scroll_y = (s.scroll_y - delta * 0.35).clamp(0.0, max_scroll);
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_MOUSEMOVE => {
            let px = (lparam & 0xffff) as i16 as i32;
            let py = ((lparam >> 16) & 0xffff) as i16 as i32;
            if let Ok(mut s) = cell.try_borrow_mut() {
                let next = s.hit_test(px, py);
                if next != s.hover {
                    s.hover = next;
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            0
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
            let px = (lparam & 0xffff) as i16 as i32;
            let py = ((lparam >> 16) & 0xffff) as i16 as i32;
            let mut r: RECT = zeroed();
            GetClientRect(hwnd, &mut r);
            if px < 0 || py < 0 || px > r.right || py > r.bottom {
                if let Ok(mut s) = cell.try_borrow_mut() {
                    s.visible = false;
                }
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
                ShowWindow(hwnd, SW_HIDE);
            }
            0
        }
        WM_LBUTTONUP => {
            let px = (lparam & 0xffff) as i16 as i32;
            let py = ((lparam >> 16) & 0xffff) as i16 as i32;
            let mut close_now = false;
            if let Ok(mut s) = cell.try_borrow_mut() {
                if let Some(hit) = s.hit_test(px, py) {
                    match hit {
                        CenterHit::ClearAll => {
                            s.items.clear();
                            s.actions.push(CenterAction::ClearAll);
                            InvalidateRect(hwnd, null(), 0);
                        }
                        CenterHit::GrantAccess => {
                            s.actions.push(CenterAction::GrantAccess);
                            s.visible = false;
                            close_now = true;
                        }
                        CenterHit::Item(idx) => {
                            if idx < s.items.len() {
                                let id = s.items.remove(idx).id;
                                s.actions.push(CenterAction::Remove(id));
                                InvalidateRect(hwnd, null(), 0);
                            }
                        }
                    }
                }
            }
            if close_now {
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
                ShowWindow(hwnd, SW_HIDE);
            }
            0
        }
        WM_CAPTURECHANGED => {
            if GetCapture() != hwnd {
                if let Ok(mut s) = cell.try_borrow_mut() {
                    s.visible = false;
                }
                ShowWindow(hwnd, SW_HIDE);
            }
            0
        }
        WM_KEYDOWN if wparam == VK_ESCAPE_KEY => {
            if let Ok(mut s) = cell.try_borrow_mut() {
                s.visible = false;
            }
            ShowWindow(hwnd, SW_HIDE);
            0
        }
        WM_ACTIVATE => {
            if (wparam & 0xffff) == WA_INACTIVE as usize {
                if let Ok(mut s) = cell.try_borrow_mut() {
                    s.visible = false;
                }
                ShowWindow(hwnd, SW_HIDE);
            }
            0
        }
        WM_NCDESTROY => {
            crate::gpu::remove_surface(hwnd);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
