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

const CANVAS_W: f32 = 436.0;
const CANVAS_H: f32 = 196.0;
const COMPACT_IDLE_W: f32 = 164.0;
const COMPACT_IDLE_H: f32 = 25.0;
const COMPACT_ACTIVE_W: f32 = 238.0;
const COMPACT_ACTIVE_H: f32 = 27.0;
const EXPANDED_W: f32 = 396.0;
const EXPANDED_H: f32 = 186.0;

const TIMER_POLL: usize = 1;
const TIMER_ANIM: usize = 2;
const TIMER_EQ: usize = 3;
const TIMER_HOVER_EXPAND: usize = 4;
const TIMER_HOVER_COLLAPSE: usize = 5;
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
    PagePrev,
    PageNext,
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
    last_bounds: [i32; 4],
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
        let w = (CANVAS_W * dpi).round() as i32;
        let h = (CANVAS_H * dpi).round() as i32;
        let x = mon.left + ((mon.right - mon.left) - w) / 2;
        let y = mon.top;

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
            last_bounds: [x, y, w, h],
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
        let w = (CANVAS_W * dpi).round() as i32;
        let h = (CANVAS_H * dpi).round() as i32;
        let x = mon.left + ((mon.right - mon.left) - w) / 2;
        let y = mon.top;
        let next = [x, y, w, h];
        if next != self.last_bounds {
            self.last_bounds = next;
            SetWindowPos(self.hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE);
        }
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
        let canvas_w = r.right as f32 / self.dpi;
        let (nw, nh) = self.current_size_dip();
        let ox = (canvas_w - nw) * 0.5;
        let t = self.expand_spring.value().clamp(0.0, 1.0);
        let ear_r = if self.dodged && !self.expanded {
            0.0
        } else {
            9.0 + 6.0 * t
        };
        let bot_r = if self.dodged && !self.expanded {
            2.0
        } else {
            12.0 + 11.0 * t
        };

        let Some(mut frame) = self
            .frame
            .take()
            .filter(|b| b.width == r.right && b.height == r.bottom && b.dpi == self.dpi)
            .or_else(|| Buffer::plain(r.right, r.bottom, self.dpi))
        else {
            return;
        };

        frame.pixels_mut().fill(0);
        paint_notch_shape(
            frame.pixels_mut(),
            r.right as usize,
            r.bottom as usize,
            self.dpi,
            canvas_w * 0.5,
            nw,
            nh,
            ear_r,
            bot_r,
            self.hover_pill && !self.expanded,
        );

        let _batch = render::AlphaBatch::new(frame.dc, self.dpi);
        self.hits.clear();
        let c = Canvas::new(frame.dc, self.dpi);

        if t < 0.45 {
            self.paint_compact(&c, ox, nw, nh);
        } else {
            self.paint_expanded(&c, ox, nw, nh);
        }

        drop(c);
        frame.upload(self.hwnd);
        self.frame = Some(frame);
    }

    fn paint_compact(&self, c: &Canvas, ox: f32, w: f32, h: f32) {
        let cy = h * 0.5;
        let ink = rgb(245, 247, 252);
        let green = rgb(52, 211, 153);
        let orange = rgb(251, 146, 60);
        let icon_px = (14.0 * self.dpi * 2.0).round() as u32;

        if self.dodged && !self.expanded {
            c.round([ox + 2.0, 1.0, ox + w - 2.0, h - 1.0], 2.0, rgb(255, 255, 255), 110, false, false);
            return;
        }
        if let Some(hud) = &self.hud {
            match hud {
                HudKind::Text(txt) => {
                    c.round([ox + 12.0, cy - 4.0, ox + 20.0, cy + 4.0], 4.0, green, 255, false, false);
                    c.text_weighted(txt, [ox + 26.0, 0.0, ox + w - 12.0, h], 11.0, 600, ink, 1);
                }
                HudKind::Notification { app, title, body } => {
                    let badge = [ox + 14.0, 14.0, ox + 52.0, 52.0];
                    c.round(badge, 12.0, rgb(59, 130, 246), 235, false, false);
                    let ch = app.chars().next().unwrap_or('N').to_uppercase().to_string();
                    c.text_weighted(&ch, badge, 18.0, 700, ink, 1);
                    c.text_weighted(&clip_text(app, 22), [ox + 62.0, 10.0, ox + w - 14.0, 24.0], 10.0, 600, rgb(148, 163, 184), 0);
                    c.text_weighted(&clip_text(title, 34), [ox + 62.0, 24.0, ox + w - 14.0, 42.0], 12.0, 600, ink, 0);
                    c.text_weighted(&clip_text(body, 42), [ox + 62.0, 42.0, ox + w - 14.0, 60.0], 11.0, 400, rgb(203, 213, 225), 0);
                }
                HudKind::Volume(lvl, muted) => {
                    let builder = if *muted || *lvl < 0.01 {
                        icons::svg_volume_mute
                    } else {
                        icons::svg_volume
                    };
                    let key = if *muted { "di_vol_m" } else { "di_vol" };
                    icons::draw_icon(key, icon_px, ink, builder, |img| {
                        c.image(img, [ox + 12.0, cy - 6.5, ox + 25.0, cy + 6.5]);
                    });
                    let bx0 = ox + 32.0;
                    let bw = (w - 76.0).max(40.0);
                    c.round([bx0, cy - 2.5, bx0 + bw, cy + 2.5], 2.5, rgb(255, 255, 255), 42, false, false);
                    let fw = if *muted { 0.0 } else { (bw * lvl.clamp(0.0, 1.0)).max(3.0) };
                    if fw > 0.0 {
                        c.round([bx0, cy - 2.5, bx0 + fw, cy + 2.5], 2.5, rgb(96, 165, 250), 250, false, false);
                    }
                    let pct = format!("{}%", (lvl * 100.0).round() as i32);
                    c.text_weighted(&pct, [ox + w - 40.0, 0.0, ox + w - 10.0, h], 10.5, 600, ink, 2);
                }
            }
            return;
        }

        if self.media.playing {
            if let Some(img) = &self.art_img {
                c.image(img, [ox + 10.0, cy - 7.5, ox + 25.0, cy + 7.5]);
            } else {
                c.round([ox + 11.0, cy - 5.5, ox + 22.0, cy + 5.5], 5.5, self.art_accent, 255, false, false);
            }
            let title = if self.media.title.is_empty() {
                "Now Playing"
            } else {
                &self.media.title
            };
            c.text_weighted(&clip_text(title, 20), [ox + 30.0, 0.0, ox + w - 38.0, h], 10.5, 600, ink, 1);
            for i in 0..4 {
                let phase = ((self.eq_phase + i * 3) % 10) as f32 / 10.0;
                let bar_h = 3.5 + (phase * std::f32::consts::PI).sin() * 8.5;
                let bx = ox + w - 31.0 + i as f32 * 4.8;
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
            c.round([ox + 14.0, cy - 4.5, ox + 23.0, cy + 4.5], 4.5, orange, 255, false, false);
            let txt = format!("{:02}:{:02}", secs / 60, secs % 60);
            c.text_weighted(&txt, [ox + 28.0, 0.0, ox + w - 14.0, h], 11.5, 600, ink, 1);
            return;
        }

        let clock_str = if self.last_clock_str.is_empty() {
            format_island_clock()
        } else {
            self.last_clock_str.clone()
        };
        let ix = ox + 18.0;
        c.stroke([ix - 5.5, cy - 5.5, ix + 5.5, cy + 5.5], 5.5, green, 240, 1.8);
        c.round([ix - 2.0, cy - 2.0, ix + 2.0, cy + 2.0], 2.0, green, 240, false, false);

        if !self.shelf_files.is_empty() {
            c.text_weighted(&clock_str, [ox + 30.0, 0.0, ox + w - 54.0, h], 11.2, 600, ink, 1);
            let badge = format!("{}", self.shelf_files.len());
            icons::draw_icon("di_clip", icon_px, rgb(124, 156, 255), icons::svg_paperclip, |img| {
                c.image(img, [ox + w - 44.0, cy - 6.0, ox + w - 32.0, cy + 6.0]);
            });
            c.text_weighted(&badge, [ox + w - 30.0, 0.0, ox + w - 12.0, h], 10.5, 700, rgb(124, 156, 255), 0);
        } else {
            c.text_weighted(&clock_str, [ox + 30.0, 0.0, ox + w - 12.0, h], 11.5, 600, ink, 1);
        }
    }

    fn paint_expanded(&mut self, c: &Canvas, ox: f32, w: f32, h: f32) {
        let ink = rgb(245, 247, 252);
        let muted = rgb(148, 158, 176);
        let accent = rgb(124, 156, 255);
        let icon_px = (18.0 * self.dpi * 2.0).round() as u32;

        // Subtle side page-switch chevrons (< and >)
        let left_arrow = [ox + 3.0, h * 0.5 - 16.0, ox + 19.0, h * 0.5 + 16.0];
        let right_arrow = [ox + w - 19.0, h * 0.5 - 16.0, ox + w - 3.0, h * 0.5 + 16.0];
        c.text_weighted(
            "‹",
            left_arrow,
            15.0,
            500,
            if self.hover == Some(Hit::PagePrev) { ink } else { muted },
            1,
        );
        c.text_weighted(
            "›",
            right_arrow,
            15.0,
            500,
            if self.hover == Some(Hit::PageNext) { ink } else { muted },
            1,
        );
        self.hits.push((Hit::PagePrev, left_arrow));
        self.hits.push((Hit::PageNext, right_arrow));

        match self.tab {
            Tab::Media => self.paint_tab_media(c, ox, w, h, ink, muted, icon_px),
            Tab::Shelf => self.paint_tab_shelf(c, ox, w, h, ink, muted, accent, icon_px),
            Tab::Focus => self.paint_tab_focus(c, ox, w, h, ink, muted, accent),
            Tab::Quick => self.paint_tab_quick(c, ox, w, h, ink, muted, accent, icon_px),
        }

        // Sleek bottom iOS/macOS pagination dots (━ • • •)
        let tabs = [
            (Tab::Media, Hit::TabMedia),
            (Tab::Shelf, Hit::TabShelf),
            (Tab::Focus, Hit::TabFocus),
            (Tab::Quick, Hit::TabQuick),
        ];
        let total_dots_w = 18.0 + 3.0 * 5.0 + 3.0 * 7.0;
        let mut dx = ox + (w - total_dots_w) * 0.5;
        let dy = h - 12.0;
        for (tb, hit) in tabs {
            let active = self.tab == tb;
            let dw = if active { 18.0 } else { 5.0 };
            let dh = if active { 4.0 } else { 5.0 };
            c.round(
                [dx, dy - dh * 0.5, dx + dw, dy + dh * 0.5],
                dh * 0.5,
                rgb(255, 255, 255),
                if active {
                    240
                } else if self.hover == Some(hit) {
                    155
                } else {
                    78
                },
                false,
                false,
            );
            self.hits.push((hit, [dx - 3.0, dy - 8.0, dx + dw + 3.0, dy + 8.0]));
            dx += dw + 7.0;
        }
    }

    fn paint_tab_media(&mut self, c: &Canvas, ox: f32, w: f32, h: f32, ink: u32, muted: u32, icon_px: u32) {
        let accent = self.art_accent;
        let green = rgb(52, 211, 153);

        // Minimalist 56x56 Album Art on top-left
        let art_r = [ox + 24.0, 18.0, ox + 80.0, 74.0];
        if let Some(img) = &self.art_img {
            c.image(img, art_r);
            c.stroke(art_r, 12.0, rgb(255, 255, 255), 36, 1.0);
        } else {
            c.round(art_r, 14.0, rgb(32, 34, 40), 255, false, false);
            let acx = (art_r[0] + art_r[2]) * 0.5;
            let acy = (art_r[1] + art_r[3]) * 0.5;
            icons::draw_icon(
                "di_note",
                (26.0 * self.dpi * 2.0).round() as u32,
                muted,
                icons::svg_music_note,
                |img| {
                    c.image(img, [acx - 13.0, acy - 13.0, acx + 13.0, acy + 13.0]);
                },
            );
        }

        // Top-right status line: green battery/power ring + Date & Time
        let gx = ox + 98.0;
        let gy = 27.0;
        c.stroke([gx - 6.0, gy - 6.0, gx + 6.0, gy + 6.0], 6.0, green, 245, 2.0);
        c.round([gx - 2.0, gy - 2.0, gx + 2.0, gy + 2.0], 2.0, green, 245, false, false);
        let dt_str = format_island_datetime();
        c.text_weighted(&dt_str, [ox + 112.0, 18.0, ox + w - 24.0, 36.0], 11.2, 500, ink, 0);

        let title = if self.media.has_session && !self.media.title.is_empty() {
            clip_text(&self.media.title, 26)
        } else {
            crate::locale::tr("Not Playing", "Chưa phát nhạc").to_owned()
        };
        let artist = if self.media.has_session && !self.media.artist.is_empty() {
            clip_text(&self.media.artist, 30)
        } else {
            String::new()
        };
        c.text_weighted(&title, [ox + 92.0, 39.0, ox + w - 24.0, 60.0], 14.5, 700, ink, 0);
        if !artist.is_empty() {
            c.text_weighted(&artist, [ox + 92.0, 58.0, ox + w - 24.0, 74.0], 11.0, 400, muted, 0);
        }

        // Interactive Seek Bar + 00:00 / -00:00 timestamps
        let sy = 96.0;
        let seek_r = [ox + 64.0, sy - 6.0, ox + w - 68.0, sy + 12.0];
        let pos_s = format_mmss(self.media.position.max(0.0) as u32);
        let rem = (self.media.duration - self.media.position).max(0.0) as u32;
        let rem_s = format!("-{}", format_mmss(rem));
        c.text_weighted(&pos_s, [ox + 22.0, sy - 6.0, ox + 60.0, sy + 10.0], 10.5, 500, muted, 0);
        c.text_weighted(&rem_s, [ox + w - 64.0, sy - 6.0, ox + w - 22.0, sy + 10.0], 10.5, 500, muted, 2);

        c.round([seek_r[0], sy, seek_r[2], sy + 4.5], 2.2, rgb(255, 255, 255), 38, false, false);
        if self.media.duration > 0.5 {
            let frac = (self.media.position / self.media.duration).clamp(0.0, 1.0) as f32;
            let sw = (seek_r[2] - seek_r[0]) * frac;
            c.round([seek_r[0], sy, seek_r[0] + sw.max(4.0), sy + 4.5], 2.2, accent, 245, false, false);
            c.round([seek_r[0] + sw - 4.0, sy - 1.8, seek_r[0] + sw + 4.0, sy + 6.2], 4.0, ink, 255, false, false);
        }
        self.hits.push((Hit::SeekBar, seek_r));

        // Centered clean transport controls (<< ▶ >>) + right volume button
        let by = h - 62.0;
        let mid_x = ox + w * 0.5;
        let prev_r = [mid_x - 66.0, by, mid_x - 28.0, by + 32.0];
        let play_r = [mid_x - 20.0, by, mid_x + 20.0, by + 32.0];
        let next_r = [mid_x + 28.0, by, mid_x + 66.0, by + 32.0];

        for (hit, rect, key) in [
            (Hit::Prev, prev_r, "di_prev"),
            (
                Hit::PlayPause,
                play_r,
                if self.media.playing { "di_pause" } else { "di_play" },
            ),
            (Hit::Next, next_r, "di_next"),
        ] {
            if self.hover == Some(hit) {
                c.round(rect, 10.0, rgb(255, 255, 255), 28, false, false);
            }
            let bx = (rect[0] + rect[2]) * 0.5;
            let byc = (rect[1] + rect[3]) * 0.5;
            let builder = match key {
                "di_prev" => icons::svg_media_prev,
                "di_pause" => icons::svg_media_pause,
                "di_play" => icons::svg_media_play,
                _ => icons::svg_media_next,
            };
            let ic = if self.media.has_session { ink } else { muted };
            icons::draw_icon(key, icon_px, ic, builder, |img| {
                c.image(img, [bx - 9.0, byc - 9.0, bx + 9.0, byc + 9.0]);
            });
            self.hits.push((hit, rect));
        }

        // Right-aligned Volume Mute button
        let mute_r = [ox + w - 54.0, by, ox + w - 24.0, by + 32.0];
        if self.hover == Some(Hit::MuteToggle) {
            c.round(mute_r, 9.0, rgb(255, 255, 255), 26, false, false);
        }
        let vol_builder = if self.vol_muted { icons::svg_volume_mute } else { icons::svg_volume };
        icons::draw_icon(
            if self.vol_muted { "di_vm2" } else { "di_v2" },
            icon_px,
            ink,
            vol_builder,
            |img| {
                c.image(img, [ox + w - 47.0, by + 8.0, ox + w - 31.0, by + 24.0]);
            },
        );
        self.hits.push((Hit::MuteToggle, mute_r));
    }

    fn paint_tab_shelf(
        &mut self,
        c: &Canvas,
        ox: f32,
        w: f32,
        h: f32,
        ink: u32,
        muted: u32,
        accent: u32,
        icon_px: u32,
    ) {
        c.text_weighted(
            crate::locale::tr("File Shelf", "Khay giữ tệp"),
            [ox + 24.0, 12.0, ox + w - 24.0, 32.0],
            12.0,
            600,
            muted,
            1,
        );
        if self.shelf_files.is_empty() {
            let zone = [ox + 22.0, 38.0, ox + w - 22.0, h - 26.0];
            c.round(zone, 14.0, rgb(255, 255, 255), 14, false, false);
            c.stroke(zone, 14.0, rgb(255, 255, 255), 36, 1.0);
            let cx = ox + w * 0.5;
            icons::draw_icon("di_clip_big", (26.0 * self.dpi * 2.0).round() as u32, accent, icons::svg_paperclip, |img| {
                c.image(img, [cx - 13.0, 56.0, cx + 13.0, 82.0]);
            });
            c.text_weighted(
                crate::locale::tr("Drop files onto Dynamic Island", "Kéo thả tệp vào Dynamic Island"),
                [ox + 26.0, 88.0, ox + w - 26.0, 110.0],
                12.5,
                600,
                ink,
                1,
            );
            c.text_weighted(
                crate::locale::tr("Hold files temporarily & copy to any app", "Giữ tạm tệp & sao chép nhanh sang ứng dụng khác"),
                [ox + 26.0, 110.0, ox + w - 26.0, 130.0],
                10.5,
                400,
                muted,
                1,
            );
            return;
        }

        let col_w = (w - 52.0) * 0.5;
        let row_h = 34.0;
        for (i, path) in self.shelf_files.iter().take(4).enumerate() {
            let col = (i % 2) as f32;
            let row = (i / 2) as f32;
            let x0 = ox + 22.0 + col * (col_w + 8.0);
            let y0 = 38.0 + row * (row_h + 8.0);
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
                &clip_text(fname, 17),
                [x0 + 28.0, y0, rect[2] - 8.0, rect[3]],
                11.0,
                500,
                ink,
                0,
            );
            self.hits.push((hit, rect));
        }

        let by = h - 54.0;
        let copy_r = [ox + 22.0, by, ox + w - 118.0, by + 26.0];
        let clear_r = [ox + w - 110.0, by, ox + w - 22.0, by + 26.0];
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

    fn paint_tab_focus(&mut self, c: &Canvas, ox: f32, w: f32, h: f32, ink: u32, muted: u32, accent: u32) {
        c.text_weighted(
            crate::locale::tr("Focus Timer", "Hẹn giờ Tập trung"),
            [ox + 24.0, 10.0, ox + w - 24.0, 28.0],
            11.5,
            600,
            muted,
            1,
        );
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

        let ring_r = [ox + 22.0, 34.0, ox + 104.0, 116.0];
        let ring_px = (82.0 * self.dpi * 2.0).round() as u32;
        let pct_bucket = (frac * 100.0).round() as u32;
        let col_hex = if self.focus_mode == FocusMode::Pomodoro { "#fb923c" } else { "#38bdf8" };
        let key = format!("di_tr_{}_{}", pct_bucket, self.focus_mode as u8);
        icons::draw_icon(&key, ring_px, 0, move |_| icons::svg_timer_ring(frac, col_hex), |img| {
            c.image(img, ring_r);
        });
        let txt = format!("{:02}:{:02}", secs / 60, secs % 60);
        c.text_weighted(&txt, ring_r, 18.5, 700, ink, 1);

        let mode_r = [ox + 118.0, 34.0, ox + w - 22.0, 56.0];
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
                FocusMode::Pomodoro => crate::locale::tr("Mode: Pomodoro (switch)", "Chế độ: Pomodoro (đổi)"),
                FocusMode::Stopwatch => crate::locale::tr("Mode: Stopwatch (switch)", "Chế độ: Bấm giờ (đổi)"),
            },
            mode_r,
            10.5,
            600,
            muted,
            1,
        );
        self.hits.push((Hit::FocusModeToggle, mode_r));

        if self.focus_mode == FocusMode::Pomodoro {
            let pw = (w - 158.0) / 4.0;
            for (i, (hit, mins, label)) in [
                (Hit::Preset5, 5, "5m"),
                (Hit::Preset15, 15, "15m"),
                (Hit::Preset25, 25, "25m"),
                (Hit::Preset45, 45, "45m"),
            ]
            .into_iter()
            .enumerate()
            {
                let x0 = ox + 118.0 + i as f32 * (pw + 6.0);
                let rect = [x0, 62.0, x0 + pw, 84.0];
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

        let start_r = [ox + 118.0, 90.0, ox + 250.0, 116.0];
        let reset_r = [ox + 258.0, 90.0, ox + w - 22.0, 116.0];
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

        let goal_r = [ox + 22.0, h - 54.0, ox + w - 22.0, h - 28.0];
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
            format!("• {}", clip_text(&self.focus_note, 40))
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
        ox: f32,
        w: f32,
        h: f32,
        ink: u32,
        muted: u32,
        accent: u32,
        icon_px: u32,
    ) {
        c.text_weighted(
            crate::locale::tr("Quick Hub", "Tiện ích nhanh"),
            [ox + 24.0, 10.0, ox + w - 24.0, 28.0],
            11.5,
            600,
            muted,
            1,
        );
        let ag_r = [ox + 22.0, 34.0, ox + w - 22.0, 104.0];
        c.round(ag_r, 12.0, rgb(255, 255, 255), 16, false, false);
        icons::draw_icon("di_cal", icon_px, accent, icons::svg_calendar_small, |img| {
            c.image(img, [ox + 32.0, 42.0, ox + 46.0, 56.0]);
        });
        c.text_weighted(
            crate::locale::tr("Today's Agenda", "Lịch hôm nay"),
            [ox + 52.0, 40.0, ox + w - 134.0, 58.0],
            11.5,
            600,
            ink,
            0,
        );
        let exit_r = [ox + w - 132.0, 39.0, ox + w - 28.0, 61.0];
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
                [ox + 32.0, 64.0, ox + w - 28.0, 92.0],
                11.0,
                400,
                muted,
                0,
            );
        } else {
            for (i, ev) in self.today_events.iter().take(2).enumerate() {
                let ey = 62.0 + i as f32 * 18.0;
                c.text_weighted(
                    &format!("• {}", clip_text(ev, 38)),
                    [ox + 32.0, ey, ox + w - 28.0, ey + 17.0],
                    11.0,
                    500,
                    ink,
                    0,
                );
            }
        }

        let vy = h - 60.0;
        let mute_r = [ox + 22.0, vy, ox + 52.0, vy + 30.0];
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
            c.image(img, [ox + 29.0, vy + 7.0, ox + 45.0, vy + 23.0]);
        });
        self.hits.push((Hit::MuteToggle, mute_r));

        let vol_r = [ox + 60.0, vy + 4.0, ox + w - 62.0, vy + 26.0];
        let vcy = (vol_r[1] + vol_r[3]) * 0.5;
        c.round([vol_r[0], vcy - 3.5, vol_r[2], vcy + 3.5], 3.5, rgb(255, 255, 255), 36, false, false);
        let vw = (vol_r[2] - vol_r[0]) * if self.vol_muted { 0.0 } else { self.vol_level.clamp(0.0, 1.0) };
        if vw > 2.0 {
            c.round([vol_r[0], vcy - 3.5, vol_r[0] + vw, vcy + 3.5], 3.5, accent, 245, false, false);
        }
        self.hits.push((Hit::VolumeBar, vol_r));

        let pct = format!("{}%", if self.vol_muted { 0 } else { (self.vol_level * 100.0).round() as i32 });
        c.text_weighted(&pct, [ox + w - 58.0, vy, ox + w - 22.0, vy + 30.0], 11.5, 600, ink, 2);
    }

    fn cycle_tab(&mut self, dir: i32) {
        let order = [Tab::Media, Tab::Shelf, Tab::Focus, Tab::Quick];
        let idx = order.iter().position(|&t| t == self.tab).unwrap_or(0) as i32;
        let next = order[((idx + dir).rem_euclid(order.len() as i32)) as usize];
        self.tab = next;
        if next == Tab::Quick {
            self.today_events = read_today_calendar_events(&self.root);
        }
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
            Hit::PagePrev => self.cycle_tab(-1),
            Hit::PageNext => self.cycle_tab(1),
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
        WM_NCHITTEST => {
            if let Ok(s) = cell.try_borrow() {
                if s.dodged && !s.expanded {
                    return HTTRANSPARENT as isize;
                }
                let mut pt = POINT {
                    x: (lparam & 0xffff) as i16 as i32,
                    y: ((lparam >> 16) & 0xffff) as i16 as i32,
                };
                ScreenToClient(hwnd, &mut pt);
                let mut rc: RECT = zeroed();
                GetClientRect(hwnd, &mut rc);
                let canvas_w = (rc.right as f32 / s.dpi).max(CANVAS_W);
                let (nw, nh) = s.current_size_dip();
                let ox = (canvas_w - nw) * 0.5;
                let cx = pt.x as f32 / s.dpi;
                let cy = pt.y as f32 / s.dpi;
                if cx >= ox - 6.0 && cx <= ox + nw + 6.0 && cy >= 0.0 && cy <= nh + 2.0 {
                    return HTCLIENT as isize;
                }
                return HTTRANSPARENT as isize;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam >> 16) as i16) as i32;
            if let Ok(mut s) = cell.try_borrow_mut() {
                if s.expanded && delta != 0 {
                    s.cycle_tab(if delta > 0 { -1 } else { 1 });
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            0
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
        WM_TIMER if wparam == TIMER_HOVER_EXPAND => {
            KillTimer(hwnd, TIMER_HOVER_EXPAND);
            if let Ok(mut s) = cell.try_borrow_mut() {
                if s.hover_pill && !s.expanded {
                    s.set_expanded(true);
                }
            }
            0
        }
        WM_TIMER if wparam == TIMER_HOVER_COLLAPSE => {
            KillTimer(hwnd, TIMER_HOVER_COLLAPSE);
            if let Ok(mut s) = cell.try_borrow_mut() {
                if !s.hover_pill && s.expanded {
                    s.set_expanded(false);
                }
            }
            0
        }
        WM_MOUSEMOVE => {
            let px = (lparam & 0xffff) as i16 as i32;
            let py = ((lparam >> 16) & 0xffff) as i16 as i32;
            if let Ok(mut s) = cell.try_borrow_mut() {
                KillTimer(hwnd, TIMER_HOVER_COLLAPSE);
                if !s.hover_pill {
                    s.hover_pill = true;
                    if !s.expanded {
                        s.peek_spring.set_target(1.0);
                        s.arm_anim();
                        // NotchNook-style ~80ms hover dwell auto-expands Dynamic Island smoothly!
                        SetTimer(hwnd, TIMER_HOVER_EXPAND, 80, None);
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
            KillTimer(hwnd, TIMER_HOVER_EXPAND);
            if let Ok(mut s) = cell.try_borrow_mut() {
                s.hover_pill = false;
                s.hover = None;
                if !s.expanded {
                    s.peek_spring.set_target(0.0);
                    s.arm_anim();
                } else {
                    // ~180ms grace before collapsing back into the top notch.
                    SetTimer(hwnd, TIMER_HOVER_COLLAPSE, 180, None);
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

/// Renders a razor-sharp MacBook-style seamless top-edge OLED black notch with concave
/// outward-flaring top ears and deep rounded bottom corners directly into premultiplied BGRA.
#[allow(clippy::too_many_arguments)]
fn paint_notch_shape(
    pixels: &mut [u8],
    pw: usize,
    ph: usize,
    dpi: f32,
    cx_dip: f32,
    nw_dip: f32,
    nh_dip: f32,
    ear_r_dip: f32,
    bot_r_dip: f32,
    hover_rim: bool,
) {
    let cx = cx_dip * dpi;
    let half_w = (nw_dip * 0.5) * dpi;
    let x0 = cx - half_w;
    let x1 = cx + half_w;
    let nh = nh_dip * dpi;
    let ear_r = (ear_r_dip * dpi).max(0.0);
    let bot_r = (bot_r_dip * dpi).min(half_w).min(nh * 0.5).max(1.0);

    let y_max = ((nh + 2.0).ceil() as usize).min(ph);
    let x_min = ((x0 - ear_r - 2.0).floor().max(0.0) as usize).min(pw);
    let x_max = ((x1 + ear_r + 2.0).ceil() as usize).min(pw);
    let rim_v: u8 = if hover_rim { 52 } else { 22 };

    for py in 0..y_max {
        let y = py as f32 + 0.5;
        let row = py * pw * 4;
        for px in x_min..x_max {
            let x = px as f32 + 0.5;
            let mut cov = 0.0f32;
            let mut edge_dist = 10.0f32;

            if x >= x0 && x <= x1 {
                if y <= nh - bot_r {
                    cov = 1.0;
                    edge_dist = (x - x0).min(x1 - x);
                } else {
                    let dx = if x < x0 + bot_r {
                        (x0 + bot_r) - x
                    } else if x > x1 - bot_r {
                        x - (x1 - bot_r)
                    } else {
                        0.0
                    };
                    let dy = y - (nh - bot_r);
                    let d = (dx * dx + dy * dy).sqrt();
                    let signed = bot_r - d;
                    cov = (signed + 0.5).clamp(0.0, 1.0);
                    edge_dist = signed.max(0.0);
                }
            } else if ear_r > 0.5 && y <= ear_r {
                if x < x0 && x >= x0 - ear_r {
                    let dx = x - (x0 - ear_r);
                    let dy = y - ear_r;
                    let d = (dx * dx + dy * dy).sqrt();
                    let signed = d - ear_r;
                    cov = (signed + 0.5).clamp(0.0, 1.0);
                    edge_dist = signed.max(0.0);
                } else if x > x1 && x <= x1 + ear_r {
                    let dx = x - (x1 + ear_r);
                    let dy = y - ear_r;
                    let d = (dx * dx + dy * dy).sqrt();
                    let signed = d - ear_r;
                    cov = (signed + 0.5).clamp(0.0, 1.0);
                    edge_dist = signed.max(0.0);
                }
            }

            if cov > 0.001 {
                let a = (cov * 255.0).round() as u8;
                // Pure OLED black interior with ultra-subtle 1px rim sheen along the bottom/sides
                let sheen = if y > 2.0 && edge_dist < 1.25 {
                    ((rim_v as f32) * cov).round() as u8
                } else {
                    0
                };
                let idx = row + px * 4;
                pixels[idx] = sheen;
                pixels[idx + 1] = sheen;
                pixels[idx + 2] = sheen;
                pixels[idx + 3] = a;
            }
        }
    }
}

fn format_island_datetime() -> String {
    let mut st: SYSTEMTIME = unsafe { zeroed() };
    unsafe { GetLocalTime(&mut st) };
    let wdays = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let months = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let wd = wdays.get(st.wDayOfWeek as usize).copied().unwrap_or("Mon");
    let mo = months
        .get(st.wMonth.saturating_sub(1) as usize)
        .copied()
        .unwrap_or("Jan");
    let (h12, ampm) = match st.wHour {
        0 => (12, "AM"),
        1..=11 => (st.wHour, "AM"),
        12 => (12, "PM"),
        h => (h - 12, "PM"),
    };
    format!("{} {} {}  {:02}:{:02} {}", wd, st.wDay, mo, h12, st.wMinute, ampm)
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
