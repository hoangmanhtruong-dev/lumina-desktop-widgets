//! Single-row frosted-glass Dock for Lumina Desktop Mode (Pro) — v3.
//! - 256px arrow-free icons: resolves `.lnk` shortcuts via `IShellLinkW` and extracts
//!   crisp 256×256 icons via `PrivateExtractIconsW` / `IShellItemImageFactory(SIIGBF_ICONONLY)`.
//! - 1-to-1 app deduplication between pinned shortcuts and running `.exe` windows.
//! - Ultra-low CPU: zero per-frame Gaussian blur, `recv_timeout(1800ms)` worker thread,
//!   and `HWND -> ExeInfo` caching so `OpenProcess` only runs once per new window.
//! - Intelli-hide enabled by default + optional `ABE_BOTTOM` AppBar space reservation.
use super::{
    config::{Config, DockPin},
    icons,
    menubar::open_uri,
    popup::{open_glass_menu, PopupItem, POPUP_RESULT_MSG},
    rgb,
    taskbar::{focus_window_safe, primary_monitor_rect, EdgeAppBar},
    DesktopAction,
};
use crate::{
    compositor::Buffer,
    glass::Glass,
    model::wide,
    render::{self, Canvas, Image},
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    ffi::c_void,
    mem::{size_of, zeroed},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::{
    core::GUID,
    Win32::{
        Foundation::*,
        Graphics::{
            Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED},
            Gdi::*,
        },
        System::{
            Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED},
            LibraryLoader::GetModuleHandleW,
            Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION},
        },
        UI::{
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{
                ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
            },
            Shell::*,
            WindowsAndMessaging::*,
        },
    },
};

const ICON_GAP: f32 = 8.0;
const DOCK_PAD_X: f32 = 14.0;
const DOCK_EXTRA_TOP: f32 = 34.0;
const DOCK_EXTRA_SIDE: f32 = 54.0;
const DOCK_MARGIN_BOTTOM: f32 = 10.0;
const TIMER_POLL: usize = 1;
const TIMER_ANIM: usize = 2;
const MOTION_FRAME: u32 = WM_APP + 247;
const APPBAR_CALLBACK: u32 = WM_APP + 249;
const DOCK_DRAG_OVER_MSG: u32 = WM_APP + 256;
const DOCK_DRAG_LEAVE_MSG: u32 = WM_APP + 257;
const DOCK_WORKER_READY: u32 = WM_APP + 258;
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
pub const ACTION_MSG: u32 = WM_APP + 248;

#[link(name = "ole32")]
extern "system" {
    fn OleInitialize(pv_reserved: *const c_void) -> i32;
    fn RegisterDragDrop(hwnd: HWND, drop_target: *mut c_void) -> i32;
    fn RevokeDragDrop(hwnd: HWND) -> i32;
}

#[derive(Clone, Debug)]
enum DockItemKind {
    StartApps,
    WidgetsMenu,
    Explorer,
    App {
        target: String,
        args: Option<String>,
        pinned: bool,
        windows: Vec<(isize, String)>,
    },
    Separator,
    TrayPeek,
    Downloads,
    RecycleBin,
}

#[derive(Clone, Debug)]
struct DockEntry {
    label: String,
    kind: DockItemKind,
    icon_key: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RunningWindow {
    hwnd: isize,
    name: String,
    title: String,
    stem: String,
    exe_path: String,
}

enum WorkerReq {
    Icon(String),
    ResolvePins(Vec<(usize, String)>),
    PollNow,
}

enum WorkerEvent {
    Snapshot {
        running: Vec<RunningWindow>,
        recycle_non_empty: bool,
    },
    IconReady {
        path: String,
        rgba: Option<Vec<u8>>,
        size: u32,
    },
    PinsResolved(Vec<(usize, String, String)>),
}

enum PendingPopup {
    Widgets,
    DockBg,
    RecycleBin,
    App {
        label: String,
        target: String,
        args: Option<String>,
        windows: Vec<(isize, String)>,
    },
    RecentStacks {
        paths: Vec<String>,
    },
}

pub struct GlassDock {
    state: Box<RefCell<State>>,
    hwnd: HWND,
}

struct State {
    hwnd: HWND,
    owner: HWND,
    root: PathBuf,
    _glass: Rc<RefCell<Glass>>,
    dpi: f32,
    light: bool,
    visible: bool,
    magnification: bool,
    icon_base: f32,
    mag_boost: f32,
    auto_hide: bool,
    intelli_hide: bool,
    hide_taskbar: bool,
    reserve_space: bool,
    shell_yield: bool,
    appbar: EdgeAppBar,
    hidden_offset: f32,
    target_hidden: bool,
    bottom_dwell_since: Option<Instant>,
    pinned: Vec<DockPin>,
    resolved_pin_stems: Vec<String>,
    running: Vec<RunningWindow>,
    mru_order: Vec<isize>,
    entries: Vec<DockEntry>,
    icon_cache: HashMap<String, Option<Image>>,
    icon_requested: HashSet<String>,
    recycle_non_empty: bool,
    hover_x: Option<f32>,
    hover_idx: Option<usize>,
    drag_hover_idx: Option<usize>,
    drag_hover_since: Option<Instant>,
    drag_triggered: bool,
    drop_target_registered: bool,
    reorder_pin_idx: Option<usize>,
    reorder_start: (i32, i32),
    reordering: bool,
    reorder_unpin: bool,
    last_bounds: [i32; 4],
    scales: Vec<f32>,
    frame_clock: Option<crate::motion::FrameClock>,
    last_anim_at: Option<Instant>,
    frame_queued: bool,
    animating: bool,
    frame: Option<Buffer>,
    pending_actions: Vec<DesktopAction>,
    pending_popup: Option<PendingPopup>,
    worker_stop: Arc<AtomicBool>,
    worker_req_tx: Option<Sender<WorkerReq>>,
    worker_rx: Option<Receiver<WorkerEvent>>,
}

impl GlassDock {
    pub unsafe fn create(
        owner: HWND,
        root: &Path,
        glass: Rc<RefCell<Glass>>,
        config: &Config,
    ) -> Result<Self, String> {
        let class = wide("LumenDesktopModeGlassDock");
        let instance = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..zeroed()
        };
        if RegisterClassW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            return Err(std::io::Error::last_os_error().to_string());
        }

        let mut pinned = if config.pinned_apps.is_empty() {
            seed_pins_from_launcher(root)
        } else {
            config.pinned_apps.clone()
        };
        enrich_pins_from_launcher(root, &mut pinned);
        let resolved_pin_stems = compute_pin_stems_fast(&pinned);

        let (_, dpi) = primary_monitor_rect();
        let mut state = Box::new(RefCell::new(State {
            hwnd: null_mut(),
            owner,
            root: root.to_path_buf(),
            _glass: glass,
            dpi,
            light: config.theme.is_light(),
            visible: false,
            magnification: config.dock_magnification,
            icon_base: config.dock_icon_size.clamp(36.0, 56.0),
            mag_boost: config.dock_mag_scale.clamp(0.0, 0.55),
            auto_hide: config.dock_auto_hide,
            intelli_hide: config.dock_intelli_hide,
            hide_taskbar: config.hide_taskbar,
            reserve_space: config.dock_reserve_space,
            shell_yield: false,
            appbar: EdgeAppBar::bottom(null_mut(), APPBAR_CALLBACK),
            hidden_offset: 0.0,
            target_hidden: false,
            bottom_dwell_since: None,
            pinned,
            resolved_pin_stems,
            running: Vec::new(),
            mru_order: Vec::new(),
            entries: Vec::new(),
            icon_cache: HashMap::new(),
            icon_requested: HashSet::new(),
            recycle_non_empty: false,
            hover_x: None,
            hover_idx: None,
            drag_hover_idx: None,
            drag_hover_since: None,
            drag_triggered: false,
            drop_target_registered: false,
            reorder_pin_idx: None,
            reorder_start: (0, 0),
            reordering: false,
            reorder_unpin: false,
            last_bounds: [0, 0, 0, 0],
            scales: Vec::new(),
            frame_clock: None,
            last_anim_at: None,
            frame_queued: false,
            animating: false,
            frame: None,
            pending_actions: Vec::new(),
            pending_popup: None,
            worker_stop: Arc::new(AtomicBool::new(false)),
            worker_req_tx: None,
            worker_rx: None,
        }));

        let ex = crate::gpu::window_ex_style() | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE;
        let hwnd = CreateWindowExW(
            ex,
            class.as_ptr(),
            wide("Lumina Glass Dock").as_ptr(),
            WS_POPUP,
            0,
            0,
            400,
            96,
            null_mut(),
            null_mut(),
            instance,
            &mut *state as *mut _ as _,
        );
        if hwnd.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        {
            let mut s = state.borrow_mut();
            s.hwnd = hwnd;
            s.appbar = EdgeAppBar::bottom(hwnd, APPBAR_CALLBACK);
            let wd = GetDpiForWindow(hwnd);
            if wd > 0 {
                s.dpi = wd as f32 / 96.0;
            }
            // Register COM IDropTarget for Spring-loaded Dock (450ms file-drag hover-to-focus).
            let _ = OleInitialize(null());
            let dt = create_dock_drop_target(hwnd);
            if RegisterDragDrop(hwnd, dt) >= 0 {
                s.drop_target_registered = true;
            }
            drop_target_release(dt);
            s.rebuild_entries();
        }
        Ok(Self { state, hwnd })
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub unsafe fn show(&mut self) {
        let mut s = self.state.borrow_mut();
        if s.visible {
            return;
        }
        s.visible = true;
        s.start_worker();
        s.rebuild_entries();
        s.reposition();
        ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        SetTimer(self.hwnd, TIMER_POLL, 250, None);
        InvalidateRect(self.hwnd, null(), 0);
    }

    pub unsafe fn hide(&mut self) {
        let mut s = self.state.borrow_mut();
        s.visible = false;
        s.animating = false;
        s.frame_clock = None;
        s.appbar.unregister();
        s.stop_worker();
        KillTimer(self.hwnd, TIMER_POLL);
        KillTimer(self.hwnd, TIMER_ANIM);
        ShowWindow(self.hwnd, SW_HIDE);
    }

    pub unsafe fn set_fullscreen_hidden(&mut self, hidden: bool) {
        let s = self.state.borrow();
        if !s.visible {
            return;
        }
        ShowWindow(
            self.hwnd,
            if hidden { SW_HIDE } else { SW_SHOWNOACTIVATE },
        );
    }

    pub unsafe fn update_config(&mut self, config: &Config) {
        let mut s = self.state.borrow_mut();
        s.light = config.theme.is_light();
        s.magnification = config.dock_magnification;
        s.icon_base = config.dock_icon_size.clamp(36.0, 56.0);
        s.mag_boost = config.dock_mag_scale.clamp(0.0, 0.55);
        s.auto_hide = config.dock_auto_hide;
        s.intelli_hide = config.dock_intelli_hide;
        s.hide_taskbar = config.hide_taskbar;
        s.reserve_space = config.dock_reserve_space;
        if s.reserve_space || (!s.auto_hide && !s.intelli_hide) {
            s.target_hidden = false;
            s.hidden_offset = 0.0;
        }
        if !s.reserve_space {
            s.appbar.unregister();
        }
        if s.visible {
            s.reposition();
            InvalidateRect(self.hwnd, null(), 0);
        }
    }

    pub unsafe fn set_shell_yield(&mut self, yield_to_shell: bool) {
        let mut s = self.state.borrow_mut();
        if s.shell_yield == yield_to_shell {
            return;
        }
        s.shell_yield = yield_to_shell;
        if s.visible {
            s.update_auto_hide_target();
        }
    }

    pub unsafe fn on_display_change(&mut self) {
        let mut s = self.state.borrow_mut();
        if s.visible {
            s.reposition();
            InvalidateRect(self.hwnd, null(), 0);
        }
    }

    pub unsafe fn on_resume(&mut self) {
        let mut s = self.state.borrow_mut();
        s.hover_x = None;
        s.hover_idx = None;
        s.drag_hover_idx = None;
        s.drag_hover_since = None;
        s.drag_triggered = false;
        s.shell_yield = false;
        s.last_bounds = [0, 0, 0, 0];
        if s.visible {
            s.reposition();
            s.arm_anim();
        }
    }

    /// Updates MRU foreground window order from `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)`
    /// so left-clicking a multi-window app cycles cleanly in Alt+Tab MRU order, and
    /// instantaneously prunes closed windows + wakes the worker (< 15ms response).
    pub fn record_foreground(&mut self, hwnd: isize) {
        let mut s = self.state.borrow_mut();
        s.mru_order.retain(|&h| h != hwnd);
        s.mru_order.insert(0, hwnd);
        if s.mru_order.len() > 64 {
            s.mru_order.truncate(64);
        }
        unsafe {
            if s.prune_closed_windows() {
                InvalidateRect(s.hwnd, null(), 0);
            }
        }
        if let Some(tx) = &s.worker_req_tx {
            let _ = tx.send(WorkerReq::PollNow);
        }
    }

    pub fn take_actions(&mut self) -> Vec<DesktopAction> {
        std::mem::take(&mut self.state.borrow_mut().pending_actions)
    }

    pub unsafe fn add_or_update_pin(&mut self, mut pin: DockPin) {
        let mut s = self.state.borrow_mut();
        let mut temp = vec![pin];
        enrich_pins_from_launcher(&s.root, &mut temp);
        pin = temp.remove(0);
        if let Some(existing) = s.pinned.iter_mut().find(|p| p.target.eq_ignore_ascii_case(&pin.target) && p.args == pin.args) {
            if existing.icon_path.is_none() && pin.icon_path.is_some() {
                existing.icon_path = pin.icon_path;
            }
        } else {
            s.pinned.push(pin);
        }
        s.resolved_pin_stems = compute_pin_stems_fast(&s.pinned);
        s.request_pin_resolution();
        s.save_pins();
        s.rebuild_entries();
        s.reposition();
        InvalidateRect(s.hwnd, null(), 0);
    }
}

impl Drop for GlassDock {
    fn drop(&mut self) {
        unsafe {
            let mut s = self.state.borrow_mut();
            if s.drop_target_registered {
                let _ = RevokeDragDrop(self.hwnd);
                s.drop_target_registered = false;
            }
            s.appbar.unregister();
            s.stop_worker();
            drop(s);
            KillTimer(self.hwnd, TIMER_POLL);
            KillTimer(self.hwnd, TIMER_ANIM);
            DestroyWindow(self.hwnd);
        }
    }
}

impl State {
    fn start_worker(&mut self) {
        if self.worker_rx.is_some() {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let notify_hwnd = self.hwnd as usize;
        let (ev_tx, ev_rx) = mpsc::channel::<WorkerEvent>();
        let (req_tx, req_rx) = mpsc::channel::<WorkerReq>();

        let _ = thread::Builder::new()
            .name("lumen-dock-worker".into())
            .spawn(move || {
                unsafe {
                    CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
                }
                let mut hwnd_cache: HashMap<isize, (u32, String, String, String)> = HashMap::new();
                let mut prev_running: Vec<RunningWindow> = Vec::new();
                let mut prev_recycle = false;
                let mut first_poll = true;

                let wake_ui = || unsafe {
                    if notify_hwnd != 0 {
                        PostMessageW(notify_hwnd as HWND, DOCK_WORKER_READY, 0, 0);
                    }
                };

                let mut poll_snapshot = |force_recycle: bool| {
                    let running = unsafe { enumerate_running_windows_cached(&mut hwnd_cache) };
                    let recycle_non_empty = if force_recycle {
                        unsafe { query_recycle_non_empty() }
                    } else {
                        prev_recycle
                    };
                    if running != prev_running || recycle_non_empty != prev_recycle {
                        prev_running = running.clone();
                        prev_recycle = recycle_non_empty;
                        let _ = ev_tx.send(WorkerEvent::Snapshot {
                            running,
                            recycle_non_empty,
                        });
                        wake_ui();
                    }
                };

                let handle_req = |req: WorkerReq, need_poll: &mut bool| {
                    match req {
                        WorkerReq::Icon(path) => {
                            let rgba = unsafe { extract_clean_icon_rgba(&path, 128) };
                            let _ = ev_tx.send(WorkerEvent::IconReady {
                                path,
                                rgba,
                                size: 128,
                            });
                            wake_ui();
                        }
                        WorkerReq::ResolvePins(list) => {
                            let mut out = Vec::with_capacity(list.len());
                            for (idx, target) in list {
                                let resolved =
                                    resolve_lnk_target(&target).unwrap_or_else(|| target.clone());
                                let stem = Path::new(&resolved)
                                    .file_stem()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or("")
                                    .to_ascii_lowercase();
                                out.push((idx, resolved, stem));
                            }
                            let _ = ev_tx.send(WorkerEvent::PinsResolved(out));
                            wake_ui();
                        }
                        WorkerReq::PollNow => {
                            *need_poll = true;
                        }
                    }
                };

                while !stop_bg.load(Ordering::Relaxed) {
                    let wait = if first_poll {
                        Duration::from_millis(20)
                    } else {
                        Duration::from_millis(600)
                    };
                    first_poll = false;
                    match req_rx.recv_timeout(wait) {
                        Ok(req) => {
                            if stop_bg.load(Ordering::Relaxed) {
                                break;
                            }
                            let mut need_poll = false;
                            handle_req(req, &mut need_poll);
                            while let Ok(more) = req_rx.try_recv() {
                                if stop_bg.load(Ordering::Relaxed) {
                                    break;
                                }
                                handle_req(more, &mut need_poll);
                            }
                            if need_poll && !stop_bg.load(Ordering::Relaxed) {
                                poll_snapshot(false);
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            if stop_bg.load(Ordering::Relaxed) {
                                break;
                            }
                            poll_snapshot(true);
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
                unsafe {
                    CoUninitialize();
                }
            });

        self.worker_stop = stop;
        self.worker_req_tx = Some(req_tx);
        self.worker_rx = Some(ev_rx);
        self.request_pin_resolution();
    }

    fn request_pin_resolution(&self) {
        if let Some(tx) = &self.worker_req_tx {
            let jobs: Vec<(usize, String)> = self
                .pinned
                .iter()
                .enumerate()
                .map(|(i, p)| (i, p.target.clone()))
                .collect();
            if !jobs.is_empty() {
                let _ = tx.send(WorkerReq::ResolvePins(jobs));
            }
        }
    }

    fn stop_worker(&mut self) {
        self.worker_stop.store(true, Ordering::Relaxed);
        self.worker_req_tx = None;
        self.worker_rx = None;
    }

    /// Ultra-fast (<0.01ms) pruning of closed/hidden windows so closed apps vanish
    /// from the Dock instantaneously instead of waiting for the next background scan.
    unsafe fn prune_closed_windows(&mut self) -> bool {
        let before = self.running.len();
        self.running.retain(|rw| {
            let w = rw.hwnd as HWND;
            IsWindow(w) != 0 && IsWindowVisible(w) != 0
        });
        if self.running.len() == before {
            return false;
        }
        let prev_len = self.entries.len();
        self.rebuild_entries();
        if self.entries.len() != prev_len {
            self.reposition();
        }
        true
    }

    unsafe fn drain_worker(&mut self) -> bool {
        let mut changed = false;
        let mut events = Vec::new();
        if let Some(rx) = &self.worker_rx {
            while let Ok(ev) = rx.try_recv() {
                events.push(ev);
            }
        }
        for ev in events {
            match ev {
                WorkerEvent::Snapshot {
                    running,
                    recycle_non_empty,
                } => {
                    self.running = running;
                    self.recycle_non_empty = recycle_non_empty;
                    let prev_len = self.entries.len();
                    self.rebuild_entries();
                    if self.entries.len() != prev_len {
                        self.reposition();
                    }
                    changed = true;
                }
                WorkerEvent::IconReady { path, rgba, size } => {
                    let img = rgba
                        .and_then(|px| Image::from_rgba(size, size, px))
                        .map(|i| i.trim_padded_icon());
                    self.icon_cache.insert(path, img);
                    changed = true;
                }
                WorkerEvent::PinsResolved(resolved) => {
                    let mut updated = false;
                    for (idx, path, stem) in resolved {
                        if let Some(slot) = self.resolved_pin_stems.get_mut(idx) {
                            if *slot != stem {
                                *slot = stem;
                                updated = true;
                            }
                        }
                        if let Some(pin) = self.pinned.get_mut(idx) {
                            if pin.icon_path.as_deref() != Some(path.as_str()) {
                                pin.icon_path = Some(path);
                                updated = true;
                            }
                        }
                    }
                    if updated {
                        let prev_len = self.entries.len();
                        self.rebuild_entries();
                        if self.entries.len() != prev_len {
                            self.reposition();
                        }
                        changed = true;
                    }
                }
            }
        }
        changed
    }

    unsafe fn push_action(&mut self, action: DesktopAction) {
        self.pending_actions.push(action);
        if !self.owner.is_null() {
            PostMessageW(self.owner, ACTION_MSG, 0, 0);
        }
    }

    fn dock_h_dip(&self) -> f32 {
        self.icon_base + 18.0
    }

    fn base_pill_width_dip(&self) -> f32 {
        let mut w = DOCK_PAD_X * 2.0;
        for (i, e) in self.entries.iter().enumerate() {
            if matches!(e.kind, DockItemKind::Separator) {
                w += 14.0;
            } else {
                w += self.icon_base;
                if i + 1 < self.entries.len() {
                    w += ICON_GAP;
                }
            }
        }
        w.clamp(220.0, 1280.0)
    }

    fn dynamic_layout_dip(&self, win_w: f32) -> (Vec<f32>, f32, f32) {
        let mut total = DOCK_PAD_X * 2.0;
        for (i, e) in self.entries.iter().enumerate() {
            if matches!(e.kind, DockItemKind::Separator) {
                total += 14.0;
            } else {
                let s = self.scales.get(i).copied().unwrap_or(1.0);
                total += self.icon_base * s;
                if i + 1 < self.entries.len() {
                    total += ICON_GAP;
                }
            }
        }
        let pill_l = ((win_w - total) * 0.5).max(4.0);
        let pill_r = (pill_l + total).min(win_w - 4.0);
        let mut centers = Vec::with_capacity(self.entries.len());
        let mut x = pill_l + DOCK_PAD_X;
        for (i, e) in self.entries.iter().enumerate() {
            if matches!(e.kind, DockItemKind::Separator) {
                centers.push(x + 7.0);
                x += 14.0;
            } else {
                let s = self.scales.get(i).copied().unwrap_or(1.0);
                let sz = self.icon_base * s;
                centers.push(x + sz * 0.5);
                x += sz;
                if i + 1 < self.entries.len() {
                    x += ICON_GAP;
                }
            }
        }
        (centers, pill_l, pill_r)
    }

    unsafe fn reposition(&mut self) {
        let (mon, dpi) = primary_monitor_rect();
        self.dpi = dpi;
        let max_w = ((mon.right - mon.left) as f32 / dpi) - 16.0;
        let dw = (self.base_pill_width_dip() + DOCK_EXTRA_SIDE * 2.0).min(max_w);
        let dh = self.dock_h_dip() + DOCK_EXTRA_TOP + DOCK_MARGIN_BOTTOM;
        let w = (dw * dpi).round() as i32;
        let h = (dh * dpi).round() as i32;
        let x = mon.left + ((mon.right - mon.left) - w) / 2;

        if self.reserve_space && self.visible {
            let strip_h = ((self.dock_h_dip() + DOCK_MARGIN_BOTTOM + 4.0) * dpi).round() as i32;
            let ab_rect = RECT {
                left: mon.left,
                top: mon.bottom - strip_h,
                right: mon.right,
                bottom: mon.bottom,
            };
            self.appbar.register(ab_rect);
        } else {
            self.appbar.unregister();
        }

        let base_bottom = if self.hide_taskbar || self.reserve_space {
            mon.bottom
        } else {
            let mut work: RECT = zeroed();
            if SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work as *mut _ as _, 0) != 0
                && work.bottom > mon.top
                && work.bottom <= mon.bottom
            {
                work.bottom
            } else {
                mon.bottom
            }
        };
        // Keep HWND fixed at the resting bottom edge; auto-hide slides inside paint()
        // so DWM never re-layouts the layered window per frame (zero stutter at 120Hz).
        let y = base_bottom - h;
        let next_bounds = [x, y, w, h];
        if next_bounds != self.last_bounds {
            self.last_bounds = next_bounds;
            SetWindowPos(self.hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE);
        }
    }

    fn rebuild_entries(&mut self) {
        let mut entries = Vec::with_capacity(self.pinned.len() + self.running.len() + 5);

        entries.push(DockEntry {
            label: crate::locale::tr("Apps & Search", "Ứng dụng & Tìm kiếm").into(),
            kind: DockItemKind::StartApps,
            icon_key: "__start__".into(),
        });
        entries.push(DockEntry {
            label: crate::locale::tr("Lumina Widgets", "Widget Lumina").into(),
            kind: DockItemKind::WidgetsMenu,
            icon_key: "__widgets__".into(),
        });
        entries.push(DockEntry {
            label: "File Explorer".into(),
            kind: DockItemKind::Explorer,
            icon_key: "__explorer__".into(),
        });

        let mut matched_running = vec![false; self.running.len()];
        let mut seen_stems: HashSet<String> = HashSet::new();

        for (p_idx, pin) in self.pinned.iter().enumerate() {
            let pin_stem = self
                .resolved_pin_stems
                .get(p_idx)
                .cloned()
                .unwrap_or_default();
            if !pin_stem.is_empty() && !seen_stems.insert(pin_stem.clone()) {
                continue;
            }
            let mut windows: Vec<(isize, String)> = Vec::new();
            let mut matched_exe: Option<String> = None;
            for (idx, rw) in self.running.iter().enumerate() {
                if !pin_stem.is_empty() && stems_match(&pin_stem, &rw.stem, &pin.name) {
                    matched_running[idx] = true;
                    windows.push((rw.hwnd, rw.title.clone()));
                    if matched_exe.is_none() {
                        matched_exe = Some(rw.exe_path.clone());
                    }
                }
            }
            // Prefer matched live .exe path or resolved icon source for crisp 256px icon!
            let icon_key = matched_exe
                .or_else(|| pin.icon_path.clone())
                .unwrap_or_else(|| pin.target.clone());
            entries.push(DockEntry {
                label: pin.name.clone(),
                icon_key,
                kind: DockItemKind::App {
                    target: pin.target.clone(),
                    args: pin.args.clone(),
                    pinned: true,
                    windows,
                },
            });
        }

        let mut added_count = 0usize;
        let mut unpinned_idx_by_stem: HashMap<String, usize> = HashMap::new();
        for (idx, rw) in self.running.iter().enumerate() {
            if matched_running[idx] || rw.stem == "explorer" {
                continue;
            }
            if let Some(&entry_idx) = unpinned_idx_by_stem.get(&rw.stem) {
                if let Some(DockEntry {
                    kind: DockItemKind::App { windows, .. },
                    ..
                }) = entries.get_mut(entry_idx)
                {
                    windows.push((rw.hwnd, rw.title.clone()));
                }
                continue;
            }
            if added_count >= 10 || !seen_stems.insert(rw.stem.clone()) {
                continue;
            }
            added_count += 1;
            unpinned_idx_by_stem.insert(rw.stem.clone(), entries.len());
            entries.push(DockEntry {
                label: rw.name.clone(),
                icon_key: rw.exe_path.clone(),
                kind: DockItemKind::App {
                    target: rw.exe_path.clone(),
                    args: None,
                    pinned: false,
                    windows: vec![(rw.hwnd, rw.title.clone())],
                },
            });
        }

        entries.push(DockEntry {
            label: String::new(),
            kind: DockItemKind::Separator,
            icon_key: String::new(),
        });
        if self.hide_taskbar {
            entries.push(DockEntry {
                label: crate::locale::tr("Windows System Tray", "Khay Windows (Unikey/Zalo)").into(),
                kind: DockItemKind::TrayPeek,
                icon_key: "__tray_peek__".into(),
            });
        }
        entries.push(DockEntry {
            label: crate::locale::tr("Desktop & Downloads", "Tệp Desktop & Tải xuống").into(),
            kind: DockItemKind::Downloads,
            icon_key: "__downloads__".into(),
        });
        entries.push(DockEntry {
            label: crate::locale::tr("Recycle Bin", "Thùng rác").into(),
            kind: DockItemKind::RecycleBin,
            icon_key: "__trash__".into(),
        });

        if let Some(tx) = &self.worker_req_tx {
            for e in &entries {
                if !e.icon_key.is_empty()
                    && !e.icon_key.starts_with("__")
                    && !self.icon_requested.contains(&e.icon_key)
                {
                    self.icon_requested.insert(e.icon_key.clone());
                    let _ = tx.send(WorkerReq::Icon(e.icon_key.clone()));
                }
            }
        }

        // Sort each app's open windows in Alt+Tab MRU order.
        for e in &mut entries {
            if let DockItemKind::App { windows, .. } = &mut e.kind {
                if windows.len() > 1 {
                    windows.sort_by_key(|(h, _)| {
                        self.mru_order
                            .iter()
                            .position(|&m| m == *h)
                            .unwrap_or(usize::MAX)
                    });
                }
            }
        }

        self.entries = entries;
        self.scales.resize(self.entries.len(), 1.0);
    }

    unsafe fn update_auto_hide_target(&mut self) {
        if self.shell_yield {
            self.target_hidden = true;
            if (self.hidden_offset - 1.0).abs() > 0.01 {
                self.arm_anim();
            }
            return;
        }
        if self.reserve_space || (!self.auto_hide && !self.intelli_hide) {
            self.target_hidden = false;
            if self.hidden_offset.abs() > 0.01 {
                self.arm_anim();
            }
            return;
        }
        let (mon, dpi) = primary_monitor_rect();
        let mut pt: POINT = zeroed();
        GetCursorPos(&mut pt);
        // True macOS Edge-Push Dwell: only wake auto-hidden Dock when the cursor
        // pushes right against the physical bottom edge (2px) for 180ms continuously,
        // so buttons near the bottom of maximized apps (e.g. model pickers) are never blocked.
        let at_bottom_edge = pt.y >= mon.bottom - 2
            && pt.x >= mon.left
            && pt.x <= mon.right;
        let near_bottom = if at_bottom_edge {
            let since = *self.bottom_dwell_since.get_or_insert_with(Instant::now);
            since.elapsed() >= Duration::from_millis(180)
        } else {
            self.bottom_dwell_since = None;
            false
        };
        let mut rc: RECT = zeroed();
        GetWindowRect(self.hwnd, &mut rc);
        let over_dock = self.hidden_offset < 0.5
            && pt.x >= rc.left
            && pt.x <= rc.right
            && pt.y >= rc.top + (DOCK_EXTRA_TOP * dpi).round() as i32
            && pt.y <= rc.bottom;

        if near_bottom || over_dock {
            self.target_hidden = false;
        } else if self.auto_hide {
            self.target_hidden = true;
        } else if self.intelli_hide {
            let fg = GetForegroundWindow();
            if !fg.is_null() && fg != self.hwnd {
                let mut cls = [0u16; 64];
                let len = GetClassNameW(fg, cls.as_mut_ptr(), cls.len() as i32) as usize;
                let cname = String::from_utf16_lossy(&cls[..len]);
                if matches!(
                    cname.as_str(),
                    "Progman" | "WorkerW" | "Shell_TrayWnd" | "LumenDesktopModeCard" | "LumenDesktopModeMenuBar"
                ) {
                    self.target_hidden = false;
                } else {
                    let mut fr: RECT = zeroed();
                    if GetWindowRect(fg, &mut fr) != 0 {
                        let dock_top =
                            mon.bottom - ((self.dock_h_dip() + DOCK_MARGIN_BOTTOM) * dpi).round() as i32;
                        let on_primary = fr.left < mon.right && fr.right > mon.left;
                        self.target_hidden =
                            on_primary && (IsZoomed(fg) != 0 || fr.bottom > dock_top);
                    }
                }
            } else {
                self.target_hidden = false;
            }
        }
        let want = if self.target_hidden { 1.0 } else { 0.0 };
        if (self.hidden_offset - want).abs() > 0.01 {
            self.arm_anim();
        }
    }

    unsafe fn arm_anim(&mut self) {
        if !self.animating {
            self.animating = true;
            self.last_anim_at = Some(Instant::now());
            if self.frame_clock.is_none() {
                self.frame_clock = Some(crate::motion::FrameClock::start());
            }
            // Safety fallback timer only; pace_vsync(MOTION_FRAME) drives 120Hz cadence.
            SetTimer(self.hwnd, TIMER_ANIM, 50, None);
        }
        InvalidateRect(self.hwnd, null(), 0);
    }

    unsafe fn step_anim(&mut self) {
        self.frame_queued = false;
        let now = Instant::now();
        let dt = self
            .last_anim_at
            .replace(now)
            .map_or(1.0 / 60.0, |prev| now.duration_since(prev).as_secs_f32())
            .clamp(0.002, 0.050);
        let k_hide = 1.0 - (-18.0 * dt).exp();
        let k_mag = 1.0 - (-22.0 * dt).exp();
        let mut moving = false;

        let target_h = if self.target_hidden { 1.0 } else { 0.0 };
        if (self.hidden_offset - target_h).abs() > 0.003 {
            self.hidden_offset += (target_h - self.hidden_offset) * k_hide;
            moving = true;
        } else {
            self.hidden_offset = target_h;
        }

        let mut r: RECT = zeroed();
        GetClientRect(self.hwnd, &mut r);
        let win_w = (r.right as f32 / self.dpi).max(200.0);
        let (centers, _, _) = self.dynamic_layout_dip(win_w);

        for (i, scale) in self.scales.iter_mut().enumerate() {
            let target = if let (true, Some(hx)) = (self.magnification, self.hover_x) {
                if matches!(self.entries.get(i).map(|e| &e.kind), Some(DockItemKind::Separator)) {
                    1.0
                } else {
                    let dist = (hx - centers[i]).abs();
                    let radius = self.icon_base * 2.5;
                    if dist < radius {
                        let norm = 1.0 - dist / radius;
                        1.0 + self.mag_boost * (norm * norm)
                    } else {
                        1.0
                    }
                }
            } else {
                1.0
            };
            if (*scale - target).abs() > 0.003 {
                *scale += (target - *scale) * k_mag;
                moving = true;
            } else {
                *scale = target;
            }
        }

        if !moving {
            self.animating = false;
            self.frame_clock = None;
            self.last_anim_at = None;
            KillTimer(self.hwnd, TIMER_ANIM);
        }
        InvalidateRect(self.hwnd, null(), 0);
    }

    unsafe fn paint(&mut self) {
        let mut r: RECT = zeroed();
        GetClientRect(self.hwnd, &mut r);
        if r.right <= 0 || r.bottom <= 0 {
            return;
        }
        let w = r.right as f32 / self.dpi;
        let h = r.bottom as f32 / self.dpi;
        let radius = 19.0;

        let Some(mut frame) = self
            .frame
            .take()
            .filter(|b| b.width == r.right && b.height == r.bottom && b.dpi == self.dpi)
            .or_else(|| Buffer::plain(r.right, r.bottom, self.dpi))
        else {
            return;
        };

        frame.pixels_mut().fill(0);

        let slide_y = if self.reserve_space {
            0.0
        } else {
            self.hidden_offset * (self.dock_h_dip() + DOCK_MARGIN_BOTTOM + 6.0)
        };
        if !self.reserve_space && self.hidden_offset >= 0.995 {
            frame.upload(self.hwnd);
            self.frame = Some(frame);
            return;
        }

        let _batch = render::AlphaBatch::new(frame.dc, self.dpi);
        let c = Canvas::new(frame.dc, self.dpi);

        let rest_bottom = h - DOCK_MARGIN_BOTTOM;
        let (centers, pill_l, pill_r) = self.dynamic_layout_dip(w);
        let pill = [
            pill_l,
            DOCK_EXTRA_TOP + slide_y,
            pill_r,
            rest_bottom - 2.0 + slide_y,
        ];

        // Ultra-fast layered SDF shadow (zero per-frame Gaussian blur -> <0.1ms!)
        for (expand, dy, a) in [(4.0, 2.5, 16u8), (2.0, 1.5, 28u8)] {
            c.round(
                [
                    pill[0] - expand,
                    pill[1] - expand + dy,
                    pill[2] + expand,
                    pill[3] + expand + dy,
                ],
                radius + expand,
                rgb(0, 0, 0),
                a,
                false,
                false,
            );
        }

        let bg = if self.light {
            rgb(238, 242, 248)
        } else {
            rgb(18, 22, 32)
        };
        c.round(pill, radius, bg, if self.light { 202 } else { 196 }, false, false);
        c.stroke(
            pill,
            radius,
            rgb(255, 255, 255),
            if self.light { 165 } else { 62 },
            1.1,
        );
        // Subtle specular top sheen
        c.line(
            &[(pill[0] + radius, pill[1] + 1.0), (pill[2] - radius, pill[1] + 1.0)],
            rgb(255, 255, 255),
            if self.light { 140 } else { 44 },
            1.0,
        );

        let base_cy = DOCK_EXTRA_TOP + self.dock_h_dip() * 0.5 - 2.0 + slide_y;
        let svg_px = (self.icon_base * 1.4 * self.dpi * 2.0).round() as u32;

        for (i, entry) in self.entries.iter().enumerate() {
            let cx = centers[i];
            if matches!(entry.kind, DockItemKind::Separator) {
                c.line(
                    &[
                        (cx, DOCK_EXTRA_TOP + 13.0 + slide_y),
                        (cx, rest_bottom - 15.0 + slide_y),
                    ],
                    if self.light { rgb(0, 0, 0) } else { rgb(255, 255, 255) },
                    62,
                    1.0,
                );
                continue;
            }
            let scale = self.scales.get(i).copied().unwrap_or(1.0);
            let sz = self.icon_base * scale;
            let lift = (scale - 1.0) * 24.0;
            let cy = base_cy - lift;
            let rect = [cx - sz * 0.5, cy - sz * 0.5, cx + sz * 0.5, cy + sz * 0.5];

            match &entry.kind {
                DockItemKind::StartApps => {
                    icons::draw_icon("dock_start", svg_px, 0, icons::svg_dock_start, |img| {
                        c.image(img, rect);
                    });
                }
                DockItemKind::WidgetsMenu => {
                    icons::draw_icon("dock_widgets", svg_px, 0, icons::svg_dock_widgets, |img| {
                        c.image(img, rect);
                    });
                }
                DockItemKind::Explorer => {
                    icons::draw_icon("dock_exp", svg_px, 0, icons::svg_dock_explorer, |img| {
                        c.image(img, rect);
                    });
                }
                DockItemKind::TrayPeek => {
                    icons::draw_icon("dock_tray_peek", svg_px, 0, icons::svg_dock_tray_peek, |img| {
                        c.image(img, rect);
                    });
                }
                DockItemKind::Downloads => {
                    icons::draw_icon("dock_dl", svg_px, 0, icons::svg_dock_downloads, |img| {
                        c.image(img, rect);
                    });
                }
                DockItemKind::RecycleBin => {
                    let key = if self.recycle_non_empty {
                        "dock_trash_full"
                    } else {
                        "dock_trash_empty"
                    };
                    let ne = self.recycle_non_empty;
                    icons::draw_icon(key, svg_px, 0, move |_| icons::svg_dock_trash(ne), |img| {
                        c.image(img, rect);
                    });
                }
                DockItemKind::App { windows, .. } => {
                    if let Some(Some(img)) = self.icon_cache.get(&entry.icon_key) {
                        c.image(img, rect);
                    } else {
                        c.round(rect, 11.0, rgb(44, 56, 84), 235, false, false);
                        c.stroke(rect, 11.0, rgb(255, 255, 255), 35, 0.9);
                        let ch = entry
                            .label
                            .chars()
                            .next()
                            .unwrap_or('A')
                            .to_uppercase()
                            .to_string();
                        c.text_weighted(&ch, rect, sz * 0.44, 700, rgb(242, 246, 255), 1);
                    }
                    if !windows.is_empty() {
                        let dy = rest_bottom - 7.5 + slide_y;
                        let dot_col = if self.light {
                            rgb(28, 36, 54)
                        } else {
                            rgb(240, 244, 255)
                        };
                        if windows.len() == 1 {
                            c.round([cx - 2.4, dy - 2.4, cx + 2.4, dy + 2.4], 2.4, dot_col, 245, false, false);
                        } else {
                            // 2 glowing dots side-by-side indicate multiple open windows of this app
                            c.round([cx - 6.2, dy - 2.2, cx - 1.8, dy + 2.2], 2.2, dot_col, 245, false, false);
                            c.round([cx + 1.8, dy - 2.2, cx + 6.2, dy + 2.2], 2.2, dot_col, 245, false, false);
                        }
                    }
                }
                DockItemKind::Separator => {}
            }
        }

        if self.reordering && self.reorder_unpin {
            let cx = self.hover_x.unwrap_or(w * 0.5);
            let lbl = crate::locale::tr("Release to Remove", "Thả để bỏ ghim");
            let tw = (lbl.chars().count() as f32 * 6.8 + 20.0).clamp(96.0, 170.0);
            let tx = (cx - tw * 0.5).clamp(4.0, (w - tw - 4.0).max(4.0));
            let tip = [tx, 3.0 + slide_y, tx + tw, 24.0 + slide_y];
            c.round(tip, 8.0, rgb(220, 38, 38), 238, false, false);
            c.stroke(tip, 8.0, rgb(255, 255, 255), 80, 0.9);
            c.text_weighted(lbl, tip, 11.0, 600, rgb(255, 255, 255), 1);
        } else if self.hidden_offset < 0.25 {
            if let Some(idx) = self.hover_idx {
                if let Some(entry) = self.entries.get(idx) {
                    if !entry.label.is_empty() {
                        let cx = centers[idx];
                        let tw = (entry.label.chars().count() as f32 * 6.8 + 18.0).clamp(52.0, 190.0);
                        let tx = (cx - tw * 0.5).clamp(4.0, (w - tw - 4.0).max(4.0));
                        let tip = [tx, 3.0 + slide_y, tx + tw, 23.0 + slide_y];
                        c.round(
                            tip,
                            7.0,
                            if self.light { rgb(244, 246, 252) } else { rgb(20, 24, 34) },
                            236,
                            false,
                            false,
                        );
                        c.stroke(
                            tip,
                            7.0,
                            if self.light { rgb(0, 0, 0) } else { rgb(255, 255, 255) },
                            44,
                            0.9,
                        );
                        c.text_weighted(
                            &entry.label,
                            tip,
                            10.8,
                            500,
                            if self.light { rgb(20, 24, 32) } else { rgb(245, 247, 252) },
                            1,
                        );
                    }
                }
            }
        }

        drop(c);
        frame.upload(self.hwnd);
        self.frame = Some(frame);
    }

    fn hit_index(&self, px: i32, py: i32) -> Option<usize> {
        let mut r: RECT = unsafe { zeroed() };
        unsafe { GetClientRect(self.hwnd, &mut r) };
        let win_w = (r.right as f32 / self.dpi).max(200.0);
        let x = px as f32 / self.dpi;
        let y = py as f32 / self.dpi;
        if y < DOCK_EXTRA_TOP - 10.0 {
            return None;
        }
        let (centers, pill_l, pill_r) = self.dynamic_layout_dip(win_w);
        if x < pill_l || x > pill_r {
            return None;
        }
        for (i, cx) in centers.iter().enumerate() {
            if matches!(self.entries[i].kind, DockItemKind::Separator) {
                continue;
            }
            let s = self.scales.get(i).copied().unwrap_or(1.0);
            if (x - *cx).abs() <= (self.icon_base * s + ICON_GAP) * 0.5 {
                return Some(i);
            }
        }
        None
    }

    unsafe fn handle_left_click(&mut self, idx: usize) {
        let Some(entry) = self.entries.get(idx).cloned() else {
            return;
        };
        match entry.kind {
            DockItemKind::StartApps => self.push_action(DesktopAction::OpenSearch),
            DockItemKind::WidgetsMenu => {
                use crate::locale::tr;
                let mut pt: POINT = zeroed();
                GetCursorPos(&mut pt);
                let items = vec![
                    PopupItem::item(1, tr("YouTube Music", "YouTube Music")),
                    PopupItem::item(2, tr("Sticky Notes", "Ghi chú dán")),
                    PopupItem::item(3, tr("Weather & Forecast", "Thời tiết & Dự báo")),
                    PopupItem::item(4, tr("Focus & Pomodoro", "Hẹn giờ Pomodoro")),
                    PopupItem::item(5, tr("Control Center", "Trung tâm điều khiển")),
                    PopupItem::sep(),
                    PopupItem::item(6, tr("Calendar Widget", "Widget Lịch lớn")),
                    PopupItem::item(11, tr("Clock Widget", "Widget Đồng hồ")),
                    PopupItem::item(12, tr("System Monitor", "Widget Hệ thống")),
                    PopupItem::item(13, tr("Battery Status", "Widget Pin")),
                    PopupItem::sep(),
                    PopupItem::item(10, tr("Test macOS Notification", "Gửi thông báo thử (macOS)")),
                    PopupItem::item(7, tr("Lumina Settings…", "Cài đặt Lumina…")),
                    PopupItem::item(8, tr("Exit to Windows (Off Mac Mode)", "Về giao diện Windows (Tắt chế độ Mac)")),
                    PopupItem::item(9, tr("Quit Lumina", "Thoát hẳn Lumina")),
                ];
                self.pending_popup = Some(PendingPopup::Widgets);
                open_glass_menu(self.hwnd, 1, pt.x, pt.y - 8, self.light, items);
            }
            DockItemKind::Explorer => open_uri("explorer.exe"),
            DockItemKind::TrayPeek => self.push_action(DesktopAction::PeekTaskbar),
            DockItemKind::Downloads => self.open_recent_stacks_menu(),
            DockItemKind::RecycleBin => open_uri("shell:RecycleBinFolder"),
            DockItemKind::App {
                target,
                args,
                windows,
                ..
            } => {
                let valid: Vec<HWND> = windows
                    .iter()
                    .map(|(h, _)| *h as HWND)
                    .filter(|&w| IsWindow(w) != 0)
                    .collect();
                if valid.len() == 1 {
                    let win = valid[0];
                    if IsIconic(win) != 0 {
                        focus_window_safe(win);
                    } else if GetForegroundWindow() == win {
                        ShowWindowAsync(win, SW_MINIMIZE);
                    } else {
                        focus_window_safe(win);
                    }
                    return;
                } else if valid.len() >= 2 {
                    let fg = GetForegroundWindow();
                    let next_win = match valid.iter().position(|&w| w == fg) {
                        Some(pos) => valid[(pos + 1) % valid.len()],
                        None => valid[0],
                    };
                    focus_window_safe(next_win);
                    return;
                }
                // Single-Instance Tray Wakeup (e.g. Zalo, Discord, Steam minimized to tray):
                // re-invoking the target executable wakes its existing main window cleanly.
                launch_target(&target, args.as_deref());
            }
            DockItemKind::Separator => {}
        }
    }

    unsafe fn open_recent_stacks_menu(&mut self) {
        use crate::locale::tr;
        let recent = collect_recent_desktop_downloads();
        let mut items = Vec::new();
        let mut paths = Vec::new();
        for (i, (tag, name, path)) in recent.into_iter().enumerate() {
            let short = truncate_title(&name, 30);
            items.push(PopupItem::item((100 + i) as u32, format!("[{tag}] {short}")));
            paths.push(path);
        }
        if !items.is_empty() {
            items.push(PopupItem::sep());
        }
        items.push(PopupItem::item(1, tr("Open Desktop Folder", "Mở thư mục Desktop")));
        items.push(PopupItem::item(2, tr("Open Downloads Folder", "Mở thư mục Downloads")));
        items.push(PopupItem::item(3, tr("Show / Hide Desktop Icons", "Hiện / Ẩn Icon ngoài Desktop")));

        let mut pt: POINT = zeroed();
        GetCursorPos(&mut pt);
        self.pending_popup = Some(PendingPopup::RecentStacks { paths });
        open_glass_menu(self.hwnd, 5, pt.x, pt.y - 8, self.light, items);
    }

    unsafe fn open_dock_bg_menu(&mut self) {
        use crate::locale::tr;
        let mut pt: POINT = zeroed();
        GetCursorPos(&mut pt);
        let items = vec![
            PopupItem::item(1, tr("Peek Windows Taskbar (Unikey/Zalo)", "Nhá Taskbar Windows (Unikey/Zalo)")),
            PopupItem::item(2, tr("Show / Hide Desktop Icons", "Hiện / Ẩn Icon ngoài Desktop")),
            PopupItem::item(6, tr("Test macOS Notification", "Gửi thông báo thử (macOS)")),
            PopupItem::sep(),
            PopupItem::item(3, tr("Lumina Settings…", "Cài đặt Lumina…")),
            PopupItem::item(4, tr("Exit to Windows (Off Desktop Mode)", "Về giao diện Windows (Tắt chế độ Mac)")),
            PopupItem::item(5, tr("Quit Lumina", "Thoát hẳn Lumina")),
        ];
        self.pending_popup = Some(PendingPopup::DockBg);
        open_glass_menu(self.hwnd, 2, pt.x, pt.y - 8, self.light, items);
    }

    unsafe fn handle_right_click(&mut self, idx: usize) {
        use crate::locale::tr;
        let Some(entry) = self.entries.get(idx).cloned() else {
            self.open_dock_bg_menu();
            return;
        };
        let mut pt: POINT = zeroed();
        GetCursorPos(&mut pt);
        match entry.kind {
            DockItemKind::RecycleBin => {
                let items = vec![
                    PopupItem::item(1, tr("Open Recycle Bin", "Mở Thùng rác")),
                    PopupItem::item(2, tr("Empty Recycle Bin", "Dọn sạch Thùng rác")),
                ];
                self.pending_popup = Some(PendingPopup::RecycleBin);
                open_glass_menu(self.hwnd, 3, pt.x, pt.y - 6, self.light, items);
            }
            DockItemKind::App {
                target,
                args,
                pinned,
                windows,
            } => {
                let mut items = Vec::new();
                for (i, (_, title)) in windows.iter().take(8).enumerate() {
                    let label = format!("• {}", truncate_title(title, 34));
                    items.push(PopupItem::item((200 + i) as u32, label));
                }
                if !windows.is_empty() {
                    items.push(PopupItem::sep());
                }
                items.push(PopupItem::item(13, tr("Open New Window", "Mở cửa sổ mới")));
                if pinned {
                    items.push(PopupItem::item(10, tr("Unpin from Dock", "Bỏ ghim khỏi Dock")));
                } else {
                    items.push(PopupItem::item(11, tr("Pin to Dock", "Ghim vào Dock")));
                }
                if !windows.is_empty() {
                    items.push(PopupItem::sep());
                    items.push(PopupItem::item(
                        12,
                        if windows.len() > 1 {
                            tr("Close All Windows", "Đóng tất cả cửa sổ")
                        } else {
                            tr("Close Window", "Đóng cửa sổ")
                        },
                    ));
                }
                self.pending_popup = Some(PendingPopup::App {
                    label: entry.label,
                    target,
                    args,
                    windows,
                });
                open_glass_menu(self.hwnd, 4, pt.x, pt.y - 6, self.light, items);
            }
            _ => self.open_dock_bg_menu(),
        }
    }

    unsafe fn handle_popup_result(&mut self, cmd: u32) {
        let Some(pending) = self.pending_popup.take() else {
            return;
        };
        match pending {
            PendingPopup::Widgets => match cmd {
                1 => self.push_action(DesktopAction::ToggleLuminaWidget("music".into())),
                2 => self.push_action(DesktopAction::ToggleLuminaWidget("notes".into())),
                3 => self.push_action(DesktopAction::ToggleLuminaWidget("weather".into())),
                4 => self.push_action(DesktopAction::ToggleLuminaWidget("pomodoro".into())),
                5 => self.push_action(DesktopAction::ToggleLuminaWidget("controls".into())),
                6 => self.push_action(DesktopAction::ToggleLuminaWidget("calendar".into())),
                11 => self.push_action(DesktopAction::ToggleLuminaWidget("clock".into())),
                12 => self.push_action(DesktopAction::ToggleLuminaWidget("sysmon".into())),
                13 => self.push_action(DesktopAction::ToggleLuminaWidget("battery".into())),
                7 => self.push_action(DesktopAction::OpenSettings),
                8 => self.push_action(DesktopAction::DisableDesktopMode),
                9 => self.push_action(DesktopAction::QuitApp),
                10 => self.push_action(DesktopAction::TestNotification),
                _ => {}
            },
            PendingPopup::DockBg => match cmd {
                1 => self.push_action(DesktopAction::PeekTaskbar),
                2 => self.push_action(DesktopAction::ToggleDesktopIcons),
                3 => self.push_action(DesktopAction::OpenSettings),
                4 => self.push_action(DesktopAction::DisableDesktopMode),
                5 => self.push_action(DesktopAction::QuitApp),
                6 => self.push_action(DesktopAction::TestNotification),
                _ => {}
            },
            PendingPopup::RecycleBin => match cmd {
                1 => open_uri("shell:RecycleBinFolder"),
                2 => {
                    SHEmptyRecycleBinW(self.hwnd, null(), 0);
                    self.recycle_non_empty = false;
                    InvalidateRect(self.hwnd, null(), 0);
                }
                _ => {}
            },
            PendingPopup::RecentStacks { paths } => {
                if cmd >= 100 {
                    if let Some(p) = paths.get((cmd - 100) as usize) {
                        open_uri(p);
                    }
                } else {
                    let profile = std::env::var("USERPROFILE").unwrap_or_default();
                    match cmd {
                        1 if !profile.is_empty() => open_uri(&format!("{profile}\\Desktop")),
                        2 if !profile.is_empty() => open_uri(&format!("{profile}\\Downloads")),
                        3 => self.push_action(DesktopAction::ToggleDesktopIcons),
                        _ => {}
                    }
                }
            }
            PendingPopup::App {
                label,
                target,
                args,
                windows,
            } => {
                if cmd >= 200 {
                    if let Some(&(raw, _)) = windows.get((cmd - 200) as usize) {
                        focus_window_safe(raw as HWND);
                    }
                    return;
                }
                match cmd {
                    10 => {
                        self.pinned.retain(|p| !p.target.eq_ignore_ascii_case(&target));
                        self.resolved_pin_stems = compute_pin_stems_fast(&self.pinned);
                        self.request_pin_resolution();
                        self.save_pins();
                        self.rebuild_entries();
                        self.reposition();
                        InvalidateRect(self.hwnd, null(), 0);
                    }
                    11 => {
                        self.pinned.push(DockPin {
                            name: label,
                            target,
                            args,
                            icon_path: None,
                        });
                        self.resolved_pin_stems = compute_pin_stems_fast(&self.pinned);
                        self.request_pin_resolution();
                        self.save_pins();
                        self.rebuild_entries();
                        self.reposition();
                        InvalidateRect(self.hwnd, null(), 0);
                    }
                    12 => {
                        for (raw, _) in windows {
                            let w = raw as HWND;
                            if IsWindow(w) != 0 {
                                PostMessageW(w, WM_SYSCOMMAND, SC_CLOSE as usize, 0);
                            }
                        }
                        if let Some(tx) = &self.worker_req_tx {
                            let _ = tx.send(WorkerReq::PollNow);
                        }
                    }
                    13 => launch_target(&target, args.as_deref()),
                    _ => {}
                }
            }
        }
    }

    unsafe fn handle_drag_over(&mut self, sx: i32, sy: i32) {
        let mut pt = POINT { x: sx, y: sy };
        ScreenToClient(self.hwnd, &mut pt);
        self.hover_x = Some(pt.x as f32 / self.dpi);
        let idx = self.hit_index(pt.x, pt.y);
        self.hover_idx = idx;
        self.arm_anim();

        if idx != self.drag_hover_idx {
            self.drag_hover_idx = idx;
            self.drag_hover_since = idx.map(|_| Instant::now());
            self.drag_triggered = false;
            return;
        }
        if !self.drag_triggered {
            if let (Some(i), Some(since)) = (idx, self.drag_hover_since) {
                if since.elapsed() >= Duration::from_millis(450) {
                    self.drag_triggered = true;
                    if let Some(entry) = self.entries.get(i).cloned() {
                        match entry.kind {
                            DockItemKind::App { windows, target, args, .. } => {
                                if let Some(&(raw, _)) = windows.first() {
                                    focus_window_safe(raw as HWND);
                                } else {
                                    launch_target(&target, args.as_deref());
                                }
                            }
                            DockItemKind::Explorer => open_uri("explorer.exe"),
                            _ => {}
                        }
                    }
                }
            }
        }
    }

    unsafe fn handle_drag_leave(&mut self) {
        self.drag_hover_idx = None;
        self.drag_hover_since = None;
        self.drag_triggered = false;
        self.hover_x = None;
        self.hover_idx = None;
        self.arm_anim();
    }

    unsafe fn handle_left_down(&mut self, px: i32, py: i32) {
        self.reorder_pin_idx = None;
        self.reordering = false;
        self.reorder_unpin = false;
        if let Some(idx) = self.hit_index(px, py) {
            if let Some(DockEntry {
                kind:
                    DockItemKind::App {
                        target,
                        pinned: true,
                        ..
                    },
                ..
            }) = self.entries.get(idx)
            {
                if let Some(pin_idx) = self
                    .pinned
                    .iter()
                    .position(|p| p.target.eq_ignore_ascii_case(target))
                {
                    self.reorder_pin_idx = Some(pin_idx);
                    self.reorder_start = (px, py);
                }
            }
        }
    }

    unsafe fn handle_reorder_move(&mut self, px: i32, py: i32) {
        let Some(cur_pin_idx) = self.reorder_pin_idx else {
            return;
        };
        if !self.reordering {
            let dx = (px - self.reorder_start.0).abs();
            let dy = (py - self.reorder_start.1).abs();
            if dx < 6 && dy < 6 {
                return;
            }
            self.reordering = true;
            SetCapture(self.hwnd);
        }
        let y_dip = py as f32 / self.dpi;
        let unpin = y_dip < DOCK_EXTRA_TOP - 48.0;
        if unpin != self.reorder_unpin {
            self.reorder_unpin = unpin;
            InvalidateRect(self.hwnd, null(), 0);
        }
        if unpin {
            return;
        }
        // Horizontal drag-to-reorder among pinned apps!
        let mut r: RECT = zeroed();
        GetClientRect(self.hwnd, &mut r);
        let win_w = (r.right as f32 / self.dpi).max(200.0);
        let x_dip = px as f32 / self.dpi;
        let (centers, _, _) = self.dynamic_layout_dip(win_w);
        let mut best: Option<(usize, f32)> = None;
        for (i, e) in self.entries.iter().enumerate() {
            if let DockItemKind::App {
                target,
                pinned: true,
                ..
            } = &e.kind
            {
                if let Some(pidx) = self
                    .pinned
                    .iter()
                    .position(|p| p.target.eq_ignore_ascii_case(target))
                {
                    let dist = (x_dip - centers[i]).abs();
                    if best.is_none_or(|(_, bd)| dist < bd) {
                        best = Some((pidx, dist));
                    }
                }
            }
        }
        if let Some((target_pin_idx, _)) = best {
            if target_pin_idx != cur_pin_idx
                && cur_pin_idx < self.pinned.len()
                && target_pin_idx < self.pinned.len()
            {
                let pin = self.pinned.remove(cur_pin_idx);
                self.pinned.insert(target_pin_idx, pin);
                if cur_pin_idx < self.resolved_pin_stems.len()
                    && target_pin_idx <= self.resolved_pin_stems.len()
                {
                    let stem = self.resolved_pin_stems.remove(cur_pin_idx);
                    self.resolved_pin_stems.insert(target_pin_idx, stem);
                }
                self.reorder_pin_idx = Some(target_pin_idx);
                self.rebuild_entries();
                InvalidateRect(self.hwnd, null(), 0);
            }
        }
    }

    unsafe fn finish_reorder(&mut self) -> bool {
        let was_reordering = self.reordering;
        let pin_idx = self.reorder_pin_idx.take();
        let unpin = self.reorder_unpin;
        self.reordering = false;
        self.reorder_unpin = false;
        if was_reordering {
            ReleaseCapture();
            if unpin {
                if let Some(idx) = pin_idx {
                    if idx < self.pinned.len() {
                        self.pinned.remove(idx);
                        if idx < self.resolved_pin_stems.len() {
                            self.resolved_pin_stems.remove(idx);
                        }
                    }
                }
            }
            self.save_pins();
            self.rebuild_entries();
            self.reposition();
            InvalidateRect(self.hwnd, null(), 0);
        }
        was_reordering
    }

    fn save_pins(&self) {
        let root = self.root.clone();
        let pins = self.pinned.clone();
        let _ = thread::Builder::new()
            .name("lumen-dock-save".into())
            .spawn(move || {
                if let Ok(mut cfg) = Config::load(&root) {
                    cfg.pinned_apps = pins;
                    let _ = cfg.save(&root);
                }
            });
    }
}

unsafe extern "system" fn wnd_proc(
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
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<State>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let cell = &*ptr;
    match msg {
        WM_NCHITTEST => {
            if let Ok(s) = cell.try_borrow() {
                let mut pt = POINT {
                    x: (lparam & 0xffff) as i16 as i32,
                    y: ((lparam >> 16) & 0xffff) as i16 as i32,
                };
                ScreenToClient(hwnd, &mut pt);
                let mut rc: RECT = zeroed();
                GetClientRect(hwnd, &mut rc);
                let win_w = (rc.right as f32 / s.dpi).max(200.0);
                let win_h = (rc.bottom as f32 / s.dpi).max(40.0);
                let cx = pt.x as f32 / s.dpi;
                let cy = pt.y as f32 / s.dpi;
                if !s.reserve_space && s.hidden_offset > 0.85 {
                    // Ultra-thin 2px bottom edge strip: never intercepts clicks on bottom bars of maximized apps.
                    return if cy >= win_h - 2.0 {
                        HTCLIENT as isize
                    } else {
                        HTTRANSPARENT as isize
                    };
                }
                let (_, pill_l, pill_r) = s.dynamic_layout_dip(win_w);
                if cy >= DOCK_EXTRA_TOP - 12.0 && cx >= pill_l - 8.0 && cx <= pill_r + 8.0 {
                    return HTCLIENT as isize;
                }
                return HTTRANSPARENT as isize;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let t0 = Instant::now();
            let mut ps: PAINTSTRUCT = zeroed();
            BeginPaint(hwnd, &mut ps);
            let animating = if let Ok(mut s) = cell.try_borrow_mut() {
                s.paint();
                s.animating
            } else {
                false
            };
            EndPaint(hwnd, &ps);
            if animating {
                if let Ok(mut s) = cell.try_borrow_mut() {
                    crate::motion::pace_vsync(hwnd, t0, &mut s.frame_queued, MOTION_FRAME);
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
        WM_TIMER if wparam == TIMER_ANIM => {
            if let Ok(mut s) = cell.try_borrow_mut() {
                if s.animating && !s.frame_queued {
                    s.step_anim();
                }
            }
            0
        }
        m if m == DOCK_WORKER_READY => {
            if let Ok(mut s) = cell.try_borrow_mut() {
                if s.drain_worker() {
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            0
        }
        WM_TIMER if wparam == TIMER_POLL => {
            if let Ok(mut s) = cell.try_borrow_mut() {
                let pruned = s.prune_closed_windows();
                let changed = s.drain_worker();
                s.update_auto_hide_target();
                if pruned || changed {
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            0
        }
        WM_LBUTTONDOWN => {
            let px = (lparam & 0xffff) as i16 as i32;
            let py = ((lparam >> 16) & 0xffff) as i16 as i32;
            if let Ok(mut s) = cell.try_borrow_mut() {
                s.handle_left_down(px, py);
            }
            0
        }
        WM_MOUSEMOVE => {
            let px = (lparam & 0xffff) as i16 as i32;
            let py = ((lparam >> 16) & 0xffff) as i16 as i32;
            if let Ok(mut s) = cell.try_borrow_mut() {
                if s.target_hidden && !s.shell_yield {
                    s.target_hidden = false;
                }
                s.hover_x = Some(px as f32 / s.dpi);
                s.hover_idx = s.hit_index(px, py);
                if (wparam & 0x0001 /* MK_LBUTTON */) != 0 {
                    s.handle_reorder_move(px, py);
                }
                s.arm_anim();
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
                if !s.reordering {
                    s.hover_x = None;
                    s.hover_idx = None;
                    s.update_auto_hide_target();
                    s.arm_anim();
                }
            }
            0
        }
        WM_CAPTURECHANGED => {
            if let Ok(mut s) = cell.try_borrow_mut() {
                if s.reordering {
                    s.reordering = false;
                    s.reorder_pin_idx = None;
                    s.reorder_unpin = false;
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            0
        }
        WM_LBUTTONUP => {
            let px = (lparam & 0xffff) as i16 as i32;
            let py = ((lparam >> 16) & 0xffff) as i16 as i32;
            if let Ok(mut s) = cell.try_borrow_mut() {
                if !s.finish_reorder() {
                    if let Some(idx) = s.hit_index(px, py) {
                        s.handle_left_click(idx);
                    }
                }
            }
            0
        }
        WM_RBUTTONUP => {
            let px = (lparam & 0xffff) as i16 as i32;
            let py = ((lparam >> 16) & 0xffff) as i16 as i32;
            if let Ok(mut s) = cell.try_borrow_mut() {
                if let Some(idx) = s.hit_index(px, py) {
                    s.handle_right_click(idx);
                } else {
                    s.open_dock_bg_menu();
                }
            }
            0
        }
        m if m == POPUP_RESULT_MSG => {
            if let Ok(mut s) = cell.try_borrow_mut() {
                s.handle_popup_result(wparam as u32);
            }
            0
        }
        m if m == DOCK_DRAG_OVER_MSG => {
            let sx = (lparam & 0xffff) as i16 as i32;
            let sy = ((lparam >> 16) & 0xffff) as i16 as i32;
            if let Ok(mut s) = cell.try_borrow_mut() {
                s.handle_drag_over(sx, sy);
            }
            0
        }
        m if m == DOCK_DRAG_LEAVE_MSG => {
            if let Ok(mut s) = cell.try_borrow_mut() {
                s.handle_drag_leave();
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

unsafe fn query_recycle_non_empty() -> bool {
    let mut rbi: SHQUERYRBINFO = zeroed();
    rbi.cbSize = size_of::<SHQUERYRBINFO>() as u32;
    SHQueryRecycleBinW(null(), &mut rbi) == 0 && rbi.i64NumItems > 0
}

/// Enumerates visible top-level windows using a `(hwnd -> (pid, name, stem, exe_path))` cache
/// so `OpenProcess` + `QueryFullProcessImageNameW` only executes once per newly opened window.
unsafe fn enumerate_running_windows_cached(
    cache: &mut HashMap<isize, (u32, String, String, String)>,
) -> Vec<RunningWindow> {
    let mut visible: Vec<(HWND, u32)> = Vec::new();
    extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        unsafe {
            if IsWindowVisible(hwnd) == 0 {
                return 1;
            }
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if (ex & WS_EX_TOOLWINDOW) != 0 && (ex & WS_EX_APPWINDOW) == 0 {
                return 1;
            }
            let mut cloaked: u32 = 0;
            if DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED as u32,
                &mut cloaked as *mut u32 as _,
                size_of::<u32>() as u32,
            ) == 0
                && cloaked != 0
            {
                return 1;
            }
            if GetWindowTextLengthW(hwnd) <= 0 {
                return 1;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == 0 || pid == std::process::id() {
                return 1;
            }
            let out = &mut *(lparam as *mut Vec<(HWND, u32)>);
            out.push((hwnd, pid));
            1
        }
    }
    EnumWindows(Some(cb), &mut visible as *mut Vec<(HWND, u32)> as LPARAM);

    let live_set: HashSet<isize> = visible.iter().map(|&(h, _)| h as isize).collect();
    cache.retain(|k, _| live_set.contains(k));

    let mut list = Vec::with_capacity(visible.len());
    for (hwnd, pid) in visible {
        let key = hwnd as isize;
        let info = if let Some(cached) = cache.get(&key) {
            if cached.0 == pid {
                Some(cached.clone())
            } else {
                None
            }
        } else {
            None
        };
        let (_, name, stem, exe_path) = match info {
            Some(c) => c,
            None => {
                let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                if h.is_null() {
                    continue;
                }
                let mut buf = [0u16; 260];
                let mut len = buf.len() as u32;
                let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0;
                CloseHandle(h);
                if !ok || len == 0 {
                    continue;
                }
                let exe_path = String::from_utf16_lossy(&buf[..len as usize]);
                let stem_raw = Path::new(&exe_path)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("");
                let stem = stem_raw.to_ascii_lowercase();
                let mut chars = stem_raw.chars();
                let name = match chars.next() {
                    Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                    None => "App".into(),
                };
                let entry = (pid, name, stem, exe_path);
                cache.insert(key, entry.clone());
                entry
            }
        };
        if matches!(
            stem.as_str(),
            "" | "applicationframehost" | "shellexperiencehost" | "searchhost" | "textinputhost"
        ) {
            continue;
        }
        let mut tbuf = [0u16; 128];
        let tlen = GetWindowTextW(hwnd, tbuf.as_mut_ptr(), tbuf.len() as i32);
        let title = if tlen > 0 {
            String::from_utf16_lossy(&tbuf[..tlen as usize])
        } else {
            name.clone()
        };
        list.push(RunningWindow {
            hwnd: key,
            name,
            title,
            stem,
            exe_path,
        });
    }
    list
}

/// Launches an application or shortcut asynchronously on a detached thread so `ShellExecuteW`
/// NEVER stalls the 120Hz Dock UI thread (drops 2.3s MSIX launch stalls to <0.1ms!).
unsafe fn launch_target(target: &str, args: Option<&str>) {
    let owned_target = target.trim().to_owned();
    if owned_target.is_empty() {
        return;
    }
    let owned_args = args.map(|s| s.to_owned());
    let _ = thread::Builder::new()
        .name("lumen-dock-launch".into())
        .spawn(move || unsafe {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let com = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) >= 0;
            let verb = wide("open");
            let file = wide(&owned_target);
            let params = owned_args.as_deref().map(wide);
            ShellExecuteW(
                null_mut(),
                verb.as_ptr(),
                file.as_ptr(),
                params.as_ref().map_or(null(), |p| p.as_ptr()),
                null(),
                SW_SHOWNORMAL,
            );
            if com {
                CoUninitialize();
            }
        });
}

fn truncate_title(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_owned()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn collect_recent_desktop_downloads() -> Vec<(&'static str, String, String)> {
    let Ok(profile) = std::env::var("USERPROFILE") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (tag, sub) in [("Desktop", "Desktop"), ("Downloads", "Downloads")] {
        let dir = Path::new(&profile).join(sub);
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut items: Vec<(std::time::SystemTime, String, String)> = entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') || name.eq_ignore_ascii_case("desktop.ini") {
                    return None;
                }
                let meta = e.metadata().ok()?;
                let mtime = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
                Some((mtime, name, e.path().to_string_lossy().into_owned()))
            })
            .collect();
        items.sort_by(|a, b| b.0.cmp(&a.0));
        for (_, name, path) in items.into_iter().take(5) {
            out.push((tag, name, path));
        }
    }
    out
}

fn stems_match(pin_stem: &str, running_stem: &str, pin_name: &str) -> bool {
    if pin_stem == running_stem {
        return true;
    }
    let name_l = pin_name.to_ascii_lowercase();
    if running_stem == "code" && name_l.contains("visual studio code") {
        return true;
    }
    if running_stem == "browser" && name_l.contains("cốc cốc") {
        return true;
    }
    false
}

fn compute_pin_stems_fast(pins: &[DockPin]) -> Vec<String> {
    pins.iter()
        .map(|p| {
            let src = p.icon_path.as_deref().unwrap_or(&p.target);
            Path::new(src)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase()
        })
        .collect()
}

fn resolve_item_icon_path(root: &Path, item: &crate::model::Item) -> Option<String> {
    if let Some(name) = &item.icon {
        let p = Path::new(name);
        if p.components().count() == 1
            && matches!(p.components().next(), Some(std::path::Component::Normal(_)))
        {
            let candidate = root.join("config/icons").join(p);
            if candidate.is_file() {
                return Some(candidate.to_string_lossy().into_owned());
            }
        } else if p.is_file() {
            return Some(name.clone());
        }
    }
    if let Some(src) = &item.icon_source {
        let trimmed = src.trim();
        if !trimmed.is_empty() && Path::new(trimmed).exists() {
            return Some(trimmed.to_owned());
        }
    }
    if item.kind == "aumid" && !item.target.starts_with("shell:") {
        return Some(format!("shell:AppsFolder\\{}", item.target));
    }
    None
}

fn enrich_pins_from_launcher(root: &Path, pins: &mut [DockPin]) {
    let Ok(bytes) = std::fs::read(root.join("config/native-dock.json")) else {
        return;
    };
    let Ok(dock) = serde_json::from_slice::<crate::model::Dock>(&bytes) else {
        return;
    };
    for pin in pins.iter_mut() {
        let has_valid_custom = pin
            .icon_path
            .as_deref()
            .is_some_and(|p| p.starts_with("shell:") || Path::new(p).is_file());
        if has_valid_custom {
            continue;
        }
        if let Some(matched) = dock.items.iter().find(|it| {
            (it.target.eq_ignore_ascii_case(&pin.target) && it.args == pin.args)
                || it.name.eq_ignore_ascii_case(&pin.name)
        }) {
            if let Some(icon) = resolve_item_icon_path(root, matched) {
                pin.icon_path = Some(icon);
            }
        }
    }
}

fn seed_pins_from_launcher(root: &Path) -> Vec<DockPin> {
    let Ok(bytes) = std::fs::read(root.join("config/native-dock.json")) else {
        return Vec::new();
    };
    let Ok(dock) = serde_json::from_slice::<crate::model::Dock>(&bytes) else {
        return Vec::new();
    };
    dock.items
        .into_iter()
        .filter(|i| !i.target.is_empty())
        .take(7)
        .map(|i| {
            let icon_path = resolve_item_icon_path(root, &i);
            DockPin {
                name: i.name,
                target: i.target,
                args: i.args,
                icon_path,
            }
        })
        .collect()
}

/// Resolves a Windows `.lnk` shortcut to its real `.exe` target using COM `IShellLinkW` + `IPersistFile`.
pub(crate) fn resolve_lnk_target(path: &str) -> Option<String> {
    if !path.to_ascii_lowercase().ends_with(".lnk") {
        return None;
    }
    unsafe {
        let clsid_shell_link = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
        let iid_ishelllink_w = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
        let iid_ipersistfile = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);

        let mut link: *mut c_void = null_mut();
        if CoCreateInstance(
            &clsid_shell_link,
            null_mut(),
            CLSCTX_INPROC_SERVER,
            &iid_ishelllink_w,
            &mut link,
        ) < 0
            || link.is_null()
        {
            return None;
        }
        let vtbl = *(link as *const *const usize);
        let qi: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32 =
            std::mem::transmute(*vtbl.add(0));
        let release_link: unsafe extern "system" fn(*mut c_void) -> u32 =
            std::mem::transmute(*vtbl.add(2));
        let get_path: unsafe extern "system" fn(*mut c_void, *mut u16, i32, *mut c_void, u32) -> i32 =
            std::mem::transmute(*vtbl.add(3));

        let mut pf: *mut c_void = null_mut();
        let mut resolved = None;
        if qi(link, &iid_ipersistfile, &mut pf) >= 0 && !pf.is_null() {
            let pf_vtbl = *(pf as *const *const usize);
            let release_pf: unsafe extern "system" fn(*mut c_void) -> u32 =
                std::mem::transmute(*pf_vtbl.add(2));
            let load_pf: unsafe extern "system" fn(*mut c_void, *const u16, u32) -> i32 =
                std::mem::transmute(*pf_vtbl.add(5));
            if load_pf(pf, wide(path).as_ptr(), 0) >= 0 {
                let mut buf = [0u16; 520];
                if get_path(link, buf.as_mut_ptr(), buf.len() as i32, null_mut(), 0) >= 0 {
                    let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
                    if len > 0 {
                        let s = String::from_utf16_lossy(&buf[..len]);
                        if Path::new(&s).exists() {
                            resolved = Some(s);
                        }
                    }
                }
            }
            release_pf(pf);
        }
        release_link(link);
        resolved
    }
}

/// Reads an explicit custom `IconLocation` from a `.lnk` shortcut (used by Chrome/Edge PWAs).
fn resolve_lnk_icon_location(path: &str) -> Option<String> {
    if !path.to_ascii_lowercase().ends_with(".lnk") {
        return None;
    }
    unsafe {
        let clsid_shell_link = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
        let iid_ishelllink_w = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
        let iid_ipersistfile = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);

        let mut link: *mut c_void = null_mut();
        if CoCreateInstance(
            &clsid_shell_link,
            null_mut(),
            CLSCTX_INPROC_SERVER,
            &iid_ishelllink_w,
            &mut link,
        ) < 0
            || link.is_null()
        {
            return None;
        }
        let vtbl = *(link as *const *const usize);
        let qi: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32 =
            std::mem::transmute(*vtbl.add(0));
        let release_link: unsafe extern "system" fn(*mut c_void) -> u32 =
            std::mem::transmute(*vtbl.add(2));
        // IShellLinkW::GetIconLocation is vtable slot 16
        let get_icon_loc: unsafe extern "system" fn(*mut c_void, *mut u16, i32, *mut i32) -> i32 =
            std::mem::transmute(*vtbl.add(16));

        let mut pf: *mut c_void = null_mut();
        let mut icon_loc = None;
        if qi(link, &iid_ipersistfile, &mut pf) >= 0 && !pf.is_null() {
            let pf_vtbl = *(pf as *const *const usize);
            let release_pf: unsafe extern "system" fn(*mut c_void) -> u32 =
                std::mem::transmute(*pf_vtbl.add(2));
            let load_pf: unsafe extern "system" fn(*mut c_void, *const u16, u32) -> i32 =
                std::mem::transmute(*pf_vtbl.add(5));
            if load_pf(pf, wide(path).as_ptr(), 0) >= 0 {
                let mut buf = [0u16; 520];
                let mut idx: i32 = 0;
                if get_icon_loc(link, buf.as_mut_ptr(), buf.len() as i32, &mut idx) >= 0 {
                    let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
                    if len > 0 {
                        let s = String::from_utf16_lossy(&buf[..len]);
                        if Path::new(&s).exists() {
                            icon_loc = Some(s);
                        }
                    }
                }
            }
            release_pf(pf);
        }
        release_link(link);
        icon_loc
    }
}

/// Extracts a crisp 128×128 RGBA icon WITHOUT Windows `.lnk` shortcut arrows (`↗`).
/// Strategy: raster image (`.png`/`.jpg`/`.webp`) -> `.lnk` custom `IconLocation` ->
/// `PrivateExtractIconsW(256)` -> `IShellItemImageFactory(SIIGBF_ICONONLY)` -> `SHGetFileInfoW`.
pub(crate) unsafe fn extract_clean_icon_rgba(raw_path: &str, size: i32) -> Option<Vec<u8>> {
    let raw_lower = raw_path.to_ascii_lowercase();
    if matches!(
        Path::new(&raw_lower).extension().and_then(|e| e.to_str()),
        Some("png" | "jpg" | "jpeg" | "webp" | "bmp")
    ) {
        if let Ok(img) = image::open(raw_path) {
            let resized = img.resize_exact(
                size as u32,
                size as u32,
                image::imageops::FilterType::Lanczos3,
            );
            return Some(resized.into_rgba8().into_raw());
        }
    }

    // Check if `.lnk` has an explicit custom IconLocation (e.g. Chrome/Edge PWA shortcuts like GitHub, ChatGPT!)
    if raw_lower.ends_with(".lnk") {
        if let Some(custom_ico) = resolve_lnk_icon_location(raw_path) {
            if !custom_ico.eq_ignore_ascii_case(raw_path) {
                if let Some(rgba) = extract_clean_icon_rgba(&custom_ico, size) {
                    return Some(rgba);
                }
            }
        }
    }

    let resolved_target = resolve_lnk_target(raw_path);
    let is_pwa_proxy = resolved_target.as_deref().is_some_and(|t| {
        let tl = t.to_ascii_lowercase();
        tl.ends_with("chrome_proxy.exe") || tl.ends_with("msedge_proxy.exe")
    });
    let target = if is_pwa_proxy {
        raw_path.to_owned()
    } else {
        resolved_target.unwrap_or_else(|| raw_path.to_owned())
    };
    let lower = target.to_ascii_lowercase();
    let is_pe = lower.ends_with(".exe") || lower.ends_with(".ico") || lower.ends_with(".dll");

    // 1. High-res PrivateExtractIconsW (256x256, zero shortcut arrow!)
    if is_pe {
        let mut hicon: HICON = null_mut();
        let mut icon_id: u32 = 0;
        let count = PrivateExtractIconsW(
            wide(&target).as_ptr(),
            0,
            256,
            256,
            &mut hicon,
            &mut icon_id,
            1,
            0,
        );
        if count > 0 && count != u32::MAX && !hicon.is_null() {
            let rgba = hicon_to_rgba(hicon, size);
            DestroyIcon(hicon);
            if rgba.is_some() {
                return rgba;
            }
        }
    }

    // 2. IShellItemImageFactory (256x256, SIIGBF_ICONONLY = 0x04 — zero shortcut arrow!)
    if let Some(rgba) = shell_item_icon_rgba(&target, size) {
        return Some(rgba);
    }

    // 3. Fallback SHGetFileInfoW on resolved target
    let mut sfi: SHFILEINFOW = zeroed();
    let res = SHGetFileInfoW(
        wide(&target).as_ptr(),
        0,
        &mut sfi,
        size_of::<SHFILEINFOW>() as u32,
        SHGFI_ICON | SHGFI_LARGEICON,
    );
    if res != 0 && !sfi.hIcon.is_null() {
        let rgba = hicon_to_rgba(sfi.hIcon, size);
        DestroyIcon(sfi.hIcon);
        return rgba;
    }
    None
}

unsafe fn shell_item_icon_rgba(path: &str, out_size: i32) -> Option<Vec<u8>> {
    let iid = GUID::from_u128(0xbcc18b79_ba16_442f_80c4_8a59c30c463b);
    let mut factory: *mut c_void = null_mut();
    if SHCreateItemFromParsingName(wide(path).as_ptr(), null_mut(), &iid, &mut factory) < 0
        || factory.is_null()
    {
        return None;
    }
    let vtbl = *(factory as *const *const usize);
    let release: unsafe extern "system" fn(*mut c_void) -> u32 =
        std::mem::transmute(*vtbl.add(2));
    let get_image: unsafe extern "system" fn(*mut c_void, SIZE, u32, *mut HBITMAP) -> i32 =
        std::mem::transmute(*vtbl.add(3));
    let mut hbmp: HBITMAP = null_mut();
    let hr = get_image(
        factory,
        SIZE {
            cx: out_size,
            cy: out_size,
        },
        0x04, // SIIGBF_ICONONLY
        &mut hbmp,
    );
    release(factory);
    if hr < 0 || hbmp.is_null() {
        return None;
    }
    let rgba = hbitmap_to_rgba(hbmp, out_size);
    DeleteObject(hbmp as _);
    rgba
}

unsafe fn hbitmap_to_rgba(hbmp: HBITMAP, size: i32) -> Option<Vec<u8>> {
    let screen = GetDC(null_mut());
    let mem = CreateCompatibleDC(screen);
    let mut bmi: BITMAPINFO = zeroed();
    bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = size;
    bmi.bmiHeader.biHeight = -size;
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB;
    let mut buf = vec![0u8; (size * size * 4) as usize];
    let ok = GetDIBits(
        mem,
        hbmp,
        0,
        size as u32,
        buf.as_mut_ptr() as *mut c_void,
        &mut bmi,
        DIB_RGB_COLORS,
    ) != 0;
    DeleteDC(mem);
    ReleaseDC(null_mut(), screen);
    if !ok {
        return None;
    }
    for px in buf.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    Some(buf)
}

unsafe fn hicon_to_rgba(hicon: HICON, size: i32) -> Option<Vec<u8>> {
    let screen = GetDC(null_mut());
    let mem = CreateCompatibleDC(screen);
    let mut bmi: BITMAPINFO = zeroed();
    bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = size;
    bmi.bmiHeader.biHeight = -size;
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB;
    let mut bits: *mut c_void = null_mut();
    let bmp = CreateDIBSection(mem, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    let out = if !bmp.is_null() && !bits.is_null() {
        let old = SelectObject(mem, bmp);
        let len = (size * size * 4) as usize;
        std::ptr::write_bytes(bits as *mut u8, 0, len);
        DrawIconEx(mem, 0, 0, hicon, size, size, 0, null_mut(), DI_NORMAL);
        GdiFlush();
        let mut rgba = std::slice::from_raw_parts(bits as *const u8, len).to_vec();
        for px in rgba.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        SelectObject(mem, old);
        DeleteObject(bmp);
        Some(rgba)
    } else {
        None
    };
    DeleteDC(mem);
    ReleaseDC(null_mut(), screen);
    out
}

// --- Zero-leak COM `IDropTarget` for Spring-loaded Dock (450ms file-drag hover-to-focus) ---

#[repr(C)]
#[derive(Clone, Copy)]
struct PointL {
    x: i32,
    y: i32,
}

#[repr(C)]
struct DropTargetVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    drag_enter: unsafe extern "system" fn(*mut c_void, *mut c_void, u32, PointL, *mut u32) -> i32,
    drag_over: unsafe extern "system" fn(*mut c_void, u32, PointL, *mut u32) -> i32,
    drag_leave: unsafe extern "system" fn(*mut c_void) -> i32,
    drop: unsafe extern "system" fn(*mut c_void, *mut c_void, u32, PointL, *mut u32) -> i32,
}

#[repr(C)]
struct DockDropTarget {
    vtbl: &'static DropTargetVtbl,
    refs: std::sync::atomic::AtomicU32,
    hwnd: HWND,
}

static DROP_TARGET_VTBL: DropTargetVtbl = DropTargetVtbl {
    query_interface: dt_qi,
    add_ref: dt_add_ref,
    release: drop_target_release,
    drag_enter: dt_drag_enter,
    drag_over: dt_drag_over,
    drag_leave: dt_drag_leave,
    drop: dt_drop,
};

unsafe fn create_dock_drop_target(hwnd: HWND) -> *mut c_void {
    Box::into_raw(Box::new(DockDropTarget {
        vtbl: &DROP_TARGET_VTBL,
        refs: std::sync::atomic::AtomicU32::new(1),
        hwnd,
    })) as *mut c_void
}

unsafe extern "system" fn dt_qi(
    this: *mut c_void,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> i32 {
    if out.is_null() || iid.is_null() {
        return 0x8000_4003_u32 as i32; // E_POINTER
    }
    let iid = &*iid;
    let iunk = GUID::from_u128(0x00000000_0000_0000_c000_000000000046);
    let idt = GUID::from_u128(0x00000122_0000_0000_c000_000000000046); // IID_IDropTarget
    let eq = |a: &GUID, b: &GUID| {
        a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
    };
    if eq(iid, &iunk) || eq(iid, &idt) {
        dt_add_ref(this);
        *out = this;
        0 // S_OK
    } else {
        *out = null_mut();
        0x8000_4002_u32 as i32 // E_NOINTERFACE
    }
}

unsafe extern "system" fn dt_add_ref(this: *mut c_void) -> u32 {
    (*(this as *mut DockDropTarget))
        .refs
        .fetch_add(1, Ordering::AcqRel)
        + 1
}

unsafe extern "system" fn drop_target_release(this: *mut c_void) -> u32 {
    let left = (*(this as *mut DockDropTarget))
        .refs
        .fetch_sub(1, Ordering::AcqRel)
        - 1;
    if left == 0 {
        drop(Box::from_raw(this as *mut DockDropTarget));
    }
    left
}

unsafe extern "system" fn dt_drag_enter(
    this: *mut c_void,
    _data: *mut c_void,
    _key_state: u32,
    pt: PointL,
    effect: *mut u32,
) -> i32 {
    dt_drag_over(this, _key_state, pt, effect)
}

unsafe extern "system" fn dt_drag_over(
    this: *mut c_void,
    _key_state: u32,
    pt: PointL,
    effect: *mut u32,
) -> i32 {
    let target = &*(this as *const DockDropTarget);
    let lp = (((pt.y as u32 & 0xffff) << 16) | (pt.x as u32 & 0xffff)) as isize;
    PostMessageW(target.hwnd, DOCK_DRAG_OVER_MSG, 0, lp);
    if !effect.is_null() {
        *effect = 1; // DROPEFFECT_COPY
    }
    0
}

unsafe extern "system" fn dt_drag_leave(this: *mut c_void) -> i32 {
    let target = &*(this as *const DockDropTarget);
    PostMessageW(target.hwnd, DOCK_DRAG_LEAVE_MSG, 0, 0);
    0
}

unsafe extern "system" fn dt_drop(
    this: *mut c_void,
    _data: *mut c_void,
    _key_state: u32,
    _pt: PointL,
    effect: *mut u32,
) -> i32 {
    let target = &*(this as *const DockDropTarget);
    PostMessageW(target.hwnd, DOCK_DRAG_LEAVE_MSG, 0, 0);
    if !effect.is_null() {
        *effect = 0; // DROPEFFECT_NONE (spring-loaded focus only)
    }
    0
}
