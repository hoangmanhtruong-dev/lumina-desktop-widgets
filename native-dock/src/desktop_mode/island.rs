//! Dynamic Island Pro v3 for Lumina Desktop Mode (Pro).
//! - Compact pill with Hover Peek, Live Activities (Media, Timer/Stopwatch, File Shelf badge),
//!   and auto-dismissing Live System HUDs (Volume bar, AC Power, Timer Done).
//! - Smooth 120Hz VSync spring expansion to a 4-Tab Workspace (`384 × 178` DIPs):
//!   1. Media Studio (album art + adaptive accent + interactive seek bar + inline volume)
//!   2. File Shelf (`DragAcceptFiles` / `WM_DROPFILES`, open, `CF_HDROP` clipboard copy, clear)
//!   3. Focus Hub (Pomodoro 5/15/25/45m + Stopwatch + SVG progress ring + 1-line Goal Pin)
//!   4. Quick Hub (Today's events from `config/native-calendar.json` + Volume slider & Mute)
//! - Zero idle CPU: dirty-only repaints + click-outside auto-collapse (`WM_ACTIVATE`).
use super::{
    config::Config,
    icons,
    menubar::open_uri,
    rgb,
    taskbar::primary_monitor_rect,
    DesktopAction,
};
use crate::{
    compositor::Buffer,
    controls::live_audio::{Endpoint as AudioEndpoint, Live as LiveAudio, VOLUME_CHANGED},
    model::wide,
    motion::{pace_vsync, FrameClock},
    music::smtc::{SmtcClient, SmtcCommand, SmtcState},
    render::{self, Canvas, Image},
};
use std::{
    cell::RefCell,
    mem::{size_of, zeroed},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicIsize, Ordering},
        mpsc::{self, Sender},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{
        Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED},
        DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
        LibraryLoader::GetModuleHandleW,
        Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE, GMEM_ZEROINIT},
        Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
        SystemInformation::GetLocalTime,
    },
    UI::{
        HiDpi::GetDpiForWindow,
        Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT},
        Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP},
        WindowsAndMessaging::*,
    },
};

const COMPACT_IDLE_W: f32 = 152.0;
const COMPACT_IDLE_H: f32 = 22.0;
const COMPACT_ACTIVE_W: f32 = 228.0;
const COMPACT_ACTIVE_H: f32 = 25.0;
const EXPANDED_W: f32 = 384.0;
const EXPANDED_H: f32 = 178.0;

const TIMER_POLL: usize = 1;
const TIMER_ANIM: usize = 2;
const TIMER_EQ: usize = 3;
const MOTION_FRAME: u32 = WM_APP + 245;
pub const ACTION_MSG: u32 = WM_APP + 253;
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
const VK_ESCAPE_KEY: usize = 0x1B;

struct Spring {
    value: f32,
    velocity: f32,
    target: f32,
    stiffness: f32,
    damping: f32,
}

impl Spring {
    fn new(initial: f32, stiffness: f32, damping: f32) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
            stiffness,
            damping,
        }
    }
    fn set_target(&mut self, t: f32) {
        self.target = t;
    }
    fn value(&self) -> f32 {
        self.value
    }
    fn step(&mut self, dt: f32) {
        let dt = dt.clamp(0.001, 0.033);
        let force = (self.target - self.value) * self.stiffness;
        let damp = self.velocity * self.damping;
        self.velocity += (force - damp) * dt;
        self.value += self.velocity * dt;
    }
    fn settled(&self) -> bool {
        (self.target - self.value).abs() < 0.002 && self.velocity.abs() < 0.01
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Media,
    Shelf,
    Focus,
    Quick,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FocusMode {
    Pomodoro,
    Stopwatch,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    TabMedia,
    TabShelf,
    TabFocus,
    TabQuick,
    Collapse,
    Prev,
    PlayPause,
    Next,
    SeekBar,
    VolumeBar,
    MuteToggle,
    ShelfItem(usize),
    ShelfCopyAll,
    ShelfClear,
    FocusModeToggle,
    Preset5,
    Preset15,
    Preset25,
    Preset45,
    FocusStartPause,
    FocusReset,
    FocusEditGoal,
    ExitToWindows,
}

enum AudioCmd {
    SetVolume(f32),
    SetMute(bool),
    Rebind,
    Quit,
}

struct AudioWatcher {
    live: Arc<LiveAudio>,
    target: Arc<AtomicIsize>,
    tx: Sender<AudioCmd>,
}

impl AudioWatcher {
    fn start(hwnd: HWND) -> Self {
        let live = Arc::new(LiveAudio::default());
        let target = Arc::new(AtomicIsize::new(hwnd as isize));
        let (tx, rx) = mpsc::channel::<AudioCmd>();
        let live_bg = live.clone();
        let target_bg = target.clone();
        let wake_tx = tx.clone();
        let _ = thread::Builder::new()
            .name("lumen-island-audio".into())
            .spawn(move || unsafe {
                let com_ok = CoInitializeEx(null(), COINIT_MULTITHREADED as u32) >= 0;
                let mut endpoint = AudioEndpoint::new(
                    live_bg,
                    target_bg,
                    Box::new(move || {
                        let _ = wake_tx.send(AudioCmd::Rebind);
                    }),
                )
                .ok();
                while let Ok(cmd) = rx.recv() {
                    match cmd {
                        AudioCmd::SetVolume(v) => {
                            if let Some(ep) = &mut endpoint {
                                let _ = ep.set_volume((v * 100.0).clamp(0.0, 100.0));
                            }
                        }
                        AudioCmd::SetMute(m) => {
                            if let Some(ep) = &mut endpoint {
                                let _ = ep.set_mute(m);
                            }
                        }
                        AudioCmd::Rebind => {
                            if let Some(ep) = &mut endpoint {
                                let _ = ep.bind();
                            }
                        }
                        AudioCmd::Quit => break,
                    }
                }
                drop(endpoint);
                if com_ok {
                    CoUninitialize();
                }
            });
        Self { live, target, tx }
    }

    fn set_volume(&self, frac: f32) {
        let _ = self.tx.send(AudioCmd::SetVolume(frac));
    }

    fn set_mute(&self, muted: bool) {
        let _ = self.tx.send(AudioCmd::SetMute(muted));
    }
}

impl Drop for AudioWatcher {
    fn drop(&mut self) {
        self.target.store(0, Ordering::Release);
        let _ = self.tx.send(AudioCmd::Quit);
    }
}

#[derive(Clone, Debug)]
enum HudKind {
    Text(String),
    Volume(f32, bool),
    Notification { app: String, title: String, body: String },
}

pub struct DynamicIsland {
    state: Box<RefCell<State>>,
    hwnd: HWND,
}

struct State {
    hwnd: HWND,
    owner: HWND,
    root: PathBuf,
    dpi: f32,
    visible: bool,
    menu_bar_visible: bool,
    dodged: bool,
    expanded: bool,
    hover_pill: bool,
    tab: Tab,
    expand_spring: Spring,
    peek_spring: Spring,
    frame_clock: Option<FrameClock>,
    last_frame: Instant,
    frame_queued: bool,
    animating: bool,
    frame: Option<Buffer>,
    // Media (SMTC)
    smtc: Option<SmtcClient>,
    media: SmtcState,
    art_path: Option<String>,
    art_img: Option<Image>,
    art_accent: u32,
    eq_phase: u32,
    // File Shelf
    shelf_files: Vec<String>,
    // Focus Hub (Pomodoro + Stopwatch + Goal)
    focus_mode: FocusMode,
    timer_total_secs: u32,
    timer_left_secs: u32,
    stopwatch_secs: u32,
    focus_running: bool,
    focus_note: String,
    last_sec_tick: Instant,
    // Quick Hub (Calendar + Event-driven Master Volume)
    today_events: Vec<String>,
    last_cal_poll: Instant,
    audio: Option<AudioWatcher>,
    vol_level: f32,
    vol_muted: bool,
    vol_known: bool,
    last_ac_line: Option<u8>,
    // Live HUD
    hud: Option<HudKind>,
    hud_until: Option<Instant>,
    last_clock_str: String,
    // Hit testing & host actions
    hits: Vec<(Hit, [f32; 4])>,
    hover: Option<Hit>,
    pending_actions: Vec<DesktopAction>,
}

impl DynamicIsland {
    pub unsafe fn create(owner: HWND, root: &Path) -> Result<Self, String> {
        let class = wide("LumenDesktopModeIsland");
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

        let cfg = Config::load(root).unwrap_or_default();
        let (mon, dpi) = primary_monitor_rect();
        let w = (COMPACT_IDLE_W * dpi).round() as i32;
        let h = (COMPACT_IDLE_H * dpi).round() as i32;
        let x = mon.left + ((mon.right - mon.left) - w) / 2;
        let y = mon.top + (3.0 * dpi).round() as i32;

        let mut state = Box::new(RefCell::new(State {
            hwnd: null_mut(),
            owner,
            root: root.to_path_buf(),
            dpi,
            visible: false,
            menu_bar_visible: cfg.menu_bar,
            dodged: false,
            expanded: false,
            hover_pill: false,
            tab: Tab::Media,
            expand_spring: Spring::new(0.0, 270.0, 25.0),
            peek_spring: Spring::new(0.0, 320.0, 26.0),
            frame_clock: None,
            last_frame: Instant::now(),
            frame_queued: false,
            animating: false,
            frame: None,
            smtc: None,
            media: SmtcState::default(),
            art_path: None,
            art_img: None,
            art_accent: rgb(52, 211, 153),
            eq_phase: 0,
            shelf_files: cfg.shelf_files,
            focus_mode: FocusMode::Pomodoro,
            timer_total_secs: 25 * 60,
            timer_left_secs: 25 * 60,
            stopwatch_secs: 0,
            focus_running: false,
            focus_note: cfg.focus_note,
            last_sec_tick: Instant::now(),
            today_events: Vec::new(),
            last_cal_poll: Instant::now() - Duration::from_secs(60),
            audio: None,
            vol_level: 0.5,
            vol_muted: false,
            vol_known: false,
            last_ac_line: None,
            hud: None,
            hud_until: None,
            last_clock_str: String::new(),
            hits: Vec::new(),
            hover: None,
            pending_actions: Vec::new(),
        }));

        let ex = crate::gpu::window_ex_style() | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE;
        let hwnd = CreateWindowExW(
            ex,
            class.as_ptr(),
            wide("Lumina Dynamic Island").as_ptr(),
            WS_POPUP,
            x,
            y,
            w,
            h,
            null_mut(),
            null_mut(),
            instance,
            &mut *state as *mut _ as _,
        );
        if hwnd.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        DragAcceptFiles(hwnd, 1);
        {
            let mut s = state.borrow_mut();
            s.hwnd = hwnd;
            let wd = GetDpiForWindow(hwnd);
            if wd > 0 {
                s.dpi = wd as f32 / 96.0;
            }
            s.today_events = read_today_calendar_events(&s.root);
        }
        Ok(Self { state, hwnd })
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn take_actions(&mut self) -> Vec<DesktopAction> {
        std::mem::take(&mut self.state.borrow_mut().pending_actions)
    }

    pub unsafe fn show(&mut self) {
        let mut s = self.state.borrow_mut();
        if s.visible {
            return;
        }
        s.visible = true;
        if s.smtc.is_none() {
            s.smtc = Some(SmtcClient::start(&s.root));
        }
        if s.audio.is_none() {
            s.audio = Some(AudioWatcher::start(self.hwnd));
        }
        s.sync_window_bounds();
        ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        SetTimer(self.hwnd, TIMER_POLL, 350, None);
        InvalidateRect(self.hwnd, null(), 0);
    }

    pub unsafe fn hide(&mut self) {
        let mut s = self.state.borrow_mut();
        s.visible = false;
        s.expanded = false;
        s.animating = false;
        s.frame_clock = None;
        KillTimer(self.hwnd, TIMER_POLL);
        KillTimer(self.hwnd, TIMER_ANIM);
        KillTimer(self.hwnd, TIMER_EQ);
        s.smtc = None;
        s.audio = None;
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

    pub unsafe fn on_display_change(&mut self) {
        let mut s = self.state.borrow_mut();
        if s.visible {
            s.sync_window_bounds();
            InvalidateRect(self.hwnd, null(), 0);
        }
    }

    pub unsafe fn on_resume(&mut self) {
        let mut s = self.state.borrow_mut();
        if !s.visible {
            return;
        }
        s.hover_pill = false;
        s.hover = None;
        s.peek_spring.set_target(0.0);
        if let Some(a) = &s.audio {
            let _ = a.tx.send(AudioCmd::Rebind);
        }
        s.sync_window_bounds();
        InvalidateRect(self.hwnd, null(), 0);
    }

    pub unsafe fn set_menu_bar_visible(&mut self, menu_bar_visible: bool) {
        let mut s = self.state.borrow_mut();
        s.menu_bar_visible = menu_bar_visible;
        if menu_bar_visible && s.dodged {
            s.set_dodged(false);
        }
    }

    pub unsafe fn show_notification(&mut self, app: String, title: String, body: String) {
        let mut s = self.state.borrow_mut();
        if !s.visible {
            return;
        }
        if s.dodged {
            s.set_dodged(false);
        }
        s.show_hud(HudKind::Notification { app, title, body }, 4500);
    }
}

impl Drop for DynamicIsland {
    fn drop(&mut self) {
        unsafe {
            KillTimer(self.hwnd, TIMER_POLL);
            KillTimer(self.hwnd, TIMER_ANIM);
            KillTimer(self.hwnd, TIMER_EQ);
            DestroyWindow(self.hwnd);
        }
    }
}

impl State {
    fn is_compact_active(&self) -> bool {
        self.hud.is_some() || self.media.playing || self.focus_running || !self.shelf_files.is_empty()
    }

    fn current_size_dip(&self) -> (f32, f32) {
        if self.dodged && !self.expanded {
            return (92.0, 5.0);
        }
        let t = self.expand_spring.value().clamp(0.0, 1.0);
        let peek = self.peek_spring.value().clamp(0.0, 1.0) * (1.0 - t);
        let (cw, ch) = if matches!(self.hud, Some(HudKind::Notification { .. })) {
            (356.0, 68.0)
        } else if self.is_compact_active() {
            (COMPACT_ACTIVE_W + peek * 12.0, COMPACT_ACTIVE_H + peek * 2.0)
        } else {
            (COMPACT_IDLE_W + peek * 14.0, COMPACT_IDLE_H + peek * 2.0)
        };
        let w = cw + (EXPANDED_W - cw) * t;
        let h = ch + (EXPANDED_H - ch) * t;
        (w, h)
    }

    unsafe fn set_dodged(&mut self, dodged: bool) {
        if self.dodged == dodged {
            return;
        }
        self.dodged = dodged;
        let ex = GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32;
        let next = if dodged {
            ex | WS_EX_TRANSPARENT
        } else {
            ex & !WS_EX_TRANSPARENT
        };
        if next != ex {
            SetWindowLongW(self.hwnd, GWL_EXSTYLE, next as i32);
        }
        self.sync_window_bounds();
        InvalidateRect(self.hwnd, null(), 0);
    }

    unsafe fn update_tab_dodge(&mut self) {
        if self.menu_bar_visible || self.expanded || matches!(self.hud, Some(HudKind::Notification { .. })) {
            if self.dodged {
                self.set_dodged(false);
            }
            return;
        }
        let (mon, dpi) = primary_monitor_rect();
        let fg = GetForegroundWindow();
        let mut fg_touches_top = false;
        if !fg.is_null() && fg != self.hwnd {
            let mut cls = [0u16; 64];
            let len = GetClassNameW(fg, cls.as_mut_ptr(), cls.len() as i32) as usize;
            let cname = String::from_utf16_lossy(&cls[..len]);
            if !matches!(
                cname.as_str(),
                "Progman" | "WorkerW" | "Shell_TrayWnd" | "LumenDesktopModeCard" | "LumenDesktopModeMenuBar"
            ) {
                let mut fr: RECT = zeroed();
                if GetWindowRect(fg, &mut fr) != 0 {
                    fg_touches_top = fr.top <= mon.top + (10.0 * dpi).round() as i32
                        && (fr.right - fr.left) > ((mon.right - mon.left) * 2 / 3);
                }
            }
        }
        let mut pt: POINT = zeroed();
        GetCursorPos(&mut pt);
        let center_x = mon.left + (mon.right - mon.left) / 2;
        let in_center_trigger = pt.y <= mon.top + (4.0 * dpi).round() as i32
            && (pt.x - center_x).abs() <= (70.0 * dpi).round() as i32;
        let in_tab_strip = pt.y <= mon.top + (44.0 * dpi).round() as i32;

        if !fg_touches_top || in_center_trigger {
            self.set_dodged(false);
        } else if in_tab_strip {
            self.set_dodged(true);
        }
    }

    unsafe fn sync_window_bounds(&mut self) {
        let (mon, dpi) = primary_monitor_rect();
        self.dpi = dpi;
        let (dw, dh) = self.current_size_dip();
        let w = (dw * dpi).round().max(80.0) as i32;
        let h = (dh * dpi).round().max(20.0) as i32;
        let x = mon.left + ((mon.right - mon.left) - w) / 2;
        let y = mon.top + (3.0 * dpi).round() as i32;
        SetWindowPos(self.hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE);
    }

    unsafe fn arm_anim(&mut self) {
        if !self.animating {
            self.animating = true;
            self.last_frame = Instant::now();
            if self.frame_clock.is_none() {
                self.frame_clock = Some(FrameClock::start());
            }
            SetTimer(self.hwnd, TIMER_ANIM, 10, None);
        }
        InvalidateRect(self.hwnd, null(), 0);
    }

    unsafe fn set_expanded(&mut self, expanded: bool) {
        if self.expanded == expanded {
            return;
        }
        self.expanded = expanded;
        self.expand_spring.set_target(if expanded { 1.0 } else { 0.0 });
        if expanded {
            // Allow focus so clicking anywhere outside fires WM_ACTIVATE(WA_INACTIVE) cleanly!
            let ex = GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32 & !WS_EX_NOACTIVATE;
            SetWindowLongW(self.hwnd, GWL_EXSTYLE, ex as i32);
            SetForegroundWindow(self.hwnd);
        } else {
            let ex = GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32 | WS_EX_NOACTIVATE;
            SetWindowLongW(self.hwnd, GWL_EXSTYLE, ex as i32);
        }
        self.arm_anim();
    }

    unsafe fn show_hud(&mut self, hud: HudKind, ms: u64) {
        self.hud = Some(hud);
        self.hud_until = Some(Instant::now() + Duration::from_millis(ms));
        self.sync_window_bounds();
        InvalidateRect(self.hwnd, null(), 0);
    }

    unsafe fn poll(&mut self) -> bool {
        let mut changed = false;

        // 1. Drain SMTC media updates.
        let mut latest_media = None;
        if let Some(smtc) = &self.smtc {
            while let Ok(next) = smtc.updates.try_recv() {
                latest_media = Some(next);
            }
        }
        if let Some(next) = latest_media {
            let was_playing = self.media.playing;
            self.media = next;
            if self.media.art_file != self.art_path {
                self.art_path = self.media.art_file.clone();
                self.art_img = self
                    .art_path
                    .as_deref()
                    .and_then(|p| Image::load(Path::new(p)));
                self.art_accent = self
                    .art_path
                    .as_deref()
                    .and_then(sample_dominant_accent)
                    .unwrap_or_else(|| rgb(52, 211, 153));
            }
            if self.media.playing != was_playing {
                if self.media.playing && !crate::motion::low_power() {
                    SetTimer(self.hwnd, TIMER_EQ, 50, None);
                } else {
                    KillTimer(self.hwnd, TIMER_EQ);
                }
                self.sync_window_bounds();
            }
            changed = true;
        }

        // 2. Focus Hub tick (Pomodoro / Stopwatch).
        if self.focus_running && self.last_sec_tick.elapsed() >= Duration::from_secs(1) {
            self.last_sec_tick = Instant::now();
            match self.focus_mode {
                FocusMode::Pomodoro => {
                    if self.timer_left_secs > 0 {
                        self.timer_left_secs -= 1;
                        if self.timer_left_secs == 0 {
                            self.focus_running = false;
                            self.show_hud(
                                HudKind::Text(
                                    crate::locale::tr("Focus session complete!", "Hoàn thành phiên tập trung!").into(),
                                ),
                                3200,
                            );
                        }
                        changed = true;
                    }
                }
                FocusMode::Stopwatch => {
                    self.stopwatch_secs = self.stopwatch_secs.saturating_add(1);
                    changed = true;
                }
            }
        }

        // 3. System Volume is now 100% event-driven via `VOLUME_CHANGED` (0% idle CPU!).

        // 4. AC power change HUD.
        let mut ps: SYSTEM_POWER_STATUS = zeroed();
        if GetSystemPowerStatus(&mut ps) != 0 && ps.BatteryFlag != 128 {
            if let Some(prev) = self.last_ac_line {
                if prev != ps.ACLineStatus {
                    let msg = if ps.ACLineStatus == 1 {
                        format!("{} · {}%", crate::locale::tr("Charging", "Đang sạc"), ps.BatteryLifePercent)
                    } else {
                        format!("{} · {}%", crate::locale::tr("On Battery", "Dùng pin"), ps.BatteryLifePercent)
                    };
                    self.hud = Some(HudKind::Text(msg));
                    self.hud_until = Some(Instant::now() + Duration::from_millis(2400));
                    self.sync_window_bounds();
                    changed = true;
                }
            }
            self.last_ac_line = Some(ps.ACLineStatus);
        }

        // 5. Refresh calendar events every 30s when Quick Hub is open.
        if self.expanded && self.tab == Tab::Quick && self.last_cal_poll.elapsed() >= Duration::from_secs(30) {
            self.last_cal_poll = Instant::now();
            self.today_events = read_today_calendar_events(&self.root);
            changed = true;
        }

        // 6. Expire HUD.
        if let Some(until) = self.hud_until {
            if Instant::now() >= until {
                self.hud = None;
                self.hud_until = None;
                self.sync_window_bounds();
                changed = true;
            }
        }

        // 6. Smart tab-bar dodge when Menu Bar is off.
        self.update_tab_dodge();

        // 7. Dirty-only idle clock check (0% CPU when idle!).
        if !self.expanded && !self.media.playing && !self.focus_running && self.hud.is_none() {
            let now_clock = format_island_clock();
            if now_clock != self.last_clock_str {
                self.last_clock_str = now_clock;
                changed = true;
            }
        }

        changed
    }

    unsafe fn step_animation(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32();
        self.last_frame = now;
        self.frame_queued = false;
        self.expand_spring.step(dt);
        self.peek_spring.step(dt);
        self.sync_window_bounds();
        if self.expand_spring.settled() && self.peek_spring.settled() {
            self.animating = false;
            self.frame_clock = None;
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
        let radius = if self.expanded || self.expand_spring.value() > 0.35 {
            24.0
        } else {
            (h * 0.5).min(13.0)
        };

        let Some(mut frame) = self
            .frame
            .take()
            .filter(|b| b.matches_geometry(r.right, r.bottom, self.dpi, radius))
            .or_else(|| Buffer::new(r.right, r.bottom, self.dpi, radius))
        else {
            return;
        };

        let bg_brush = CreateSolidBrush(rgb(8, 10, 14));
        FillRect(frame.dc, &r, bg_brush);
        DeleteObject(bg_brush);

        let _batch = render::AlphaBatch::new(frame.dc, self.dpi);
        frame.background_alpha_for(self.hwnd, 248);

        self.hits.clear();
        let c = Canvas::new(frame.dc, self.dpi);
        let pane = [0.5, 0.5, w - 0.5, h - 0.5];
        c.round(pane, radius, rgb(8, 10, 15), 250, false, false);
        let rim_alpha = if self.hover_pill && !self.expanded { 74 } else { 38 };
        c.stroke(pane, radius, rgb(255, 255, 255), rim_alpha, 1.0);

        let t = self.expand_spring.value().clamp(0.0, 1.0);
        if t < 0.45 {
            self.paint_compact(&c, w, h);
        } else {
            self.paint_expanded(&c, w, h);
        }

        drop(c);
        frame.present(self.hwnd);
        self.frame = Some(frame);
    }

    fn paint_compact(&self, c: &Canvas, w: f32, h: f32) {
        let cy = h * 0.5;
        let ink = rgb(245, 247, 252);
        let green = rgb(52, 211, 153);
        let orange = rgb(251, 146, 60);
        let icon_px = (14.0 * self.dpi * 2.0).round() as u32;

        if self.dodged && !self.expanded {
            c.round([2.0, 1.0, w - 2.0, h - 1.0], 2.0, rgb(255, 255, 255), 110, false, false);
            return;
        }
        if let Some(hud) = &self.hud {
            match hud {
                HudKind::Text(txt) => {
                    c.round([10.0, cy - 4.0, 18.0, cy + 4.0], 4.0, green, 255, false, false);
                    c.text_weighted(txt, [24.0, 0.0, w - 10.0, h], 11.0, 600, ink, 1);
                }
                HudKind::Notification { app, title, body } => {
                    let badge = [12.0, 14.0, 50.0, 52.0];
                    c.round(badge, 12.0, rgb(59, 130, 246), 235, false, false);
                    let ch = app.chars().next().unwrap_or('N').to_uppercase().to_string();
                    c.text_weighted(&ch, badge, 18.0, 700, ink, 1);
                    c.text_weighted(&clip_text(app, 22), [60.0, 10.0, w - 14.0, 24.0], 10.0, 600, rgb(148, 163, 184), 0);
                    c.text_weighted(&clip_text(title, 34), [60.0, 24.0, w - 14.0, 42.0], 12.0, 600, ink, 0);
                    c.text_weighted(&clip_text(body, 42), [60.0, 42.0, w - 14.0, 60.0], 11.0, 400, rgb(203, 213, 225), 0);
                }
                HudKind::Volume(lvl, muted) => {
                    let builder = if *muted || *lvl < 0.01 {
                        icons::svg_volume_mute
                    } else {
                        icons::svg_volume
                    };
                    let key = if *muted { "di_vol_m" } else { "di_vol" };
                    icons::draw_icon(key, icon_px, ink, builder, |img| {
                        c.image(img, [10.0, cy - 6.5, 23.0, cy + 6.5]);
                    });
                    let bx0 = 30.0;
                    let bw = (w - 72.0).max(40.0);
                    c.round([bx0, cy - 2.5, bx0 + bw, cy + 2.5], 2.5, rgb(255, 255, 255), 42, false, false);
                    let fw = if *muted { 0.0 } else { (bw * lvl.clamp(0.0, 1.0)).max(3.0) };
                    if fw > 0.0 {
                        c.round([bx0, cy - 2.5, bx0 + fw, cy + 2.5], 2.5, rgb(96, 165, 250), 250, false, false);
                    }
                    let pct = format!("{}%", (lvl * 100.0).round() as i32);
                    c.text_weighted(&pct, [w - 38.0, 0.0, w - 8.0, h], 10.5, 600, ink, 2);
                }
            }
            return;
        }

        if self.media.playing {
            if let Some(img) = &self.art_img {
                c.image(img, [8.0, cy - 7.5, 23.0, cy + 7.5]);
            } else {
                c.round([9.0, cy - 5.5, 20.0, cy + 5.5], 5.5, self.art_accent, 255, false, false);
            }
            let title = if self.media.title.is_empty() {
                "Now Playing"
            } else {
                &self.media.title
            };
            c.text_weighted(&clip_text(title, 20), [28.0, 0.0, w - 38.0, h], 10.5, 600, ink, 1);
            for i in 0..4 {
                let phase = ((self.eq_phase + i * 3) % 10) as f32 / 10.0;
                let bar_h = 3.5 + (phase * std::f32::consts::PI).sin() * 8.5;
                let bx = w - 29.0 + i as f32 * 4.8;
                c.round(
                    [bx, cy - bar_h * 0.5, bx + 2.6, cy + bar_h * 0.5],
                    1.3,
                    self.art_accent,
                    250,
                    false,
                    false,
                );
            }
            return;
        }

        if self.focus_running {
            let secs = match self.focus_mode {
                FocusMode::Pomodoro => self.timer_left_secs,
                FocusMode::Stopwatch => self.stopwatch_secs,
            };
            c.round([12.0, cy - 4.5, 21.0, cy + 4.5], 4.5, orange, 255, false, false);
            let txt = format!("{:02}:{:02}", secs / 60, secs % 60);
            c.text_weighted(&txt, [26.0, 0.0, w - 12.0, h], 11.5, 600, ink, 1);
            return;
        }

        let clock_str = if self.last_clock_str.is_empty() {
            format_island_clock()
        } else {
            self.last_clock_str.clone()
        };
        let ix = 16.0;
        c.stroke([ix - 5.5, cy - 5.5, ix + 5.5, cy + 5.5], 5.5, green, 240, 1.8);
        c.round([ix - 2.0, cy - 2.0, ix + 2.0, cy + 2.0], 2.0, green, 240, false, false);

        if !self.shelf_files.is_empty() {
            c.text_weighted(&clock_str, [28.0, 0.0, w - 54.0, h], 11.2, 600, ink, 1);
            let badge = format!("{}", self.shelf_files.len());
            icons::draw_icon("di_clip", icon_px, rgb(124, 156, 255), icons::svg_paperclip, |img| {
                c.image(img, [w - 44.0, cy - 6.0, w - 32.0, cy + 6.0]);
            });
            c.text_weighted(&badge, [w - 30.0, 0.0, w - 10.0, h], 10.5, 700, rgb(124, 156, 255), 0);
        } else {
            c.text_weighted(&clock_str, [28.0, 0.0, w - 10.0, h], 11.5, 600, ink, 1);
        }
    }

    fn paint_expanded(&mut self, c: &Canvas, w: f32, h: f32) {
        let ink = rgb(245, 247, 252);
        let muted = rgb(164, 174, 192);
        let accent = rgb(124, 156, 255);
        let icon_px = (18.0 * self.dpi * 2.0).round() as u32;

        // 4-Tab Header Bar + Collapse button
        let tabs = [
            (Tab::Media, Hit::TabMedia, crate::locale::tr("Media", "Nhạc")),
            (Tab::Shelf, Hit::TabShelf, crate::locale::tr("Shelf", "Khay file")),
            (Tab::Focus, Hit::TabFocus, crate::locale::tr("Focus", "Tập trung")),
            (Tab::Quick, Hit::TabQuick, crate::locale::tr("Quick", "Nhanh")),
        ];
        let tab_w = (w - 58.0) / 4.0;
        for (i, (tb, hit, label)) in tabs.into_iter().enumerate() {
            let x0 = 12.0 + i as f32 * (tab_w + 2.0);
            let rect = [x0, 10.0, x0 + tab_w, 32.0];
            let active = self.tab == tb;
            c.round(
                rect,
                8.0,
                rgb(255, 255, 255),
                if active {
                    38
                } else if self.hover == Some(hit) {
                    18
                } else {
                    0
                },
                false,
                false,
            );
            c.text_weighted(label, rect, 11.0, 600, if active { ink } else { muted }, 1);
            self.hits.push((hit, rect));
        }

        let close_btn = [w - 34.0, 10.0, w - 12.0, 32.0];
        if self.hover == Some(Hit::Collapse) {
            c.round(close_btn, 8.0, rgb(255, 255, 255), 26, false, false);
        }
        let ccx = (close_btn[0] + close_btn[2]) * 0.5;
        let ccy = (close_btn[1] + close_btn[3]) * 0.5;
        icons::draw_icon("di_close", icon_px, muted, icons::svg_close, |img| {
            c.image(img, [ccx - 6.5, ccy - 6.5, ccx + 6.5, ccy + 6.5]);
        });
        self.hits.push((Hit::Collapse, close_btn));

        match self.tab {
            Tab::Media => self.paint_tab_media(c, w, h, ink, muted, icon_px),
            Tab::Shelf => self.paint_tab_shelf(c, w, h, ink, muted, accent, icon_px),
            Tab::Focus => self.paint_tab_focus(c, w, h, ink, muted, accent),
            Tab::Quick => self.paint_tab_quick(c, w, h, ink, muted, accent, icon_px),
        }
    }

    fn paint_tab_media(&mut self, c: &Canvas, w: f32, h: f32, ink: u32, muted: u32, icon_px: u32) {
        let accent = self.art_accent;
        let art_r = [16.0, 44.0, 92.0, 120.0];
        if let Some(img) = &self.art_img {
            c.image(img, art_r);
            c.stroke(art_r, 12.0, rgb(255, 255, 255), 40, 1.0);
        } else {
            c.round(art_r, 14.0, rgb(26, 34, 52), 255, false, false);
            let acx = (art_r[0] + art_r[2]) * 0.5;
            let acy = (art_r[1] + art_r[3]) * 0.5;
            icons::draw_icon(
                "di_note",
                (28.0 * self.dpi * 2.0).round() as u32,
                accent,
                icons::svg_music_note,
                |img| {
                    c.image(img, [acx - 14.0, acy - 14.0, acx + 14.0, acy + 14.0]);
                },
            );
        }

        let title = if self.media.has_session && !self.media.title.is_empty() {
            clip_text(&self.media.title, 28)
        } else {
            crate::locale::tr("Nothing Playing", "Chưa có nhạc phát").to_owned()
        };
        let artist = if self.media.has_session && !self.media.artist.is_empty() {
            clip_text(&self.media.artist, 30)
        } else {
            crate::locale::tr("Play music in Spotify, Chrome or YouTube", "Mở nhạc trên Spotify, Cốc Cốc hoặc Chrome").to_owned()
        };

        c.text_weighted(&title, [104.0, 44.0, w - 16.0, 64.0], 13.5, 600, ink, 0);
        c.text_weighted(&artist, [104.0, 64.0, w - 16.0, 82.0], 11.0, 400, muted, 0);

        // Transport controls + inline volume
        let by = 90.0;
        let prev_r = [104.0, by, 140.0, by + 28.0];
        let play_r = [146.0, by, 188.0, by + 28.0];
        let next_r = [194.0, by, 230.0, by + 28.0];

        for (hit, rect, key, primary) in [
            (Hit::Prev, prev_r, "di_prev", false),
            (
                Hit::PlayPause,
                play_r,
                if self.media.playing { "di_pause" } else { "di_play" },
                true,
            ),
            (Hit::Next, next_r, "di_next", false),
        ] {
            let alpha = if primary {
                230
            } else if self.hover == Some(hit) {
                44
            } else {
                22
            };
            c.round(
                rect,
                9.0,
                if primary { accent } else { rgb(255, 255, 255) },
                alpha,
                false,
                false,
            );
            let bx = (rect[0] + rect[2]) * 0.5;
            let byc = (rect[1] + rect[3]) * 0.5;
            let builder = match key {
                "di_prev" => icons::svg_media_prev,
                "di_pause" => icons::svg_media_pause,
                "di_play" => icons::svg_media_play,
                _ => icons::svg_media_next,
            };
            icons::draw_icon(key, icon_px, if primary { rgb(10, 14, 20) } else { ink }, builder, |img| {
                c.image(img, [bx - 7.5, byc - 7.5, bx + 7.5, byc + 7.5]);
            });
            self.hits.push((hit, rect));
        }

        // Inline mini volume bar right of transport buttons
        let mute_r = [242.0, by, 266.0, by + 28.0];
        let vol_builder = if self.vol_muted { icons::svg_volume_mute } else { icons::svg_volume };
        icons::draw_icon(
            if self.vol_muted { "di_vm2" } else { "di_v2" },
            icon_px,
            muted,
            vol_builder,
            |img| {
                c.image(img, [246.0, by + 6.5, 261.0, by + 21.5]);
            },
        );
        self.hits.push((Hit::MuteToggle, mute_r));

        let vol_r = [270.0, by + 6.0, w - 16.0, by + 22.0];
        let vcy = (vol_r[1] + vol_r[3]) * 0.5;
        c.round([vol_r[0], vcy - 2.5, vol_r[2], vcy + 2.5], 2.5, rgb(255, 255, 255), 38, false, false);
        let vw = (vol_r[2] - vol_r[0]) * if self.vol_muted { 0.0 } else { self.vol_level.clamp(0.0, 1.0) };
        if vw > 2.0 {
            c.round([vol_r[0], vcy - 2.5, vol_r[0] + vw, vcy + 2.5], 2.5, rgb(124, 156, 255), 240, false, false);
        }
        self.hits.push((Hit::VolumeBar, vol_r));

        // Interactive Seek Bar + MM:SS timestamps
        let sy = h - 34.0;
        let seek_r = [56.0, sy - 6.0, w - 56.0, sy + 12.0];
        let pos_s = format_mmss(self.media.position.max(0.0) as u32);
        let dur_s = format_mmss(self.media.duration.max(0.0) as u32);
        c.text_weighted(&pos_s, [14.0, sy - 6.0, 52.0, sy + 10.0], 10.0, 500, muted, 0);
        c.text_weighted(&dur_s, [w - 52.0, sy - 6.0, w - 14.0, sy + 10.0], 10.0, 500, muted, 2);

        c.round([seek_r[0], sy, seek_r[2], sy + 4.5], 2.2, rgb(255, 255, 255), 36, false, false);
        if self.media.duration > 0.5 {
            let frac = (self.media.position / self.media.duration).clamp(0.0, 1.0) as f32;
            let sw = (seek_r[2] - seek_r[0]) * frac;
            c.round([seek_r[0], sy, seek_r[0] + sw.max(4.0), sy + 4.5], 2.2, accent, 245, false, false);
            c.round([seek_r[0] + sw - 4.0, sy - 1.8, seek_r[0] + sw + 4.0, sy + 6.2], 4.0, ink, 255, false, false);
        }
        self.hits.push((Hit::SeekBar, seek_r));
    }

    fn paint_tab_shelf(
        &mut self,
        c: &Canvas,
        w: f32,
        h: f32,
        ink: u32,
        muted: u32,
        accent: u32,
        icon_px: u32,
    ) {
        if self.shelf_files.is_empty() {
            let zone = [16.0, 44.0, w - 16.0, h - 16.0];
            c.round(zone, 14.0, rgb(255, 255, 255), 14, false, false);
            c.stroke(zone, 14.0, rgb(255, 255, 255), 42, 1.0);
            let cx = w * 0.5;
            icons::draw_icon("di_clip_big", (26.0 * self.dpi * 2.0).round() as u32, accent, icons::svg_paperclip, |img| {
                c.image(img, [cx - 13.0, 64.0, cx + 13.0, 90.0]);
            });
            c.text_weighted(
                crate::locale::tr("Drop files onto Dynamic Island", "Kéo thả tệp vào Dynamic Island"),
                [24.0, 96.0, w - 24.0, 118.0],
                12.5,
                600,
                ink,
                1,
            );
            c.text_weighted(
                crate::locale::tr("Hold files temporarily & copy to any app", "Giữ tạm tệp & sao chép nhanh sang ứng dụng khác"),
                [24.0, 118.0, w - 24.0, 138.0],
                10.5,
                400,
                muted,
                1,
            );
            return;
        }

        // 2x2 grid of up to 4 pinned shelf files
        let col_w = (w - 40.0) * 0.5;
        let row_h = 36.0;
        for (i, path) in self.shelf_files.iter().take(4).enumerate() {
            let col = (i % 2) as f32;
            let row = (i / 2) as f32;
            let x0 = 16.0 + col * (col_w + 8.0);
            let y0 = 44.0 + row * (row_h + 8.0);
            let rect = [x0, y0, x0 + col_w, y0 + row_h];
            let hit = Hit::ShelfItem(i);
            c.round(
                rect,
                10.0,
                rgb(255, 255, 255),
                if self.hover == Some(hit) { 34 } else { 18 },
                false,
                false,
            );
            let fname = Path::new(path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(path);
            icons::draw_icon("di_clip_sm", icon_px, accent, icons::svg_paperclip, |img| {
                c.image(img, [x0 + 8.0, y0 + 10.0, x0 + 22.0, y0 + 24.0]);
            });
            c.text_weighted(
                &clip_text(fname, 18),
                [x0 + 28.0, y0, rect[2] - 8.0, rect[3]],
                11.0,
                500,
                ink,
                0,
            );
            self.hits.push((hit, rect));
        }

        // Bottom actions: Copy All to Clipboard (CF_HDROP) & Clear Shelf
        let by = h - 38.0;
        let copy_r = [16.0, by, w - 114.0, by + 26.0];
        let clear_r = [w - 106.0, by, w - 16.0, by + 26.0];
        c.round(copy_r, 9.0, accent, 225, false, false);
        c.text_weighted(
            &format!(
                "{} ({})",
                crate::locale::tr("Copy files to Clipboard", "Sao chép tệp vào Clipboard"),
                self.shelf_files.len()
            ),
            copy_r,
            11.0,
            600,
            rgb(12, 16, 22),
            1,
        );
        self.hits.push((Hit::ShelfCopyAll, copy_r));

        c.round(
            clear_r,
            9.0,
            rgb(255, 255, 255),
            if self.hover == Some(Hit::ShelfClear) { 42 } else { 22 },
            false,
            false,
        );
        c.text_weighted(crate::locale::tr("Clear", "Xóa khay"), clear_r, 11.0, 600, ink, 1);
        self.hits.push((Hit::ShelfClear, clear_r));
    }

    fn paint_tab_focus(&mut self, c: &Canvas, w: f32, h: f32, ink: u32, muted: u32, accent: u32) {
        let secs = match self.focus_mode {
            FocusMode::Pomodoro => self.timer_left_secs,
            FocusMode::Stopwatch => self.stopwatch_secs,
        };
        let frac = match self.focus_mode {
            FocusMode::Pomodoro if self.timer_total_secs > 0 => {
                self.timer_left_secs as f32 / self.timer_total_secs as f32
            }
            FocusMode::Stopwatch => (self.stopwatch_secs % 60) as f32 / 60.0,
            _ => 0.0,
        };

        // SVG progress ring + MM:SS readout on left
        let ring_r = [18.0, 44.0, 102.0, 128.0];
        let ring_px = (84.0 * self.dpi * 2.0).round() as u32;
        let pct_bucket = (frac * 100.0).round() as u32;
        let col_hex = if self.focus_mode == FocusMode::Pomodoro { "#fb923c" } else { "#38bdf8" };
        let key = format!("di_tr_{}_{}", pct_bucket, self.focus_mode as u8);
        icons::draw_icon(&key, ring_px, 0, move |_| icons::svg_timer_ring(frac, col_hex), |img| {
            c.image(img, ring_r);
        });
        let txt = format!("{:02}:{:02}", secs / 60, secs % 60);
        c.text_weighted(&txt, ring_r, 19.0, 700, ink, 1);

        // Right side: Mode toggle + Presets + Start/Reset
        let mode_r = [118.0, 44.0, w - 16.0, 66.0];
        c.round(
            mode_r,
            8.0,
            rgb(255, 255, 255),
            if self.hover == Some(Hit::FocusModeToggle) { 36 } else { 20 },
            false,
            false,
        );
        c.text_weighted(
            match self.focus_mode {
                FocusMode::Pomodoro => crate::locale::tr("Mode: Pomodoro (click to switch)", "Chế độ: Pomodoro (bấm đổi)"),
                FocusMode::Stopwatch => crate::locale::tr("Mode: Stopwatch (click to switch)", "Chế độ: Bấm giờ (bấm đổi)"),
            },
            mode_r,
            10.5,
            600,
            muted,
            1,
        );
        self.hits.push((Hit::FocusModeToggle, mode_r));

        if self.focus_mode == FocusMode::Pomodoro {
            let pw = (w - 152.0) / 4.0;
            for (i, (hit, mins, label)) in [
                (Hit::Preset5, 5, "5m"),
                (Hit::Preset15, 15, "15m"),
                (Hit::Preset25, 25, "25m"),
                (Hit::Preset45, 45, "45m"),
            ]
            .into_iter()
            .enumerate()
            {
                let x0 = 118.0 + i as f32 * (pw + 6.0);
                let rect = [x0, 72.0, x0 + pw, 94.0];
                let active = self.timer_total_secs == mins * 60;
                c.round(
                    rect,
                    7.0,
                    if active { accent } else { rgb(255, 255, 255) },
                    if active { 200 } else if self.hover == Some(hit) { 38 } else { 20 },
                    false,
                    false,
                );
                c.text_weighted(label, rect, 10.5, 600, ink, 1);
                self.hits.push((hit, rect));
            }
        }

        let start_r = [118.0, 100.0, 250.0, 126.0];
        let reset_r = [258.0, 100.0, w - 16.0, 126.0];
        c.round(
            start_r,
            9.0,
            if self.focus_running { rgb(245, 158, 11) } else { rgb(34, 197, 94) },
            235,
            false,
            false,
        );
        c.text_weighted(
            if self.focus_running {
                crate::locale::tr("Pause", "Tạm dừng")
            } else {
                crate::locale::tr("Start", "Bắt đầu")
            },
            start_r,
            11.5,
            600,
            rgb(12, 16, 22),
            1,
        );
        self.hits.push((Hit::FocusStartPause, start_r));

        c.round(
            reset_r,
            9.0,
            rgb(255, 255, 255),
            if self.hover == Some(Hit::FocusReset) { 42 } else { 22 },
            false,
            false,
        );
        c.text_weighted(crate::locale::tr("Reset", "Đặt lại"), reset_r, 11.5, 600, ink, 1);
        self.hits.push((Hit::FocusReset, reset_r));

        // Bottom 1-line Focus Goal Pin
        let goal_r = [16.0, h - 38.0, w - 16.0, h - 12.0];
        c.round(
            goal_r,
            8.0,
            rgb(255, 255, 255),
            if self.hover == Some(Hit::FocusEditGoal) { 30 } else { 14 },
            false,
            false,
        );
        let goal_txt = if self.focus_note.trim().is_empty() {
            crate::locale::tr("Click to pin a 1-line focus goal…", "Bấm để ghim mục tiêu tập trung 1 dòng…").to_owned()
        } else {
            format!("• {}", clip_text(&self.focus_note, 42))
        };
        c.text_weighted(
            &goal_txt,
            [goal_r[0] + 10.0, goal_r[1], goal_r[2] - 10.0, goal_r[3]],
            11.0,
            500,
            if self.focus_note.trim().is_empty() { muted } else { ink },
            0,
        );
        self.hits.push((Hit::FocusEditGoal, goal_r));
    }

    fn paint_tab_quick(
        &mut self,
        c: &Canvas,
        w: f32,
        h: f32,
        ink: u32,
        muted: u32,
        accent: u32,
        icon_px: u32,
    ) {
        // Today's Agenda box
        let ag_r = [16.0, 44.0, w - 16.0, 114.0];
        c.round(ag_r, 12.0, rgb(255, 255, 255), 16, false, false);
        icons::draw_icon("di_cal", icon_px, accent, icons::svg_calendar_small, |img| {
            c.image(img, [26.0, 52.0, 40.0, 66.0]);
        });
        c.text_weighted(
            crate::locale::tr("Today's Agenda", "Lịch hôm nay"),
            [46.0, 50.0, w - 134.0, 68.0],
            11.5,
            600,
            ink,
            0,
        );
        // 1-Click Escape Hatch back to Windows Desktop
        let exit_r = [w - 128.0, 49.0, w - 22.0, 71.0];
        c.round(
            exit_r,
            8.0,
            rgb(239, 68, 68),
            if self.hover == Some(Hit::ExitToWindows) { 215 } else { 155 },
            false,
            false,
        );
        c.text_weighted(
            crate::locale::tr("Exit to Win", "Về Windows"),
            exit_r,
            10.5,
            600,
            rgb(255, 255, 255),
            1,
        );
        self.hits.push((Hit::ExitToWindows, exit_r));
        if self.today_events.is_empty() {
            c.text_weighted(
                crate::locale::tr("No events scheduled today", "Hôm nay chưa có sự kiện nào"),
                [26.0, 74.0, w - 24.0, 102.0],
                11.0,
                400,
                muted,
                0,
            );
        } else {
            for (i, ev) in self.today_events.iter().take(2).enumerate() {
                let ey = 72.0 + i as f32 * 18.0;
                c.text_weighted(
                    &format!("• {}", clip_text(ev, 40)),
                    [26.0, ey, w - 24.0, ey + 17.0],
                    11.0,
                    500,
                    ink,
                    0,
                );
            }
        }

        // Master Volume Control Bar
        let vy = h - 46.0;
        let mute_r = [16.0, vy, 46.0, vy + 30.0];
        c.round(
            mute_r,
            9.0,
            rgb(255, 255, 255),
            if self.hover == Some(Hit::MuteToggle) { 38 } else { 20 },
            false,
            false,
        );
        let vb = if self.vol_muted { icons::svg_volume_mute } else { icons::svg_volume };
        icons::draw_icon(if self.vol_muted { "di_vm3" } else { "di_v3" }, icon_px, ink, vb, |img| {
            c.image(img, [23.0, vy + 7.0, 39.0, vy + 23.0]);
        });
        self.hits.push((Hit::MuteToggle, mute_r));

        let vol_r = [54.0, vy + 4.0, w - 58.0, vy + 26.0];
        let vcy = (vol_r[1] + vol_r[3]) * 0.5;
        c.round([vol_r[0], vcy - 3.5, vol_r[2], vcy + 3.5], 3.5, rgb(255, 255, 255), 36, false, false);
        let vw = (vol_r[2] - vol_r[0]) * if self.vol_muted { 0.0 } else { self.vol_level.clamp(0.0, 1.0) };
        if vw > 2.0 {
            c.round([vol_r[0], vcy - 3.5, vol_r[0] + vw, vcy + 3.5], 3.5, accent, 245, false, false);
        }
        self.hits.push((Hit::VolumeBar, vol_r));

        let pct = format!("{}%", if self.vol_muted { 0 } else { (self.vol_level * 100.0).round() as i32 });
        c.text_weighted(&pct, [w - 52.0, vy, w - 16.0, vy + 30.0], 11.5, 600, ink, 2);
    }

    fn hit_test(&self, px: i32, py: i32) -> Option<(Hit, [f32; 4])> {
        let x = px as f32 / self.dpi;
        let y = py as f32 / self.dpi;
        self.hits
            .iter()
            .find(|(_, r)| x >= r[0] && x <= r[2] && y >= r[1] && y <= r[3])
            .copied()
    }

    unsafe fn handle_click(&mut self, px: i32, py: i32) {
        if !self.expanded {
            self.set_expanded(true);
            return;
        }
        let Some((hit, rect)) = self.hit_test(px, py) else {
            return;
        };
        let x = px as f32 / self.dpi;
        match hit {
            Hit::TabMedia => self.tab = Tab::Media,
            Hit::TabShelf => self.tab = Tab::Shelf,
            Hit::TabFocus => self.tab = Tab::Focus,
            Hit::TabQuick => {
                self.tab = Tab::Quick;
                self.today_events = read_today_calendar_events(&self.root);
            }
            Hit::Collapse => self.set_expanded(false),
            Hit::Prev => {
                if let Some(smtc) = &self.smtc {
                    smtc.send(SmtcCommand::Previous);
                }
            }
            Hit::PlayPause => {
                if let Some(smtc) = &self.smtc {
                    smtc.send(SmtcCommand::Toggle);
                }
            }
            Hit::Next => {
                if let Some(smtc) = &self.smtc {
                    smtc.send(SmtcCommand::Next);
                }
            }
            Hit::SeekBar => {
                if self.media.duration > 0.5 {
                    let frac = ((x - rect[0]) / (rect[2] - rect[0]).max(1.0)).clamp(0.0, 1.0) as f64;
                    let target = frac * self.media.duration;
                    self.media.position = target;
                    if let Some(smtc) = &self.smtc {
                        smtc.send(SmtcCommand::Seek(target));
                    }
                }
            }
            Hit::VolumeBar => {
                let frac = ((x - rect[0]) / (rect[2] - rect[0]).max(1.0)).clamp(0.0, 1.0);
                self.vol_level = frac;
                self.vol_muted = false;
                if let Some(a) = &self.audio {
                    a.set_volume(frac);
                    a.set_mute(false);
                }
            }
            Hit::MuteToggle => {
                self.vol_muted = !self.vol_muted;
                if let Some(a) = &self.audio {
                    a.set_mute(self.vol_muted);
                }
            }
            Hit::ShelfItem(idx) => {
                if let Some(path) = self.shelf_files.get(idx) {
                    open_uri(path);
                }
            }
            Hit::ShelfCopyAll => {
                copy_files_to_clipboard(self.hwnd, &self.shelf_files);
                self.set_expanded(false);
                self.show_hud(
                    HudKind::Text(crate::locale::tr("Files copied to Clipboard", "Đã sao chép tệp vào Clipboard").into()),
                    1800,
                );
                return;
            }
            Hit::ShelfClear => {
                self.shelf_files.clear();
                self.persist_island_state();
            }
            Hit::FocusModeToggle => {
                self.focus_running = false;
                self.focus_mode = match self.focus_mode {
                    FocusMode::Pomodoro => FocusMode::Stopwatch,
                    FocusMode::Stopwatch => FocusMode::Pomodoro,
                };
            }
            Hit::Preset5 => {
                self.timer_total_secs = 5 * 60;
                self.timer_left_secs = 5 * 60;
                self.focus_running = false;
            }
            Hit::Preset15 => {
                self.timer_total_secs = 15 * 60;
                self.timer_left_secs = 15 * 60;
                self.focus_running = false;
            }
            Hit::Preset25 => {
                self.timer_total_secs = 25 * 60;
                self.timer_left_secs = 25 * 60;
                self.focus_running = false;
            }
            Hit::Preset45 => {
                self.timer_total_secs = 45 * 60;
                self.timer_left_secs = 45 * 60;
                self.focus_running = false;
            }
            Hit::FocusStartPause => {
                if self.focus_mode == FocusMode::Pomodoro && self.timer_left_secs == 0 {
                    self.timer_left_secs = self.timer_total_secs;
                }
                self.focus_running = !self.focus_running;
                self.last_sec_tick = Instant::now();
            }
            Hit::FocusReset => {
                self.focus_running = false;
                match self.focus_mode {
                    FocusMode::Pomodoro => self.timer_left_secs = self.timer_total_secs,
                    FocusMode::Stopwatch => self.stopwatch_secs = 0,
                }
            }
            Hit::FocusEditGoal => {
                let current = self.focus_note.clone();
                if let Some(next) = crate::text_prompt::choose(
                    self.hwnd,
                    crate::locale::tr("Pin focus goal", "Ghim mục tiêu tập trung"),
                    &current,
                ) {
                    self.focus_note = next.trim().to_owned();
                    self.persist_island_state();
                }
            }
            Hit::ExitToWindows => {
                self.set_expanded(false);
                self.pending_actions.push(DesktopAction::DisableDesktopMode);
                if !self.owner.is_null() {
                    PostMessageW(self.owner, ACTION_MSG, 0, 0);
                }
            }
        }
        InvalidateRect(self.hwnd, null(), 0);
    }

    unsafe fn on_volume_changed(&mut self) {
        let Some((lvl_pct, muted)) = self.audio.as_ref().and_then(|a| a.live.get()) else {
            return;
        };
        let lvl = (lvl_pct / 100.0).clamp(0.0, 1.0);
        if self.vol_known && ((lvl - self.vol_level).abs() > 0.015 || muted != self.vol_muted) {
            self.vol_level = lvl;
            self.vol_muted = muted;
            if !self.expanded {
                if self.dodged {
                    self.set_dodged(false);
                }
                self.hud = Some(HudKind::Volume(lvl, muted));
                self.hud_until = Some(Instant::now() + Duration::from_millis(1800));
                self.sync_window_bounds();
            }
            InvalidateRect(self.hwnd, null(), 0);
        } else if !self.vol_known {
            self.vol_level = lvl;
            self.vol_muted = muted;
            self.vol_known = true;
            if self.expanded && self.tab == Tab::Quick {
                InvalidateRect(self.hwnd, null(), 0);
            }
        }
    }

    unsafe fn handle_drop_files(&mut self, hdrop: HDROP) {
        let count = DragQueryFileW(hdrop, u32::MAX, null_mut(), 0);
        for i in 0..count {
            let len = DragQueryFileW(hdrop, i, null_mut(), 0) as usize;
            if len == 0 {
                continue;
            }
            let mut buf = vec![0u16; len + 1];
            DragQueryFileW(hdrop, i, buf.as_mut_ptr(), (len + 1) as u32);
            let path = String::from_utf16_lossy(&buf[..len]);
            if !self.shelf_files.iter().any(|p| p.eq_ignore_ascii_case(&path)) {
                if self.shelf_files.len() >= 12 {
                    self.shelf_files.remove(0);
                }
                self.shelf_files.push(path);
            }
        }
        DragFinish(hdrop);
        self.persist_island_state();
        self.tab = Tab::Shelf;
        self.set_expanded(true);
    }

    fn persist_island_state(&self) {
        let root = self.root.clone();
        let shelf = self.shelf_files.clone();
        let note = self.focus_note.clone();
        let _ = thread::Builder::new()
            .name("lumen-island-save".into())
            .spawn(move || {
                if let Ok(mut cfg) = Config::load(&root) {
                    cfg.shelf_files = shelf;
                    cfg.focus_note = note;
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
                    pace_vsync(hwnd, t0, &mut s.frame_queued, MOTION_FRAME);
                }
            }
            0
        }
        m if m == MOTION_FRAME => {
            if let Ok(mut s) = cell.try_borrow_mut() {
                if s.animating {
                    s.step_animation();
                }
            }
            0
        }
        WM_TIMER if wparam == TIMER_ANIM => {
            if let Ok(mut s) = cell.try_borrow_mut() {
                if s.animating {
                    s.step_animation();
                }
            }
            0
        }
        m if m == VOLUME_CHANGED => {
            if let Ok(mut s) = cell.try_borrow_mut() {
                s.on_volume_changed();
            }
            0
        }
        WM_TIMER if wparam == TIMER_POLL => {
            if let Ok(mut s) = cell.try_borrow_mut() {
                if s.poll() {
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            0
        }
        WM_TIMER if wparam == TIMER_EQ => {
            if let Ok(mut s) = cell.try_borrow_mut() {
                s.eq_phase = s.eq_phase.wrapping_add(1);
                if !s.expanded && s.media.playing {
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            0
        }
        WM_MOUSEMOVE => {
            let px = (lparam & 0xffff) as i16 as i32;
            let py = ((lparam >> 16) & 0xffff) as i16 as i32;
            if let Ok(mut s) = cell.try_borrow_mut() {
                if !s.hover_pill {
                    s.hover_pill = true;
                    if !s.expanded {
                        s.peek_spring.set_target(1.0);
                        s.arm_anim();
                    }
                }
                let next = s.hit_test(px, py).map(|(h, _)| h);
                if next != s.hover {
                    s.hover = next;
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
                s.hover_pill = false;
                s.hover = None;
                if !s.expanded {
                    s.peek_spring.set_target(0.0);
                    s.arm_anim();
                } else {
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            0
        }
        WM_LBUTTONUP => {
            let px = (lparam & 0xffff) as i16 as i32;
            let py = ((lparam >> 16) & 0xffff) as i16 as i32;
            if let Ok(mut s) = cell.try_borrow_mut() {
                s.handle_click(px, py);
            }
            0
        }
        WM_RBUTTONUP => {
            if let Ok(mut s) = cell.try_borrow_mut() {
                let next = !s.expanded;
                s.set_expanded(next);
            }
            0
        }
        WM_DROPFILES => {
            if let Ok(mut s) = cell.try_borrow_mut() {
                s.handle_drop_files(wparam as HDROP);
            }
            0
        }
        WM_KEYDOWN if wparam == VK_ESCAPE_KEY => {
            if let Ok(mut s) = cell.try_borrow_mut() {
                if s.expanded {
                    s.set_expanded(false);
                }
            }
            0
        }
        WM_ACTIVATE => {
            if (wparam & 0xffff) == WA_INACTIVE as usize {
                if let Ok(mut s) = cell.try_borrow_mut() {
                    if s.expanded {
                        s.set_expanded(false);
                    }
                }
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

fn format_island_clock() -> String {
    let mut st: SYSTEMTIME = unsafe { zeroed() };
    unsafe { GetLocalTime(&mut st) };
    let (h12, ampm) = match st.wHour {
        0 => (12, "AM"),
        1..=11 => (st.wHour, "AM"),
        12 => (12, "PM"),
        h => (h - 12, "PM"),
    };
    format!("{:02}:{:02} {}", h12, st.wMinute, ampm)
}

fn format_mmss(secs: u32) -> String {
    format!("{:02}:{:02}", secs / 60, secs % 60)
}

fn clip_text(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_owned()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn sample_dominant_accent(path: &str) -> Option<u32> {
    let img = image::open(path).ok()?.thumbnail(16, 16).into_rgb8();
    let mut best = (0.0f32, rgb(52, 211, 153));
    for p in img.pixels() {
        let [r, g, b] = p.0;
        let max = r.max(g).max(b) as f32;
        let min = r.min(g).min(b) as f32;
        let sat = if max > 1.0 { (max - min) / max } else { 0.0 };
        let lum = (r as f32 * 0.299 + g as f32 * 0.587 + b as f32 * 0.114) / 255.0;
        let score = sat * (1.0 - (lum - 0.58).abs() * 1.4);
        if score > best.0 {
            best = (score, rgb(r.max(70), g.max(70), b.max(70)));
        }
    }
    Some(best.1)
}

fn read_today_calendar_events(root: &Path) -> Vec<String> {
    let mut st: SYSTEMTIME = unsafe { zeroed() };
    unsafe { GetLocalTime(&mut st) };
    let Ok(bytes) = std::fs::read(root.join("config/native-calendar.json")) else {
        return Vec::new();
    };
    let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(entries) = val.get("entries").and_then(|v| v.as_array()) {
        for e in entries {
            let y = e.pointer("/date/year").and_then(|v| v.as_u64()).unwrap_or(0) as u16;
            let m = e.pointer("/date/month").and_then(|v| v.as_u64()).unwrap_or(0) as u16;
            let d = e.pointer("/date/day").and_then(|v| v.as_u64()).unwrap_or(0) as u16;
            if y == st.wYear && m == st.wMonth && d == st.wDay {
                if let Some(evs) = e.get("events").and_then(|v| v.as_array()) {
                    for ev in evs {
                        if let Some(s) = ev.as_str() {
                            if !s.trim().is_empty() {
                                out.push(s.trim().to_owned());
                            }
                        }
                    }
                }
                if let Some(note) = e.get("note").and_then(|v| v.as_str()) {
                    if !note.trim().is_empty() {
                        out.push(note.trim().to_owned());
                    }
                }
            }
        }
    }
    out
}

/// Copies a list of file paths to the Windows Clipboard as `CF_HDROP` (`DROPFILES`),
/// enabling instant `Ctrl+V` pasting into Explorer, Zalo, Gmail, Discord, or VS Code.
unsafe fn copy_files_to_clipboard(hwnd: HWND, paths: &[String]) {
    if paths.is_empty() || OpenClipboard(hwnd) == 0 {
        return;
    }
    EmptyClipboard();
    #[repr(C)]
    struct DropFiles {
        p_files: u32,
        pt_x: i32,
        pt_y: i32,
        f_nc: i32,
        f_wide: i32,
    }
    let mut wide_paths: Vec<u16> = Vec::new();
    for p in paths {
        wide_paths.extend(p.encode_utf16());
        wide_paths.push(0);
    }
    wide_paths.push(0); // double null terminator

    let header_sz = size_of::<DropFiles>();
    let total_bytes = header_sz + wide_paths.len() * 2;
    let hmem = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total_bytes);
    if !hmem.is_null() {
        let ptr = GlobalLock(hmem) as *mut u8;
        if !ptr.is_null() {
            let hdr = DropFiles {
                p_files: header_sz as u32,
                pt_x: 0,
                pt_y: 0,
                f_nc: 0,
                f_wide: 1,
            };
            std::ptr::copy_nonoverlapping(&hdr as *const _ as *const u8, ptr, header_sz);
            std::ptr::copy_nonoverlapping(
                wide_paths.as_ptr() as *const u8,
                ptr.add(header_sz),
                wide_paths.len() * 2,
            );
            GlobalUnlock(hmem);
            SetClipboardData(15 /* CF_HDROP */, hmem);
        }
    }
    CloseClipboard();
}
