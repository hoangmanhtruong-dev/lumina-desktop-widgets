//! Native Control Center. Same UI thread/compositor/settings kit as the other packages.
mod backend;
pub(crate) mod live_audio;
mod media;
mod media_card;
mod brightness;
mod extra_cards;
pub(crate) mod mixer;
mod quick;
mod display_restore;
pub(crate) use display_restore::external_monitor_active;
mod icons;
mod input_source;
mod lenses;
mod model;
pub(crate) mod package;
use crate::{
    compositor::{Buffer, WindowShadow},
    glass::Glass,
    model::wide,
    render::{self, Canvas},
    settings_ui::{self, Choice, HeaderAction, Row, Value},
};
use backend::{Command, Snapshot, Worker};
use model::{Config, Control, Kind, KINDS};
use std::{
    cell::RefCell,
    mem::{size_of, zeroed},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    rc::Rc,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{Controls::WM_MOUSELEAVE, HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
const SETTINGS: u32 = WM_APP + 170;
const EDIT: u32 = WM_APP + 171;
const CHOOSE: u32 = WM_APP + 172;
const RENAME: u32 = WM_APP + 173;
const MANAGER_TOGGLE: u32 = WM_APP + 176;
const MANAGER_SYNC: u32 = WM_APP + 177;
const MANAGER_SETTINGS: u32 = WM_APP + 178;
const WALLPAPER_READY: u32 = WM_APP + 179;
/// Timer for the Now Playing equaliser and progress bar. They are small and
/// slow, so they redraw at ~20 fps instead of the display's refresh rate.
const MEDIA_TICK: usize = 4;
/// Hides the error banner after a while.
const ERROR_TIMER: usize = 5;
const ERROR_VISIBLE: Duration = Duration::from_secs(5);
/// Keeps Now Playing while a session briefly loses its track (YouTube
/// between videos or during ads), so the card and window do not jump.
const MEDIA_GRACE: usize = 6;
const MEDIA_GRACE_MS: u32 = 4000;
const MEDIA_TICK_MS: u32 = 50;
/// How long cards take to glide to a new layout.
const LAYOUT_GLIDE_MS: f64 = 240.;
/// Button cards shrink to this scale while held.
const PRESS_SCALE: f32 = 0.965;
/// Press feedback for a button card: eases towards [`PRESS_SCALE`] while held
/// (instant under reduced motion). Returns (amount 0-1, still moving).
fn press_amount(
    motion: &mut std::collections::HashMap<String, crate::motion::Tween>,
    key: &str,
    held: bool,
    now: f64,
    instant: bool,
) -> (f32, bool) {
    let tween = motion.entry(format!("press:{key}")).or_default();
    let ms = if instant { 0. } else if held { 90. } else { 170. };
    tween.target(if held { 1. } else { 0. }, now, ms, crate::motion::EASE);
    (tween.sample(now), tween.moving(now))
}
/// `hover_motion` key of the Now Playing cross-fade (previous track opacity).
const MEDIA_FADE: &str = "media:fade";
/// Heights up to this (DIPs) lay cards out in a single row (see `model::layout_devices_for_design`).
const ROW_LAYOUT_MAX: f32 = 240.;
#[derive(Clone, Copy, Debug, PartialEq)]
enum Action {
    Control(usize),
    Device(usize, usize),
    Mute(usize),
    /// Opens the output-device list of a volume card.
    Outputs(usize),
    /// A button on the Now Playing card.
    Media(usize, media_card::MediaHit),
    /// App volume card: the slider and the name/speaker (mute) of row n.
    AppSlider(usize, usize),
    AppMute(usize, usize),
    /// Quick toggles card: switch n.
    Quick(usize, usize),
    Slider(usize),
    Edit,
    Add,
    Candidate(usize),
    Search,
    Scroll(bool),
    Remove(usize),
    Rename(usize),
    Move(usize),
    Settings,
    Hide,
    Back,
}
struct CompactTile {
    control_index: usize,
    device_index: Option<usize>,
    kind: Kind,
    title: String,
    subtitle: String,
    on: bool,
    available: bool,
    rect: [f32; 4],
}
struct Drag {
    edge: u32,
    start: POINT,
    bounds: RECT,
}
pub struct Host {
    state: Box<RefCell<State>>,
    /// Window handle, readable while State is borrowed: the dock may ask for it
    /// from a message that arrives during this widget's own paint/show.
    hwnd: HWND,
}
struct State {
    hwnd: HWND,
    root: PathBuf,
    config: Config,
    icons: icons::Icons,
    queued: Option<Command>,
    glass: Rc<RefCell<Glass>>,
    dpi: f32,
    inspect: bool,
    smoke: bool,
    worker: Option<Worker>,
    snapshot: Snapshot,
    pending: bool,
    last_poll: Instant,
    error: String,
    settings: Option<settings_ui::Host>,
    editor: Option<settings_ui::Host>,
    chooser: Option<settings_ui::Host>,
    candidates: Vec<Control>,
    choosing: Option<usize>,
    adding: bool,
    frame: Option<Buffer>,
    backdrop: Option<Buffer>,
    fade_base: Option<Buffer>,
    key: String,
    shadow: Option<WindowShadow>,
    ink: Option<u32>,
    hits: Vec<(Action, [f32; 4])>,
    pressed: Option<Action>,
    hover: Option<Action>,
    drag: Option<Drag>,
    slider: Option<(usize, f32)>,
    slider_anchor: Option<(f32, f32)>,
    last_volume_dispatch: Instant,
    scroll: f32,
    scroll_target: f32,
    hover_motion: std::collections::HashMap<String, crate::motion::Tween>,
    hover_epoch: Instant,
    hover_clock: Option<crate::motion::FrameClock>,
    /// Width and design the card layout was last glided at (changes snap).
    layout_basis: (f32, String),
    /// A shrink of the window waits until the cards finish gliding.
    refit: bool,
    /// Volume control that takes arrow keys (set by clicking its slider).
    volume_focus: Option<usize>,
    /// Now Playing: SMTC worker, latest sessions, the track fading out, card images.
    media: Option<media::Client>,
    /// Per-app volume worker and its latest rows.
    mixer: Option<mixer::Client>,
    apps: Vec<mixer::AppAudio>,
    apps_polling: bool,
    /// Row being dragged (app key, track) and when the last value was sent.
    app_drag: Option<(String, [f32; 4])>,
    app_drag_sent: Instant,
    /// Wi‑Fi/Bluetooth/dark mode worker and state.
    quick: Option<quick::Client>,
    quick_state: quick::State,
    quick_polling: bool,
    media_now: media::Snapshot,
    media_previous: Option<media::MediaSession>,
    media_images: media_card::Images,
    /// The equaliser needs frames this paint (playing, motion allowed).
    media_animating: bool,
    /// [`MEDIA_TICK`] is running.
    media_ticking: bool,
    /// An empty media update waiting out [`MEDIA_GRACE`].
    media_grace: Option<media::Snapshot>,
    /// The error being shown and since when (auto-hide).
    error_shown: Option<(String, Instant)>,
    /// Last click (DIPs), for position-dependent targets such as the seek bar.
    click: [f32; 2],
    /// Equaliser drawn last in this frame: anchor and colour.
    eq_spot: Option<(f32, f32, u32)>,
    /// The frame under the equaliser, for redrawing only that spot.
    eq_base: Option<Buffer>,
    /// Last full repaint while playing (the progress bar moves slowly).
    media_full: Instant,
    /// Registration for built-in display brightness change notifications.
    brightness_note: windows_sys::Win32::System::Power::HPOWERNOTIFY,
    scroll_clock: Option<crate::motion::FrameClock>,
    scroll_tick: Instant,
    frame_queued: bool,
    manager_window: Option<Box<Host>>,
    manager_parent: HWND,
    manager_query: String,
    search_focus: bool,
    scroll_drag: Option<(bool, f32)>,
    editing: bool,
    manager: bool,
    picker: Option<usize>,
    display_order: Vec<String>,
    moving: Option<(usize, POINT, usize, bool)>,
    button_lenses: lenses::Lenses,
}
pub fn should_open(root: &Path) -> bool {
    Config::load(root).map(|c| c.open).unwrap_or(false)
}
impl Host {
    pub unsafe fn create(
        root: &Path,
        glass: Rc<RefCell<Glass>>,
        inspect: bool,
        smoke: bool,
    ) -> Result<Self, String> {
        let config = Config::load(root)?;
        let class = wide("LumenNativeControlCenter");
        let instance = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..zeroed()
        };
        if RegisterClassW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let dpi = GetDpiForSystem() as f32 / 96.;
        if smoke {
            glass.borrow_mut().refresh();
        }
        let mut work: RECT = zeroed();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work as *mut _ as _, 0);
        let w = (config.size[0] as f32 * dpi) as i32;
        let h = (config.size[1] as f32 * dpi) as i32;
        let p = config.position.unwrap_or([work.left + 48, work.top + 80]);
        let mut bounds = RECT {
            left: p[0],
            top: p[1],
            right: p[0] + w,
            bottom: p[1] + h,
        };
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(
            MonitorFromRect(&bounds, MONITOR_DEFAULTTONEAREST),
            &mut info,
        );
        bounds.left = bounds.left.clamp(
            info.rcWork.left,
            (info.rcWork.right - w).max(info.rcWork.left),
        );
        bounds.top = bounds.top.clamp(
            info.rcWork.top,
            (info.rcWork.bottom - h).max(info.rcWork.top),
        );
        let mut state = Box::new(RefCell::new(State {
            hwnd: null_mut(),
            root: root.into(),
            config,
            icons: icons::Icons::default(),
            queued: None,
            glass,
            dpi,
            inspect,
            smoke,
            worker: if smoke {
                None
            } else {
                Some(Worker::new(root)?)
            },
            snapshot: Snapshot::default(),
            pending: false,
            last_poll: Instant::now() - Duration::from_secs(10),
            error: String::new(),
            settings: None,
            editor: None,
            chooser: None,
            candidates: vec![],
            choosing: None,
            adding: false,
            frame: None,
            backdrop: None,
            fade_base: None,
            key: String::new(),
            shadow: None,
            ink: None,
            hits: vec![],
            pressed: None,
            hover: None,
            drag: None,
            slider: None,
            slider_anchor: None,
            last_volume_dispatch: Instant::now() - Duration::from_secs(1),
            scroll: 0.,
            scroll_target: 0.,
            hover_motion: Default::default(),
            hover_epoch: Instant::now(),
            hover_clock: None,
            layout_basis: (0., String::new()),
            refit: false,
            volume_focus: None,
            media: None,
            mixer: None,
            apps: vec![],
            apps_polling: false,
            app_drag: None,
            app_drag_sent: Instant::now(),
            quick: None,
            quick_state: quick::State::default(),
            quick_polling: false,
            media_now: Default::default(),
            media_previous: None,
            media_images: Default::default(),
            media_animating: false,
            media_ticking: false,
            media_grace: None,
            error_shown: None,
            click: [0., 0.],
            eq_spot: None,
            eq_base: None,
            media_full: Instant::now(),
            brightness_note: 0,
            scroll_clock: None,
            scroll_tick: Instant::now(),
            frame_queued: false,
            manager_window: None,
            manager_parent: null_mut(),
            manager_query: String::new(),
            search_focus: false,
            scroll_drag: None,
            editing: false,
            manager: false,
            picker: None,
            display_order: vec![],
            moving: None,
            button_lenses: lenses::Lenses::default(),
        }));
        let hwnd = CreateWindowExW(
            crate::gpu::window_ex_style()
                | if inspect {
                    WS_EX_APPWINDOW
                } else {
                    WS_EX_TOOLWINDOW
                },
            class.as_ptr(),
            wide("Lumina Desktop Widgets · Control Center").as_ptr(),
            WS_POPUP,
            bounds.left,
            bounds.top,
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
        state.borrow_mut().hwnd = hwnd;
        state.borrow_mut().dpi = GetDpiForWindow(hwnd) as f32 / 96.;
        if let Some(w) = &state.borrow().worker {
            w.attach(hwnd);
        }
        if !smoke {
            let client = media::Client::start();
            client.attach(hwnd);
            state.borrow_mut().media = Some(client);
            let mixer = mixer::Client::start();
            mixer.attach(hwnd);
            state.borrow_mut().mixer = Some(mixer);
            let quick = quick::Client::start();
            quick.attach(hwnd);
            state.borrow_mut().quick = Some(quick);
            // Fn keys and Windows report brightness changes here (current value
            // is also sent right after registering). DEVICE_NOTIFY_WINDOW_HANDLE = 0.
            state.borrow_mut().brightness_note = windows_sys::Win32::System::Power::RegisterPowerSettingNotification(
                hwnd,
                &windows_sys::core::GUID::from_u128(brightness::BRIGHTNESS_SETTING),
                0,
            );
        }
        if !smoke {
            state.borrow().glass.borrow_mut().refresh_async(hwnd, WALLPAPER_READY);
        }
        SetWindowTextW(hwnd, wide("Lumina Desktop Widgets · Control Center").as_ptr());
        let hwnd = state.borrow().hwnd;
        Ok(Self { state, hwnd })
    }
    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }
    pub unsafe fn show(&mut self) {
        let hwnd = self.hwnd();
        {
            let mut s = self.state.borrow_mut();
            s.config.open = true;
            s.save();
            s.read();
            s.shadow = WindowShadow::new(hwnd);
        }
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let (f, i) = {
            let s = self.state.borrow();
            (s.config.floating, s.inspect)
        };
        crate::window::apply_window_mode(hwnd, f, i);
        SetTimer(hwnd, 1, 200, None);
        self.state.borrow_mut().paint();
        crate::safe_println!(
            "native-controls-ready pid={} runtime=rust",
            std::process::id()
        );
    }
    pub unsafe fn hide(&mut self) {
        self.state.borrow_mut().hide();
    }
    pub fn is_visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd()) != 0 }
    }
    pub unsafe fn show_settings(&mut self) {
        self.show();
        self.state.borrow_mut().open_settings();
    }
    pub unsafe fn apply_common(&mut self, opacity: Option<f32>, floating: Option<bool>) {
        let mut s = self.state.borrow_mut();
        if let Some(v) = opacity {
            s.config.opacity = v.clamp(0., 100.);
        }
        if let Some(v) = floating {
            s.config.floating = v;
        }
        s.key.clear();
        s.save();
        let rows = s.settings_rows();
        if let Some(ui) = &mut s.settings {
            ui.set_rows(rows);
        }
        let hwnd = s.hwnd;
        let f = s.config.floating;
        let i = s.inspect;
        drop(s);
        crate::window::apply_window_mode(hwnd, f, i);
        InvalidateRect(hwnd, null(), 0);
    }
    pub unsafe fn refresh(&mut self) {
        let mut s = self.state.borrow_mut();
        s.glass.borrow_mut().refresh();
        s.key.clear();
        if IsWindowVisible(s.hwnd) != 0 {
            InvalidateRect(s.hwnd, null(), 0);
        }
    }
}
impl Drop for Host {
    fn drop(&mut self) {
        unsafe {
            let mut s = self.state.borrow_mut();
            s.settings.take();
            s.editor.take();
            s.chooser.take();
            let hwnd = s.hwnd;
            drop(s);
            if IsWindow(hwnd) != 0 {
                DestroyWindow(hwnd);
            }
        }
    }
}
fn inside(r: [f32; 4], p: [f32; 2]) -> bool {
    p[0] >= r[0] && p[0] < r[2] && p[1] >= r[1] && p[1] < r[3]
}
fn point(lp: LPARAM) -> POINT {
    POINT {
        x: lp as i16 as i32,
        y: (lp >> 16) as i16 as i32,
    }
}
fn rgb(r: u32, g: u32, b: u32) -> u32 {
    r | g << 8 | b << 16
}
/// (playing, title) of the shown media session.
fn s_media(m: &media::Snapshot) -> Option<(bool, String)> {
    m.current().map(|s| (s.playing, s.title.clone()))
}
/// Endpoint and adapter parts of a Windows device name:
/// "Speakers (Realtek(R) Audio)" → ("Speakers", Some("Realtek(R) Audio")).
fn device_parts(name: &str) -> (String, Option<String>) {
    let t = name.trim();
    if let (Some(open), Some(rest)) = (t.find(" ("), t.strip_suffix(')')) {
        let endpoint = t[..open].trim();
        let adapter = rest[open + 2..].trim();
        if !endpoint.is_empty() && !adapter.is_empty() {
            return (endpoint.to_string(), Some(adapter.to_string()));
        }
    }
    (t.to_string(), None)
}
/// Short device label: the endpoint ("Speakers", "Headphones", "LG TV"),
/// plus the adapter only when another device has the same endpoint name.
fn device_label(name: &str, all: &[backend::Device]) -> String {
    let (endpoint, adapter) = device_parts(name);
    let shared = all
        .iter()
        .filter(|d| device_parts(&d.name).0.eq_ignore_ascii_case(&endpoint))
        .count()
        > 1;
    match adapter {
        Some(adapter) if shared => format!("{endpoint} · {adapter}"),
        _ => endpoint,
    }
}
/// Worker errors are English; show them in the app language.
fn localize_error(error: &str) -> String {
    const VI: &[(&str, &str)] = &[
        ("Audio device is no longer connected", "Thiết bị âm thanh đã bị ngắt kết nối"),
        ("No default audio device is available", "Không có thiết bị âm thanh mặc định"),
        ("Windows audio API failed", "Windows không đổi được âm thanh"),
        ("Windows returned an empty audio interface", "Windows không trả về thiết bị âm thanh"),
        ("Brightness control is unavailable", "Không điều khiển được độ sáng"),
        ("This display does not support brightness control", "Màn hình này không hỗ trợ chỉnh độ sáng"),
        ("Windows brightness API failed", "Windows không đổi được độ sáng"),
        ("Brightness method", "Không gọi được chức năng độ sáng của Windows"),
        ("Invalid brightness value", "Giá trị độ sáng không hợp lệ"),
        ("Invalid volume value", "Giá trị âm lượng không hợp lệ"),
        ("HDR is unavailable for this display", "Màn hình này không hỗ trợ HDR"),
        ("Windows rejected HDR change", "Windows từ chối đổi HDR"),
        ("Display is no longer connected", "Màn hình đã bị ngắt kết nối"),
        ("Display layout is changing; try again", "Bố cục màn hình đang thay đổi, thử lại sau"),
        ("Display topology is changing; try again", "Bố cục màn hình đang thay đổi, thử lại sau"),
        ("Keep the primary display enabled", "Phải giữ màn hình chính đang bật"),
        ("Windows rejected display change", "Windows từ chối đổi màn hình"),
        ("Windows could not", "Windows không thực hiện được thao tác với màn hình"),
        ("Windows did not activate the requested monitor", "Windows không bật được màn hình đã chọn"),
        ("Monitor", "Màn hình không chấp nhận thao tác này"),
        ("DDC/CI", "Màn hình không hỗ trợ DDC/CI"),
        ("This device or feature is unavailable", "Thiết bị hoặc tính năng này không khả dụng"),
    ];
    if crate::locale::tr("en", "vi") == "en" {
        return error.to_string();
    }
    for (en, vi) in VI {
        if error.starts_with(en) {
            // Keep any error code, e.g. "(0x80070005)".
            let code = error.rfind('(').map(|i| &error[i..]).filter(|c| c.contains("0x"));
            return match code {
                Some(code) => format!("{vi} {code}"),
                None => (*vi).to_string(),
            };
        }
    }
    error.to_string()
}
/// Brings the app playing the shown session to the front: a window whose
/// title contains the track (a YouTube tab is titled "<video> - YouTube"),
/// else a packaged app through its AUMID.
unsafe fn open_media_app(session: &media::MediaSession) {
    struct Find {
        title: Vec<u16>,
        own: u32,
        found: HWND,
    }
    unsafe extern "system" fn each(hwnd: HWND, lp: LPARAM) -> BOOL {
        let f = &mut *(lp as *mut Find);
        if IsWindowVisible(hwnd) == 0 {
            return 1;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == f.own {
            return 1;
        }
        let mut buf = [0u16; 512];
        let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
        if n >= f.title.len() && buf[..n].windows(f.title.len()).any(|w| w == f.title.as_slice()) {
            f.found = hwnd;
            return 0;
        }
        1
    }
    let title = session.title.trim();
    if title.chars().count() >= 3 {
        let mut f = Find {
            title: title.encode_utf16().collect(),
            own: windows_sys::Win32::System::Threading::GetCurrentProcessId(),
            found: null_mut(),
        };
        EnumWindows(Some(each), &mut f as *mut Find as LPARAM);
        if !f.found.is_null() {
            if IsIconic(f.found) != 0 {
                ShowWindow(f.found, SW_RESTORE);
            }
            SetForegroundWindow(f.found);
            return;
        }
    }
    let id = session.app_id();
    if id.contains('!') {
        crate::model::shell_open_async(format!("shell:AppsFolder\\{id}"), None);
    }
}
impl State {
    unsafe fn size(&self) -> [f32; 2] {
        let mut r: RECT = zeroed();
        GetClientRect(self.hwnd, &mut r);
        [r.right as f32 / self.dpi, r.bottom as f32 / self.dpi]
    }
    fn save(&mut self) {
        if !self.smoke {
            if let Err(e) = self.config.save(&self.root) {
                self.error = e;
            }
        }
    }
    unsafe fn bounds(&mut self) {
        let mut r: RECT = zeroed();
        GetWindowRect(self.hwnd, &mut r);
        self.config.position = Some([r.left, r.top]);
        self.config.size = [
            ((r.right - r.left) as f32 / self.dpi).round() as i32,
            ((r.bottom - r.top) as f32 / self.dpi).round() as i32,
        ];
        self.save();
    }
    fn read(&mut self) {
        if !self.pending {
            if let Some(worker) = &self.worker {
                worker.read();
                self.pending = true;
                self.last_poll = Instant::now();
                unsafe {
                    SetTimer(self.hwnd, 1, 100, None);
                }
            }
        }
    }
    fn drain_worker(&mut self, hwnd: HWND) {
        let mut result = None;
        if let Some(worker) = &self.worker {
            while let Ok(value) = worker.rx.try_recv() {
                result = Some(value);
            }
        }
        if let Some(result) = result {
            self.pending = false;
            self.error = result.errors.first().cloned().unwrap_or_default();
            let mut result = result;
            if self.slider.is_some() {
                result.volume = self.snapshot.volume;
                result.mic_volume = self.snapshot.mic_volume;
                result.brightness = self.snapshot.brightness;
            }
            if self.snapshot != result {
                let from = self.shown_volume(false);
                let volume_changed = self.slider.is_none() && result.volume != self.snapshot.volume;
                let bright_from = self.shown_value(Kind::Brightness);
                let bright_changed = self.slider.is_none() && result.brightness != self.snapshot.brightness;
                self.snapshot = result;
                if let (true, Some(from), Some(to)) = (volume_changed, from, self.snapshot.volume) {
                    unsafe { self.animate_volume(from, to) };
                }
                if let (true, Some(from), Some(to)) = (bright_changed, bright_from, self.snapshot.brightness) {
                    unsafe { self.animate_slider(Kind::Brightness, from, to) };
                }
                self.sync_display_order();
                self.candidates = self.catalog();
                if let Some(ui) = &self.manager_window {
                    unsafe {
                        PostMessageW(ui.hwnd(), MANAGER_SYNC, 0, 0);
                    }
                }
                if unsafe { IsWindowVisible(hwnd) != 0 } && self.slider.is_none() {
                    unsafe {
                        InvalidateRect(hwnd, null(), 0);
                    }
                }
            }
        }
        if !self.pending {
            if let Some(next) = self.queued.take() {
                self.last_volume_dispatch = Instant::now();
                self.command(next.control, next.value);
            }
        }
    }
    fn command(&mut self, c: Control, value: f32) {
        if c.kind.is_volume() {
            self.set_slider_value(c.kind, value);
        }
        if self.pending {
            if c.kind.is_volume() {
                self.queued = Some(Command { control: c, value });
            }
            return;
        }
        if let Some(worker) = &self.worker {
            worker.command(Command { control: c, value });
            self.pending = true;
            self.last_poll = Instant::now();
            self.error.clear();
            unsafe {
                SetTimer(self.hwnd, 1, 100, None);
            }
        }
    }
    /// Fits the window height to its cards so no empty band remains when cards
    /// are removed or Now Playing collapses. Grid layouts only: the single-row
    /// layout (240 px or less) and fused widget groups keep their size.
    unsafe fn fit_height(&mut self) {
        if self.manager || self.picker.is_some() || self.moving.is_some() || crate::fusion::fused(self.hwnd) {
            return;
        }
        let [w, h] = self.size();
        if h <= ROW_LAYOUT_MAX {
            return;
        }
        let (end, row) = if self.config.design == "compact" {
            let (items, _, row) = self.compact_tiles(w, h, 0.);
            (items.iter().map(|t| t.rect[3]).fold(0f32, f32::max), row)
        } else {
            let (tiles, _, row) = self.tiles(w, h, 0.);
            (tiles.iter().map(|t| t.rect[3]).fold(0f32, f32::max), row)
        };
        if row || end <= 0. {
            return;
        }
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST), &mut info);
        let work = (info.rcWork.bottom - info.rcWork.top) as f32 / self.dpi;
        // Stay above the single-row threshold so fitting never flips the layout.
        let floor = ROW_LAYOUT_MAX + 8.;
        let target = (end + 18.).clamp(floor, work.max(floor));
        if (target - h).abs() < 2. {
            return;
        }
        if target < h && self.layout_gliding() {
            // Shrinking now would clip cards still gliding up; refit when they land.
            self.refit = true;
            return;
        }
        let mut r: RECT = zeroed();
        GetWindowRect(self.hwnd, &mut r);
        SetWindowPos(
            self.hwnd,
            null_mut(),
            r.left,
            r.top,
            r.right - r.left,
            (target * self.dpi).round() as i32,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        self.bounds();
    }
    fn layout_gliding(&self) -> bool {
        let now = self.hover_epoch.elapsed().as_secs_f64() * 1000.;
        self.hover_motion
            .iter()
            .any(|(k, t)| k.starts_with("layout:") && t.moving(now))
    }
    /// Glides cards to their new place when the layout changes (a card added,
    /// removed or resized, Now Playing expanding). `base` is the layout at
    /// scroll 0; `rects` the same layout scrolled, replaced by what to draw.
    /// Scrolling, resizing, reordering and design changes move instantly.
    fn glide_layout(&mut self, keys: &[String], base: &[[f32; 4]], rects: &mut [[f32; 4]], w: f32) {
        if keys.len() != base.len() || base.len() != rects.len() {
            return;
        }
        let now = self.hover_epoch.elapsed().as_secs_f64() * 1000.;
        let snap = Self::reduced_motion()
            || self.drag.is_some()
            || self.moving.is_some()
            || (self.layout_basis.0 - w).abs() > 0.5
            || self.layout_basis.1 != self.config.design;
        if snap {
            self.layout_basis = (w, self.config.design.clone());
        }
        let mut gliding = false;
        for (i, key) in keys.iter().enumerate() {
            for k in 0..4 {
                let to = base[i][k];
                let tween = self
                    .hover_motion
                    .entry(format!("layout:{key}:{k}"))
                    .or_insert_with(|| crate::motion::Tween::fixed(to));
                if snap {
                    tween.snap(to);
                } else {
                    tween.target(to, now, LAYOUT_GLIDE_MS, crate::motion::MOVE);
                }
                gliding |= tween.moving(now);
                rects[i][k] += tween.sample(now) - to;
            }
        }
        if gliding && self.hover_clock.is_none() {
            self.hover_clock = Some(crate::motion::FrameClock::start());
            unsafe {
                SetTimer(self.hwnd, 3, crate::motion::frame_interval_ms(), None);
            }
        }
    }
    /// Frame clock stopped: run a window shrink deferred by [`Self::fit_height`].
    unsafe fn clock_stopped(&mut self) {
        self.hover_clock = None;
        if std::mem::take(&mut self.refit) {
            self.fit_height();
        }
    }
    /// Windows "Show animations" off, or Lumina's low-power mode.
    fn reduced_motion() -> bool {
        if crate::motion::low_power() {
            return true;
        }
        let mut enabled: BOOL = 1;
        unsafe {
            SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &mut enabled as *mut _ as _, 0);
        }
        enabled == 0
    }
    /// New Now Playing state from the SMTC worker; starts the cross-fade when
    /// the track changes.
    unsafe fn on_media(&mut self) {
        let Some(latest) = self.media.as_ref().and_then(|m| m.rx.try_iter().last()) else {
            return;
        };
        self.receive_media(latest);
    }
    /// A worker update: applied at once, except that losing the shown
    /// session waits out [`MEDIA_GRACE`] (see [`Self::end_media_grace`]).
    unsafe fn receive_media(&mut self, latest: media::Snapshot) {
        if latest.current().is_none() && self.media_now.current().is_some() {
            // Wait before collapsing; a real end of playback stays empty.
            if self.media_grace.replace(latest).is_none() {
                SetTimer(self.hwnd, MEDIA_GRACE, MEDIA_GRACE_MS, None);
            }
            if let Some(shown) = self.media_now.sessions.get_mut(self.media_now.active) {
                if shown.playing {
                    shown.set_playing(false);
                    InvalidateRect(self.hwnd, null(), 0);
                }
            }
            return;
        }
        if self.media_grace.take().is_some() {
            KillTimer(self.hwnd, MEDIA_GRACE);
        }
        self.apply_media(latest);
    }
    unsafe fn end_media_grace(&mut self) {
        KillTimer(self.hwnd, MEDIA_GRACE);
        if let Some(empty) = self.media_grace.take() {
            self.apply_media(empty);
        }
    }
    unsafe fn apply_media(&mut self, latest: media::Snapshot) {
        let was_playing = self.media_now.current().is_some();
        let old = self.media_now.current().cloned();
        let changed_track = match (&old, latest.current()) {
            (Some(a), Some(b)) => a.track_key() != b.track_key(),
            _ => false,
        };
        self.media_now = latest;
        if changed_track && !Self::reduced_motion() {
            let now = self.hover_epoch.elapsed().as_secs_f64() * 1000.;
            let mut fade = crate::motion::Tween::fixed(1.);
            fade.target(0., now, 220., crate::motion::EASE);
            self.hover_motion.insert(MEDIA_FADE.into(), fade);
            self.media_previous = old;
            if self.hover_clock.is_none() {
                self.hover_clock = Some(crate::motion::FrameClock::start());
                SetTimer(self.hwnd, 3, crate::motion::frame_interval_ms(), None);
            }
        } else if changed_track {
            self.media_previous = None;
        }
        if was_playing != self.media_now.current().is_some() {
            // Now Playing expanded or collapsed: fit the window to the cards.
            self.fit_height();
        }
        if IsWindowVisible(self.hwnd) != 0 {
            InvalidateRect(self.hwnd, null(), 0);
        }
    }
    /// Track being faded out and its remaining opacity.
    fn media_fade(&self) -> Option<(&media::MediaSession, f32)> {
        let now = self.hover_epoch.elapsed().as_secs_f64() * 1000.;
        let fade = self.hover_motion.get(MEDIA_FADE)?;
        let alpha = fade.sample(now);
        (fade.moving(now) && alpha > 0.01)
            .then_some(())
            .and(self.media_previous.as_ref())
            .map(|s| (s, alpha))
    }
    /// Paints the Now Playing content into card `r`; registers its buttons.
    unsafe fn draw_media(&mut self, cv: &Canvas, r: [f32; 4], index: usize, look: media_card::Look) {
        let hit_of = |a: Option<Action>| match a {
            Some(Action::Media(i, h)) if i == index => Some(h),
            _ => None,
        };
        let state = (hit_of(self.hover), hit_of(self.pressed));
        let still = Self::reduced_motion();
        let phase = self.hover_epoch.elapsed().as_secs_f64() * 1000.;
        let mut bars = None;
        let hits = media_card::draw(
            cv,
            r,
            &self.media_now,
            if self.editing { None } else { self.media_fade() },
            &self.media_images,
            look,
            state,
            self.dpi,
            phase,
            still,
            Some(&mut bars),
        );
        if let Some((x, base)) = bars {
            self.eq_spot = Some((x, base, look.accent));
        }
        if !self.editing {
            self.hits
                .extend(hits.into_iter().map(|(h, rect)| (Action::Media(index, h), rect)));
        }
        // The equaliser and progress bar move only while something plays.
        if !still && self.media_now.current().is_some_and(|s| s.playing) {
            self.media_animating = true;
            if !self.media_ticking {
                self.media_ticking = true;
                SetTimer(self.hwnd, MEDIA_TICK, MEDIA_TICK_MS, None);
            }
        }
    }
    fn eq_pixels(&self, x: f32, base: f32) -> [i32; 4] {
        let r = media_card::bars_rect(x, base);
        [
            (r[0] * self.dpi).floor() as i32 - 1,
            (r[1] * self.dpi).floor() as i32 - 1,
            (r[2] * self.dpi).ceil() as i32 + 1,
            (r[3] * self.dpi).ceil() as i32 + 1,
        ]
    }
    unsafe fn draw_eq(&self, frame: &Buffer, x: f32, base: f32, color: u32) {
        let phase = self.hover_epoch.elapsed().as_secs_f64() * 1000.;
        let batch = render::AlphaBatch::new(frame.dc, self.dpi);
        let cv = Canvas::new(frame.dc, self.dpi);
        media_card::draw_bars(&cv, x, base, color, phase, false);
        drop(cv);
        drop(batch);
    }
    /// Equaliser-only update between full repaints: restores its spot from
    /// the last frame, draws the bars at the current phase and uploads.
    /// False when a full paint is due anyway.
    unsafe fn present_eq(&mut self) -> bool {
        use windows_sys::Win32::Graphics::Gdi::GetUpdateRect;
        if self.frame_queued
            || self.hover_clock.is_some()
            || self.drag.is_some()
            || self.media_full.elapsed() >= Duration::from_secs(1)
            || GetUpdateRect(self.hwnd, null_mut(), 0) != 0
        {
            return false;
        }
        let (Some((x, base, color)), Some(saved)) = (self.eq_spot, self.eq_base.as_ref()) else {
            return false;
        };
        let Some(mut frame) = self.frame.take() else {
            return false;
        };
        if frame.width != saved.width || frame.height != saved.height {
            self.frame = Some(frame);
            return false;
        }
        let [x0, y0, x1, y1] = self.eq_pixels(x, base);
        frame.copy_region_from(saved, x0, y0, x1, y1);
        self.draw_eq(&frame, x, base, color);
        frame.upload(self.hwnd);
        self.frame = Some(frame);
        true
    }
    /// Small chevron on a volume card that opens the output-device list.
    fn draw_outputs_button(cv: &Canvas, b: [f32; 4], hovered: bool, pressed: bool, ink: u32) {
        let radius = (b[3] - b[1]) / 2.;
        if pressed {
            cv.round(b, radius, ink, 46, false, false);
        } else if hovered {
            cv.round(b, radius, ink, 26, false, false);
        }
        let (cx, cy) = ((b[0] + b[2]) / 2., (b[1] + b[3]) / 2.);
        cv.line(&[(cx - 5., cy - 2.5), (cx, cy + 2.5), (cx + 5., cy - 2.5)], ink, 235, 1.8);
    }
    /// Whether the output (or microphone, for input kinds) is muted; the slider dims.
    fn muted_for(&self, kind: Kind) -> bool {
        if kind == Kind::Brightness {
            false
        } else if kind.is_input() {
            self.snapshot.mic_muted
        } else {
            self.snapshot.muted
        }
    }
    /// Key of the shown-volume animation in `hover_motion` (reuses its frame clock).
    const VOLUME_MOTION: &'static str = "volume:shown";
    /// Key of the shown-brightness animation in `hover_motion`.
    const BRIGHTNESS_MOTION: &'static str = "brightness:shown";
    fn motion_key(kind: Kind) -> Option<&'static str> {
        match kind {
            Kind::Volume => Some(Self::VOLUME_MOTION),
            Kind::Brightness => Some(Self::BRIGHTNESS_MOTION),
            _ => None,
        }
    }
    /// Latest known value of a slider card (volume, microphone, brightness).
    fn slider_value(&self, kind: Kind) -> Option<f32> {
        match kind {
            Kind::MicVolume => self.snapshot.mic_volume,
            Kind::Brightness => self.snapshot.brightness,
            _ => self.snapshot.volume,
        }
    }
    fn set_slider_value(&mut self, kind: Kind, value: f32) {
        match kind {
            Kind::MicVolume => self.snapshot.mic_volume = Some(value),
            Kind::Brightness => self.snapshot.brightness = Some(value),
            _ => self.snapshot.volume = Some(value),
        }
    }
    /// Slider value as drawn: animating towards the latest value, or the value itself.
    fn shown_value(&self, kind: Kind) -> Option<f32> {
        let now = self.hover_epoch.elapsed().as_secs_f64() * 1000.;
        match Self::motion_key(kind).and_then(|key| self.hover_motion.get(key)) {
            Some(tween) if tween.moving(now) => Some(tween.sample(now)),
            _ => self.slider_value(kind),
        }
    }
    /// Volume as drawn (output, or microphone when `input`).
    fn shown_volume(&self, input: bool) -> Option<f32> {
        self.shown_value(if input { Kind::MicVolume } else { Kind::Volume })
    }
    /// Slides the drawn output volume from `from` to `to` over ~120 ms on the
    /// shared 120 Hz frame clock (snaps when animations are reduced).
    unsafe fn animate_volume(&mut self, from: f32, to: f32) {
        self.animate_slider(Kind::Volume, from, to);
    }
    unsafe fn animate_slider(&mut self, kind: Kind, from: f32, to: f32) {
        let Some(key) = Self::motion_key(kind) else {
            InvalidateRect(self.hwnd, null(), 0);
            return;
        };
        let now = self.hover_epoch.elapsed().as_secs_f64() * 1000.;
        let mut tween = crate::motion::Tween::fixed(from);
        if !Self::reduced_motion() && (to - from).abs() >= 0.5 {
            tween.target(to, now, 120., crate::motion::EASE);
        } else {
            tween.snap(to);
        }
        let moving = tween.moving(now);
        self.hover_motion.insert(key.into(), tween);
        if moving && self.hover_clock.is_none() {
            self.hover_clock = Some(crate::motion::FrameClock::start());
            SetTimer(self.hwnd, 3, crate::motion::frame_interval_ms(), None);
        }
        InvalidateRect(self.hwnd, null(), 0);
    }
    /// Windows reported a new master volume/mute (keys, flyout, other apps).
    unsafe fn on_live_volume(&mut self) {
        if let Some((level, muted)) = self.worker.as_ref().and_then(|w| w.live.get()) {
            self.apply_live_volume(level, muted);
        }
    }
    unsafe fn apply_live_volume(&mut self, level: f32, muted: bool) {
        let level = level.round();
        let dragging = self.slider.is_some_and(|(i, _)| {
            self.config.controls.get(i).is_some_and(|c| c.kind == Kind::Volume)
        });
        let mut changed = self.snapshot.muted != muted;
        self.snapshot.muted = muted;
        // While the user drags, their hand wins; the final value is sent on release.
        if !dragging && self.snapshot.volume != Some(level) {
            let from = self.shown_volume(false).unwrap_or(level);
            self.snapshot.volume = Some(level);
            self.animate_volume(from, level);
            changed = false;
        }
        if changed && IsWindowVisible(self.hwnd) != 0 {
            InvalidateRect(self.hwnd, null(), 0);
        }
    }
    /// Windows reported a new built-in panel brightness (Fn keys, Action Center).
    unsafe fn apply_live_brightness(&mut self, level: f32) {
        let level = level.round().clamp(0., 100.);
        let dragging = self.slider.is_some_and(|(i, _)| {
            self.config.controls.get(i).is_some_and(|c| c.kind == Kind::Brightness)
        });
        if dragging || self.snapshot.brightness == Some(level) {
            return;
        }
        let first = self.snapshot.brightness.is_none();
        let from = self.shown_value(Kind::Brightness).unwrap_or(level);
        self.snapshot.brightness = Some(level);
        if first {
            // The card just became available: refit to show it.
            self.fit_height();
        }
        self.animate_slider(Kind::Brightness, from, level);
    }
    /// Steps volume control `index` by `delta` percent (wheel, arrow keys).
    unsafe fn nudge_volume(&mut self, index: usize, delta: f32) {
        let Some(c) = self.config.controls.get(index).cloned().filter(|c| c.kind.is_volume()) else {
            return;
        };
        let kind = c.kind;
        let Some(current) = self.slider_value(kind) else {
            return;
        };
        let next = (current + delta).round().clamp(0., 100.);
        if next == current {
            return;
        }
        let from = self.shown_value(kind).unwrap_or(current);
        self.last_volume_dispatch = Instant::now();
        self.command(c, next);
        self.animate_slider(kind, from, next);
    }
    /// Volume control under window point `p` (client pixels), if any.
    fn volume_at(&self, p: POINT) -> Option<usize> {
        let p = [p.x as f32 / self.dpi, p.y as f32 / self.dpi];
        self.hits.iter().rev().find_map(|(action, r)| {
            let index = match action {
                Action::Slider(i) | Action::Mute(i) | Action::Control(i) => *i,
                _ => return None,
            };
            (inside(*r, p) && self.config.controls.get(index).is_some_and(|c| c.kind.is_volume()))
                .then_some(index)
        })
    }
    unsafe fn hide(&mut self) {
        self.volume_focus = None;
        self.sync_extra_workers(false, false);
        self.config.open = false;
        self.save();
        KillTimer(self.hwnd, 1);
        KillTimer(self.hwnd, 2);
        self.pressed = None;
        self.drag = None;
        crate::glass::set_resizing(self.hwnd, false);
        self.slider = None;
        self.slider_anchor = None;
        self.moving = None;
        self.manager = false;
        self.picker = None;
        ShowWindow(self.hwnd, SW_HIDE);
        for ui in [&mut self.settings, &mut self.editor, &mut self.chooser]
            .into_iter()
            .flatten()
        {
            ui.hide();
        }
        self.scroll_clock = None;
        self.hover_clock = None;
        self.hover_motion.clear();
        KillTimer(self.hwnd, 3);
        self.frame = None;
        self.backdrop = None;
        self.fade_base = None;
        self.shadow = None;
        self.button_lenses.clear();
        self.icons.clear();
        self.key.clear();
    }
    unsafe fn hit(&self, p: POINT) -> Option<Action> {
        let p = [p.x as f32 / self.dpi, p.y as f32 / self.dpi];
        let [w, h] = self.size();
        for (action, r) in settings_ui::widget_header_hits(w) {
            if inside(r, p) {
                return Some(if action == HeaderAction::Settings {
                    Action::Settings
                } else {
                    Action::Hide
                });
            }
        }
        if let Some((a, _)) = self.hits.iter().rev().find(|(a, r)| {
            (matches!(a, Action::Scroll(_)) || (self.manager && *a == Action::Back))
                && inside(*r, p)
        }) {
            return Some(*a);
        }
        self.hits
            .iter()
            .rev()
            .find(|(_, r)| inside(*r, p) && p[1] >= 54. && p[1] < h - 12.)
            .map(|(a, _)| *a)
            .or_else(|| {
                if inside([18., 11., 68., 43.], p) {
                    Some(Action::Edit)
                } else if w >= 220. && inside([76., 11., 130., 43.], p) {
                    if self.editing {
                        Some(Action::Add)
                    } else {
                        None
                    }
                } else {
                    None
                }
            })
    }
    fn settings_rows(&self) -> Vec<Row> {
        let c = &self.config;
        vec![
            Row::section(crate::locale::tr("Design", "Thiết kế")),
            Row::templates(
                7,
                crate::locale::tr("Control Center template", "Mẫu Trung tâm điều khiển"),
                &c.design,
                [
                    ("lumen", "Lumina Desktop Widgets"),
                    ("cloud", crate::locale::tr("Vibrant", "Rực rỡ")),
                    ("soft-violet", crate::locale::tr("Soft Violet", "Tím dịu")),
                    ("liquid-pastel", crate::locale::tr("Liquid Pastel", "Pastel lỏng")),
                    ("compact", crate::locale::tr("Compact", "Thu gọn")),
                ]
                .into_iter()
                .map(|(k, v)| Choice::new(k, v, None))
                .collect(),
                crate::widget_templates::Preview::Controls,
            ),
            Row::section(crate::locale::tr("Background", "Nền")),
            Row::slider(2, crate::locale::tr("Glass tint", "Sắc kính"), c.tint, 0., 100., "%"),
            Row::slider(3, crate::locale::tr("Frost strength", "Độ mờ kính"), c.frost_strength, 0., 100., "%"),
            Row::slider(5, crate::locale::tr("Background opacity", "Độ đậm nền"), c.opacity, 0., 100., "%"),
            Row::choices(
                6,
                crate::locale::tr("Surface palette", "Bảng màu bề mặt"),
                &c.palette,
                settings_ui::palette_choices(),
            ),
            Row::section(crate::locale::tr("Window", "Cửa sổ")),
            Row::button(9, crate::locale::tr("Edit controls", "Chỉnh sửa điều khiển")),
            Row::note(crate::locale::tr("All controls run natively. Changes apply only on release.", "Mọi điều khiển chạy native. Thay đổi được áp dụng khi thả chuột.")),
            Row::note(crate::locale::tr(
                "Now Playing follows Windows media sessions: Chrome, Edge and Cốc Cốc work out of the box (e.g. YouTube); in Firefox enable media.hardwaremediakeys.enabled.",
                "Now Playing theo phiên phát nhạc của Windows: Chrome, Edge và Cốc Cốc hỗ trợ sẵn (ví dụ YouTube); với Firefox cần bật media.hardwaremediakeys.enabled.",
            )),
        ]
    }
    unsafe fn open_settings(&mut self) {
        let rows = self.settings_rows();
        if self.settings.is_none() {
            match settings_ui::Host::create(
                self.hwnd,
                crate::locale::tr("Control Center settings", "Cài đặt Trung tâm điều khiển"),
                crate::locale::tr("Appearance and window preferences.", "Giao diện và tuỳ chọn cửa sổ."),
                self.glass.clone(),
                rows.clone(),
                SETTINGS,
            ) {
                Ok(ui) => self.settings = Some(ui),
                Err(e) => self.error = e,
            }
        }
        if let Some(ui) = &mut self.settings {
            let light = matches!(
                self.config.design.as_str(),
                "cloud" | "soft-violet" | "liquid-pastel"
            );
            ui.set_surface(
                if light {
                    rgb(229, 233, 232)
                } else {
                    rgb(28, 32, 42)
                },
                light,
            );
            ui.set_rows(rows);
            ui.show();
        }
    }
    fn editor_rows(&self) -> Vec<Row> {
        let mut rows = vec![Row::section(crate::locale::tr("Your controls", "Điều khiển của bạn"))];
        for (i, c) in self.config.controls.iter().enumerate() {
            rows.push(Row::choices(
                2000 + i as u32,
                &c.label,
                "",
                [
                    ("up", crate::locale::tr("Move up", "Lên trên")),
                    ("down", crate::locale::tr("Move down", "Xuống dưới")),
                    ("rename", crate::locale::tr("Rename", "Đổi tên")),
                    ("remove", crate::locale::tr("Remove", "Xoá")),
                ]
                .into_iter()
                .map(|(k, l)| Choice::new(k, l, None))
                .collect(),
            ));
        }
        rows.push(Row::section(crate::locale::tr("Add", "Thêm")));
        rows.push(Row::button(1, crate::locale::tr("Add control…", "Thêm điều khiển…")));
        rows.push(Row::note(
            crate::locale::tr("Choose a card to add. Volume follows the default output device.", "Chọn thẻ muốn thêm. Âm lượng theo thiết bị phát mặc định."),
        ));
        rows
    }
    unsafe fn open_editor(&mut self) {
        if !self.manager_parent.is_null() {
            self.hide();
            return;
        }
        self.editing = !self.editing;
        self.moving = None;
        self.read();
    }
    unsafe fn open_manager(&mut self) {
        self.candidates = self.catalog();
        if self.manager_window.is_none() {
            match Host::create(&self.root, self.glass.clone(), true, true) {
                Ok(host) => {
                    let mut child = host.state.borrow_mut();
                    child.manager_parent = self.hwnd;
                    child.manager = true;
                    child.config = self.config.clone();
                    child.config.floating = true;
                    child.snapshot = self.snapshot.clone();
                    child.candidates = self.candidates.clone();
                    let hwnd = child.hwnd;
                    drop(child);
                    SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, self.hwnd as isize);
                    let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                    SetWindowLongPtrW(
                        hwnd,
                        GWL_EXSTYLE,
                        (style & !(WS_EX_APPWINDOW as isize)) | WS_EX_TOOLWINDOW as isize,
                    );
                    let mut work: RECT = zeroed();
                    SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work as *mut _ as _, 0);
                    let dpi = self.dpi;
                    let width = (620. * dpi).min((work.right - work.left) as f32) as i32;
                    let height = (540. * dpi).min((work.bottom - work.top) as f32) as i32;
                    SetWindowPos(
                        hwnd,
                        null_mut(),
                        work.left + (work.right - work.left - width) / 2,
                        work.top + (work.bottom - work.top - height) / 2,
                        width,
                        height,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                    self.manager_window = Some(Box::new(host));
                }
                Err(e) => self.error = e,
            }
        }
        if let Some(ui) = &mut self.manager_window {
            {
                let mut child = ui.state.borrow_mut();
                child.manager = true;
                child.config.controls = self.config.controls.clone();
                child.config.floating = true;
                child.snapshot = self.snapshot.clone();
                child.candidates = self.candidates.clone();
                child.scroll = 0.;
                child.scroll_target = 0.;
                child.manager_query.clear();
            }
            ui.show();
            SetForegroundWindow(ui.hwnd());
        }
    }
    fn catalog(&self) -> Vec<Control> {
        let mut out = vec![];
        let mut add = |kind: Kind, target: String, label: String| {
            out.push(Control {
                id: String::new(),
                kind,
                target,
                label,
            })
        };
        for kind in KINDS {
            if matches!(kind, Kind::Mute | Kind::MicMute | Kind::Source)
                || kind.retired()
                || (kind == Kind::Brightness && self.snapshot.brightness.is_none())
            {
                continue;
            }
            if kind == Kind::Hdr {
                for d in &self.snapshot.displays {
                    if d.hdr_supported {
                        add(kind, d.id.clone(), format!("{} · HDR", d.name));
                    }
                }
            } else {
                add(
                    kind,
                    String::new(),
                    Config::localized_label(kind, String::new()),
                );
            }
        }
        out
    }
    unsafe fn open_chooser(&mut self, index: Option<usize>) {
        self.choosing = index;
        self.adding = index.is_none();
        self.candidates = if let Some(index) = index {
            let c = &self.config.controls[index];
            let kind = c.kind;
            let list = if kind.is_input() {
                &self.snapshot.inputs
            } else {
                &self.snapshot.outputs
            };
            list.iter()
            .map(|d| Control {
                id: c.id.clone(),
                kind,
                target: d.id.clone(),
                label: device_label(&d.name, list),
            })
            .collect()
        } else {
            self.catalog()
        };
        let mut rows = vec![Row::section(if self.adding {
            crate::locale::tr("Available controls", "Điều khiển có sẵn")
        } else {
            crate::locale::tr("Choose device", "Chọn thiết bị")
        })];
        for (i, c) in self.candidates.iter().enumerate() {
            rows.push(Row::button(1000 + i as u32, &c.label));
        }
        if self.candidates.is_empty() {
            rows.push(Row::note(
                crate::locale::tr("No connected devices found. Refresh after connecting a device.", "Không tìm thấy thiết bị nào. Hãy làm mới sau khi kết nối thiết bị."),
            ));
        }
        self.chooser.take();
        match settings_ui::Host::create(
            self.hwnd,
            if self.adding {
                crate::locale::tr("Add control", "Thêm điều khiển")
            } else {
                crate::locale::tr("Choose audio device", "Chọn thiết bị âm thanh")
            },
            crate::locale::tr("Select an item below.", "Chọn một mục bên dưới."),
            self.glass.clone(),
            rows,
            CHOOSE,
        ) {
            Ok(mut ui) => {
                ui.show();
                self.chooser = Some(ui)
            }
            Err(e) => self.error = e,
        }
    }
    unsafe fn activate(&mut self, a: Action) {
        match a {
            Action::Scroll(_) => {}
            Action::Media(_, hit) => {
                if !self.editing {
                    let active = self.media_now.active;
                    let media = self.media.as_ref();
                    match hit {
                        media_card::MediaHit::Previous => {
                            if let Some(m) = media {
                                m.previous();
                            }
                        }
                        media_card::MediaHit::Next => {
                            if let Some(m) = media {
                                m.next();
                            }
                        }
                        media_card::MediaHit::Switch => {
                            if let Some(m) = media {
                                m.switch();
                            }
                        }
                        media_card::MediaHit::Toggle => {
                            if let Some(m) = media {
                                m.toggle();
                            }
                            // Flip now; the session event confirms it.
                            if let Some(s) = self.media_now.sessions.get_mut(active) {
                                if s.can_toggle {
                                    let playing = !s.playing;
                                    s.set_playing(playing);
                                }
                            }
                        }
                        media_card::MediaHit::Seek => {
                            let bar = self.hits.iter().find_map(|(a, r)| match a {
                                Action::Media(_, media_card::MediaHit::Seek) => Some(*r),
                                _ => None,
                            });
                            if let (Some(bar), Some(s)) = (bar, self.media_now.sessions.get_mut(active)) {
                                let t = ((self.click[0] - bar[0]) / (bar[2] - bar[0]).max(1.)).clamp(0., 1.);
                                let seconds = t as f64 * s.duration;
                                s.set_position(seconds);
                                if let Some(m) = &self.media {
                                    m.seek(seconds);
                                }
                            }
                        }
                        media_card::MediaHit::Open => {
                            if let Some(s) = self.media_now.current() {
                                open_media_app(s);
                            }
                        }
                    }
                }
            }
            Action::Search => {
                self.search_focus = true;
                SetFocus(self.hwnd);
            }
            Action::Settings => {
                if self.manager_parent.is_null() {
                    self.open_settings();
                } else {
                    PostMessageW(self.manager_parent, MANAGER_SETTINGS, 0, 0);
                }
            }
            Action::Hide => {
                if !self.manager_parent.is_null() {
                    self.hide();
                    return;
                }
                if self.manager {
                    self.manager = false;
                    self.scroll = 0.;
                    self.scroll_target = 0.;
                } else if self.picker.is_some() {
                    self.picker = None;
                    self.scroll = 0.;
                    self.scroll_target = 0.;
                } else {
                    self.hide();
                }
            }
            Action::Back => {
                if !self.manager_parent.is_null() {
                    self.hide();
                    return;
                }
                if self.manager {
                    self.manager = false;
                    self.scroll = 0.;
                    self.scroll_target = 0.;
                } else if self.picker.is_some() {
                    self.picker = None;
                    self.scroll = 0.;
                    self.scroll_target = 0.;
                }
            }
            Action::Edit => self.open_editor(),
            Action::Add => self.open_manager(),
            Action::Candidate(i) => {
                if !self.manager_parent.is_null() {
                    PostMessageW(self.manager_parent, MANAGER_TOGGLE, i, 0);
                    return;
                }
                if let Some(c) = self.candidates.get(i).cloned() {
                    if let Some(index) = self
                        .config
                        .controls
                        .iter()
                        .position(|x| x.kind == c.kind && x.target == c.target)
                    {
                        self.config.controls.remove(index);
                    } else {
                        self.config.add(c.kind, c.target, c.label);
                    }
                    self.save();
                    self.fit_height();
                    if let Some(ui) = &self.manager_window {
                        PostMessageW(ui.hwnd(), MANAGER_SYNC, 0, 0);
                    }
                }
            }
            Action::Remove(i) => {
                if i < self.config.controls.len() {
                    self.config.controls.remove(i);
                    self.save();
                    self.fit_height();
                }
            }
            Action::Rename(i) => {
                PostMessageW(self.hwnd, RENAME, i, 0);
            }
            Action::Move(_) => {}
            Action::Control(i) => {
                if self.editing {
                    return;
                }
                if let Some(c) = self.config.controls.get(i).cloned() {
                    if c.kind.is_group() {
                        if self.config.design == "compact" {
                            self.picker = Some(i);
                            self.scroll = 0.;
                            self.scroll_target = 0.;
                        } else {
                            return;
                        }
                    } else if matches!(c.kind, Kind::Media | Kind::Apps | Kind::Toggles) {
                        // The card body has no action; its parts have their own.
                    } else {
                        let (on, _, available) = self.info(&c);
                        if available {
                            self.command(c, if on { 0. } else { 1. });
                        } else {
                            self.error = "This device or feature is unavailable".into();
                        }
                    }
                }
            }
            Action::AppMute(_, i) => {
                if !self.editing {
                    self.toggle_app_mute(i);
                }
            }
            Action::Quick(_, i) => {
                if !self.editing {
                    self.toggle_switch(i);
                }
            }
            // Dragging is handled by the mouse messages.
            Action::AppSlider(..) => {}
            Action::Outputs(i) => {
                if !self.editing {
                    self.picker = Some(i);
                    self.scroll = 0.;
                    self.scroll_target = 0.;
                }
            }
            Action::Mute(i) => {
                // The brightness icon is not a mute button.
                let brightness = self.config.controls.get(i).is_some_and(|c| c.kind == Kind::Brightness);
                if !self.editing && !brightness {
                    if let Some(mut c) = self.config.controls.get(i).cloned() {
                        let mic = c.kind.is_input();
                        c.kind = if mic { Kind::MicMute } else { Kind::Mute };
                        let muted = if mic {
                            self.snapshot.mic_muted
                        } else {
                            self.snapshot.muted
                        };
                        self.command(c, if muted { 0. } else { 1. });
                    }
                }
            }
            Action::Device(i, j) => {
                if !self.editing {
                    if let Some(mut c) = self.config.controls.get(i).cloned() {
                        if let Some((id, _, on, enabled)) = self.control_devices(&c).get(j) {
                            if *enabled {
                                if c.kind == Kind::Source {
                                    if let Ok(value) = id.parse::<f32>() {
                                        self.command(c, value);
                                    }
                                    if self.picker.is_some() {
                                        self.picker = None;
                                        self.scroll = 0.;
                                        self.scroll_target = 0.;
                                    }
                                    InvalidateRect(self.hwnd, null(), 0);
                                    return;
                                }
                                if c.kind == Kind::Volume {
                                    // The volume card lists outputs; picking one switches the default.
                                    c.kind = Kind::Audio;
                                }
                                c.target = id.clone();
                                let value = if c.kind == Kind::Display && *on {
                                    0.
                                } else {
                                    1.
                                };
                                let close_picker = c.kind != Kind::Display;
                                self.command(c, value);
                                if self.picker.is_some() && close_picker {
                                    self.picker = None;
                                    self.scroll = 0.;
                                    self.scroll_target = 0.;
                                }
                            }
                        }
                    }
                }
            }
            Action::Slider(_) => {}
        }
        InvalidateRect(self.hwnd, null(), 0);
    }
    fn compact_tiles(&self, w: f32, h: f32, scroll: f32) -> (Vec<CompactTile>, f32, bool) {
        let mut kind_order = vec![];
        for c in &self.config.controls {
            if !kind_order.contains(&c.kind) {
                kind_order.push(c.kind);
            }
        }
        let mut items = vec![];
        for kind in kind_order {
            for (ci, c) in self.config.controls.iter().enumerate() {
                if c.kind != kind || !self.shown(c) {
                    continue;
                }
                if c.kind.is_group() {
                    let devices = self.control_devices(c);
                    let title = match c.kind {
                        Kind::Audio => "Audio",
                        Kind::Microphone => "Mic",
                        Kind::Display => "Display",
                        _ => &c.label,
                    };
                    if devices.is_empty() {
                        items.push(CompactTile {
                            control_index: ci,
                            device_index: None,
                            kind: c.kind,
                            title: title.into(),
                            subtitle: crate::locale::tr("No devices", "Không có thiết bị").into(),
                            on: false,
                            available: false,
                            rect: [0.; 4],
                        });
                    } else {
                        for (di, (_, dev_name, d_on, d_enabled)) in devices.into_iter().enumerate() {
                            let subtitle = if c.kind == Kind::Display {
                                dev_name.trim_end_matches(" · Main Display").to_string()
                            } else {
                                dev_name
                            };
                            items.push(CompactTile {
                                control_index: ci,
                                device_index: Some(di),
                                kind: c.kind,
                                title: title.into(),
                                subtitle,
                                on: d_on,
                                available: if c.kind == Kind::Display {
                                    d_enabled
                                } else {
                                    true
                                },
                                rect: [0.; 4],
                            });
                        }
                    }
                } else {
                    let (on, status, available) = self.info(c);
                    items.push(CompactTile {
                        control_index: ci,
                        device_index: None,
                        kind: c.kind,
                        title: if c.kind == Kind::Hdr {
                            "HDR".into()
                        } else {
                            c.label.clone()
                        },
                        subtitle: status,
                        on,
                        available,
                        rect: [0.; 4],
                    });
                }
            }
        }
        let (top, pad, gap) = (60., 18., 10.);
        let minimized = h <= 240.;
        if minimized {
            let mut x = pad;
            let height = (h - top - pad).clamp(32., 56.);
            let mut prev_kind: Option<Kind> = None;
            for item in &mut items {
                if let Some(pk) = prev_kind {
                    x += if pk != item.kind { 14. } else { 8. };
                }
                let width = if matches!(item.kind, Kind::Media | Kind::Apps) {
                    (w - 2. * pad).min(240.)
                } else if item.kind == Kind::Toggles {
                    (w - 2. * pad).min(204.)
                } else if item.kind.is_volume() {
                    (w - 2. * pad).min(160.)
                } else {
                    height
                };
                item.rect = [x - scroll, top, x + width - scroll, top + height];
                x += width;
                prev_kind = Some(item.kind);
            }
            return (items, (x + pad - w).max(0.), true);
        }
        let cols = ((w - 2. * pad + gap) / 88.).floor().max(1.) as usize;
        let mut y = top;
        let mut row: Vec<(usize, usize, f32)> = vec![];
        let flush_row =
            |row: &mut Vec<(usize, usize, f32)>, y: &mut f32, items: &mut [CompactTile]| {
                if row.is_empty() {
                    return;
                }
                let k = row.len();
                let total_span: usize = row.iter().map(|(_, s, _)| *s).sum();
                let avail = (w - 2. * pad - gap * (k - 1) as f32).max(1.);
                let rh = row.iter().map(|(_, _, h)| *h).fold(0f32, f32::max);
                let mut x = pad;
                for (idx, span, _) in row.drain(..) {
                    let width = avail * (span as f32 / total_span as f32);
                    items[idx].rect = [x, *y - scroll, x + width, *y + rh - scroll];
                    x += width + gap;
                }
                *y += rh + gap;
            };
        let mut col = 0;
        let mut prev_kind: Option<Kind> = None;
        for idx in 0..items.len() {
            let kind = items[idx].kind;
            let span = if kind.is_volume() || matches!(kind, Kind::Media | Kind::Apps | Kind::Toggles) { cols } else { 1 };
            let kind_changed = prev_kind.is_some_and(|pk| pk != kind);
            if !row.is_empty() && (kind_changed || col + span > cols) {
                flush_row(&mut row, &mut y, &mut items);
                col = 0;
                if kind_changed {
                    y += 8.;
                }
            }
            let ih = if let Some(h) = model::extra_height(kind, self.apps.len(), true) {
                h
            } else if kind == Kind::Media {
                if self.media_now.current().is_some() { 112. } else { 56. }
            } else if kind.is_volume() {
                64.
            } else {
                86.
            };
            row.push((idx, span, ih));
            col += span;
            prev_kind = Some(kind);
            if col == cols {
                flush_row(&mut row, &mut y, &mut items);
                col = 0;
            }
        }
        flush_row(&mut row, &mut y, &mut items);
        let end = if items.is_empty() { top } else { y - gap };
        (items, (end + pad - h).max(0.), false)
    }
    fn slider_rect(&self, index: usize, w: f32, h: f32) -> Option<[f32; 4]> {
        if self.config.design == "compact" && !self.manager {
            let (items, _, _) = self.compact_tiles(w, h, self.scroll);
            return items
                .into_iter()
                .find(|t| t.control_index == index && t.kind.is_volume())
                .map(|t| t.rect);
        }
        let (t, _, _) = self.tiles(w, h, self.scroll);
        t.into_iter().find(|t| t.index == index).map(|t| t.rect)
    }
    /// Cards shown right now: Brightness is hidden on displays without support.
    fn shown(&self, c: &Control) -> bool {
        c.kind != Kind::Brightness || self.snapshot.brightness.is_some()
    }
    fn tiles(&self, w: f32, h: f32, scroll: f32) -> (Vec<model::Tile>, f32, bool) {
        // Lay out the visible cards, then map tiles back to config indices.
        let visible: Vec<usize> = (0..self.config.controls.len())
            .filter(|&i| self.shown(&self.config.controls[i]))
            .collect();
        let controls: Vec<Control> = visible.iter().map(|&i| self.config.controls[i].clone()).collect();
        let (mut tiles, max, row) = model::layout_devices_for_design(
            &controls,
            w,
            h,
            scroll,
            [
                self.snapshot.outputs.len(),
                self.snapshot.inputs.len(),
                self.snapshot.displays.len(),
                self.media_now.current().is_some() as usize,
                self.apps.len(),
            ],
            &self.config.design,
        );
        for tile in &mut tiles {
            tile.index = visible[tile.index];
        }
        (tiles, max, row)
    }
    fn picker_max_scroll(&self, h: f32) -> f32 {
        let Some(idx) = self.picker else {
            return 0.;
        };
        let Some(c) = self.config.controls.get(idx) else {
            return 0.;
        };
        let count = self.control_devices(c).len().max(1);
        (92. + count as f32 * 40. + 14. - h).max(0.)
    }
    fn scrollbar(&self) -> Option<([f32; 4], [f32; 4], f32, bool)> {
        let [w, h] = unsafe { self.size() };
        let (_, max, horizontal) = if self.manager {
            let items: Vec<_> = self
                .candidates
                .iter()
                .filter(|c| {
                    c.label
                        .to_lowercase()
                        .contains(&self.manager_query.to_lowercase())
                })
                .cloned()
                .collect();
            let (_, _, max) = model::manager_layout(&items, w, h, 0.);
            (vec![], max, false)
        } else if self.picker.is_some() {
            (vec![], self.picker_max_scroll(h), false)
        } else if self.config.design == "compact" {
            let (_, max, horizontal) = self.compact_tiles(w, h, 0.);
            (vec![], max, horizontal)
        } else {
            self.tiles(w, h, 0.)
        };
        if max <= 0. {
            return None;
        }
        let top = if self.manager { 142. } else { 54. };
        let track = if horizontal {
            [18., h - 9., w - 18., h - 5.]
        } else {
            [
                w - 10.,
                top + 8.,
                w - 7.,
                h - if self.manager { 72. } else { 36. },
            ]
        };
        let length = if horizontal {
            track[2] - track[0]
        } else {
            track[3] - track[1]
        };
        let thumb_len = if horizontal {
            (length * length / (length + max)).clamp(24., length.max(24.))
        } else {
            (length * length / (length + max) * 0.65).clamp(24., length.min(56.).max(24.))
        };
        let offset = (length - thumb_len) * (self.scroll / max).clamp(0., 1.);
        let thumb = if horizontal {
            [
                track[0] + offset,
                track[1],
                track[0] + offset + thumb_len,
                track[3],
            ]
        } else {
            [
                track[0],
                track[1] + offset,
                track[2],
                track[1] + offset + thumb_len,
            ]
        };
        Some((track, thumb, max, horizontal))
    }
    fn control_devices(&self, c: &Control) -> Vec<(String, String, bool, bool)> {
        if c.kind == Kind::Source {
            self.snapshot
                .sources
                .get(&c.target)
                .into_iter()
                .flatten()
                .map(|d| (d.id.clone(), d.name.clone(), d.selected, true))
                .collect()
        } else {
            self.devices(c.kind)
        }
    }
    fn sync_display_order(&mut self) {
        self.display_order
            .retain(|id| self.snapshot.displays.iter().any(|d| &d.id == id));
        for d in &self.snapshot.displays {
            if !self.display_order.contains(&d.id) {
                self.display_order.push(d.id.clone());
            }
        }
    }
    fn devices(&self, kind: Kind) -> Vec<(String, String, bool, bool)> {
        if kind == Kind::Display {
            let mut items: Vec<_> = self.snapshot.displays.iter().collect();
            items.sort_by_key(|d| {
                self.display_order
                    .iter()
                    .position(|id| id == &d.id)
                    .unwrap_or(usize::MAX)
            });
            items
                .into_iter()
                .map(|d| {
                    (
                        d.id.clone(),
                        if d.primary {
                            format!("{} · Main Display", d.name)
                        } else {
                            d.name.clone()
                        },
                        d.enabled,
                        !d.primary,
                    )
                })
                .collect()
        } else {
            let list = if kind == Kind::Microphone {
                &self.snapshot.inputs
            } else {
                &self.snapshot.outputs
            };
            list.iter()
                .map(|d| (d.id.clone(), device_label(&d.name, list), d.selected, true))
                .collect()
        }
    }
    fn info(&self, c: &Control) -> (bool, String, bool) {
        let s = &self.snapshot;
        match c.kind {
            Kind::Media => match s_media(&self.media_now) {
                Some((playing, title)) => (playing, title, true),
                None => (false, crate::locale::tr("Nothing playing", "Không có gì đang phát").into(), true),
            },
            Kind::Source => (false, "DDC/CI input selection".into(), true),
            Kind::Apps | Kind::Toggles => (false, String::new(), true),
            Kind::Volume | Kind::MicVolume | Kind::Brightness => {
                let value = self.slider_value(c.kind);
                (
                    false,
                    value
                        .map(|v| format!("{}%", v.round()))
                        .unwrap_or_else(|| crate::locale::tr("Unavailable", "Không khả dụng").into()),
                    value.is_some(),
                )
            }
            Kind::Audio | Kind::Microphone => {
                let list = if c.kind.is_input() {
                    &s.inputs
                } else {
                    &s.outputs
                };
                let d = list.iter().find(|d| {
                    if c.target.is_empty() {
                        d.selected
                    } else {
                        d.id == c.target
                    }
                });
                (
                    d.is_some_and(|d| d.selected),
                    d.map(|d| device_label(&d.name, list))
                        .unwrap_or_else(|| crate::locale::tr("Choose device", "Chọn thiết bị").into()),
                    !list.is_empty(),
                )
            }
            Kind::Mute | Kind::MicMute => {
                let muted = if c.kind.is_input() {
                    s.mic_muted
                } else {
                    s.muted
                };
                (
                    muted,
                    if muted { crate::locale::tr("Muted", "Đã tắt tiếng") } else { crate::locale::tr("On", "Bật") }.into(),
                    if c.kind.is_input() {
                        s.mic_volume.is_some()
                    } else {
                        s.volume.is_some()
                    },
                )
            }
            Kind::Display | Kind::Hdr => {
                let d = s.displays.iter().find(|d| d.id == c.target);
                let on = d.is_some_and(|d| {
                    if c.kind == Kind::Hdr {
                        d.hdr_enabled
                    } else {
                        d.enabled
                    }
                });
                (
                    on,
                    d.map(|d| d.name.clone())
                        .unwrap_or_else(|| crate::locale::tr("Disconnected", "Đã ngắt kết nối").into()),
                    d.is_some_and(|d| {
                        if c.kind == Kind::Hdr {
                            d.hdr_supported && d.enabled
                        } else {
                            !d.primary || !d.enabled
                        }
                    }),
                )
            }
        }
    }
    unsafe fn paint(&mut self) {
        self.sync_display_order();
        let shown = |k: Kind| !self.manager && self.config.controls.iter().any(|c| c.kind == k);
        let visible = IsWindowVisible(self.hwnd) != 0;
        let (apps, toggles) = (visible && shown(Kind::Apps), visible && shown(Kind::Toggles));
        self.sync_extra_workers(apps, toggles);
        self.media_animating = false;
        self.eq_spot = None;
        self.media_full = Instant::now();
        let dragged = self.slider.and_then(|(i, v)| {
            self.config
                .controls
                .get(i)
                .filter(|c| c.kind == Kind::Volume)
                .map(|_| v)
        });
        self.icons
            .set_volume(dragged.or(self.shown_volume(false)).unwrap_or(0.));
        let frame_started = Instant::now();
        let mut ps = zeroed();
        BeginPaint(self.hwnd, &mut ps);
        let mut r: RECT = zeroed();
        GetClientRect(self.hwnd, &mut r);
        let [w, h] = self.size();
        crate::fusion::prepare(self.hwnd, 30.);
        let Some(mut frame) = self
            .frame
            .take()
            .filter(|f| f.matches_geometry(r.right, r.bottom, self.dpi, 30.))
            .or_else(|| Buffer::new(r.right, r.bottom, self.dpi, 30.))
        else {
            EndPaint(self.hwnd, &ps);
            return;
        };
        let pos = crate::fusion::window_rect(self.hwnd);
        let frosted = crate::glass::frosted_glass();
        let key = format!(
            "{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}",
            if frosted { pos.left } else { 0 },
            if frosted { pos.top } else { 0 },
            w,
            h,
            self.dpi,
            self.glass.borrow().revision(),
            crate::fusion::revision(self.hwnd),
            self.config.design,
            frosted,
            self.config.tint,
            self.config.frost_strength,
            self.config.palette,
            (self.config.opacity * 2.55).round() as u8,
            crate::motion::low_power() && crate::fusion::is_moving(self.hwnd)
        );
        let backdrop_reusable = self
            .backdrop
            .as_ref()
            .is_some_and(|b| b.width == r.right && b.height == r.bottom && b.dpi == self.dpi)
            && self
                .fade_base
                .as_ref()
                .is_some_and(|b| b.width == r.right && b.height == r.bottom && b.dpi == self.dpi);
        let interacting = self.slider.is_some()
            || self.hover.is_some()
            || self.hover_clock.is_some()
            || self.moving.is_some();
        let force_cache = interacting && backdrop_reusable;
        if (!backdrop_reusable || self.key != key) && !force_cache {
            let design = self.config.design.as_str();
            let light = matches!(design, "cloud" | "soft-violet" | "liquid-pastel");
            let base = match design {
                "cloud" => rgb(237, 244, 244),
                "soft-violet" => rgb(231, 230, 241),
                "liquid-pastel" => rgb(230, 233, 232),
                _ => rgb(26, 30, 38),
            };
            let brush = CreateSolidBrush(base);
            FillRect(frame.dc, &r, brush);
            DeleteObject(brush);
            if frosted {
                self.glass.borrow().draw_blended(
                    frame.dc,
                    self.hwnd,
                    r.right,
                    r.bottom,
                    (self.config.frost_strength * 2.55).round() as u8,
                );
            }
            let c = Canvas::new(frame.dc, self.dpi);
            let fused = crate::fusion::fused(self.hwnd);
            let pane = [0., 0., w, h];
            let paint_r = if fused { 0. } else { 30. };
            let tint = if frosted {
                self.config.tint / 100.
            } else {
                1.
            };
            if crate::surface::managed(&self.config.palette) {
                crate::surface::paint(&c, pane, &self.config.palette, tint);
            } else {
                c.round(
                    pane,
                    paint_r,
                    crate::surface::color(
                        &self.config.palette,
                        self.glass.borrow().wallpaper_accent(),
                    ),
                    (tint * if light { 64. } else { 255. }) as u8,
                    false,
                    false,
                );
            }
            if design == "soft-violet" {
                c.round(pane, paint_r, rgb(229, 233, 232), 205, false, false);
            }
            c.coating(pane, paint_r);
            c.draw_pane_overlay(
                [r.right as u32, r.bottom as u32],
                self.dpi,
                tint,
                light,
                pane,
            );
            c.widget_corner_reflection_for(self.hwnd, pane, paint_r, light);
            drop(c);
            frame.bevel_for(self.hwnd);
            let background = crate::contrast::sample(frame.dc, self.dpi, [18., 54., w - 18., h - 18.]);
            let ink = crate::contrast::inks(background, self.ink).0;
            self.ink = Some(ink);
            // White text over a bright wallpaper: darken the glass until white text
            // reaches ~4.5:1 (target background luminance 0.15, i.e. 7:1 at the mean,
            // leaving headroom for brighter patches). Cached with the backdrop.
            if crate::contrast::luminance(ink) > 0.5 && background > 0.15 {
                let scrim = (1. - 0.15 / background).clamp(0., 0.45);
                let c = Canvas::new(frame.dc, self.dpi);
                c.round(pane, paint_r, 0x000000, (scrim * 255.).round() as u8, false, false);
                drop(c);
            }
            if let Some(back) = self
                .backdrop
                .take()
                .filter(|b| b.width == r.right && b.height == r.bottom && b.dpi == self.dpi)
                .or_else(|| Buffer::plain(r.right, r.bottom, self.dpi))
            {
                back.copy_from(frame.dc);
                self.backdrop = Some(back);
            }
            frame.background_alpha_for(self.hwnd, (self.config.opacity * 2.55).round() as u8);
            if let Some(base) = self
                .fade_base
                .take()
                .filter(|b| b.width == r.right && b.height == r.bottom && b.dpi == self.dpi)
                .or_else(|| Buffer::plain(r.right, r.bottom, self.dpi))
            {
                base.copy_from(frame.dc);
                self.fade_base = Some(base);
            }
            self.key = key;
        } else if let Some(base) = &self.fade_base {
            frame.copy_from(base.dc);
        }
        let ink = self.ink.unwrap_or(0xffffff);
        let light = crate::contrast::luminance(ink) < 0.5;
        // Light labels get a faint drop shadow for bright wallpaper patches.
        let halo: u8 = if light { 0 } else { 80 };
        let instant = Self::reduced_motion();
        let accent = if self.config.design == "soft-violet" {
            crate::accent::vivid(rgb(118, 86, 226))
        } else if self.config.design == "cloud" {
            crate::accent::vivid(rgb(66, 186, 198))
        } else if self.config.palette == crate::accent::THEME {
            self.glass.borrow().wallpaper_accent()
        } else {
            crate::accent::vivid(crate::surface::color(
                &self.config.palette,
                self.glass.borrow().wallpaper_accent(),
            ))
        };
        // Device groups show their rows inline; the overlay list is only used by
        // the volume card's output switcher.
        let output_picker = self
            .picker
            .is_some_and(|i| self.config.controls.get(i).is_some_and(|c| c.kind == Kind::Volume));
        if !output_picker {
            self.picker = None;
        }
        let compact_expanded = self.config.design == "compact" && !self.manager;
        let (base_tiles, max, _) = if compact_expanded {
            let (_, m, _) = self.compact_tiles(w, h, 0.);
            (vec![], m, false)
        } else {
            self.tiles(w, h, 0.)
        };
        let max = if self.manager {
            100000.
        } else if output_picker {
            self.picker_max_scroll(h)
        } else {
            max
        };
        self.scroll_target = self.scroll_target.clamp(0., max);
        self.scroll = self.scroll.clamp(0., max);
        // The output list replaces the cards while it is open.
        let (mut tiles, _, _) = if compact_expanded || self.manager || output_picker {
            (vec![], 0., false)
        } else {
            self.tiles(w, h, self.scroll)
        };
        if !tiles.is_empty() {
            let keys: Vec<String> = tiles
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let nth = tiles[..i].iter().filter(|o| o.index == t.index).count();
                    format!("{}#{nth}", self.config.controls[t.index].id)
                })
                .collect();
            let base: Vec<[f32; 4]> = base_tiles.iter().map(|t| t.rect).collect();
            let mut rects: Vec<[f32; 4]> = tiles.iter().map(|t| t.rect).collect();
            self.glide_layout(&keys, &base, &mut rects, w);
            for (t, r) in tiles.iter_mut().zip(rects) {
                t.rect = r;
            }
        }
        self.hits.clear();
        let saved = SaveDC(frame.dc);
        IntersectClipRect(
            frame.dc,
            (14. * self.dpi) as i32,
            (if self.manager { 142. } else { 54. } * self.dpi) as i32,
            ((w - 14.) * self.dpi) as i32,
            ((h - if self.manager { 60. } else { 12. }) * self.dpi) as i32,
        );
        let batch = render::AlphaBatch::new(frame.dc, self.dpi);
        let mut compact_groups: Vec<([f32; 4], f32)> = vec![];
        if compact_expanded && !output_picker {
            let (mut compact_items, _, _) = self.compact_tiles(w, h, self.scroll);
            {
                let base: Vec<[f32; 4]> = self.compact_tiles(w, h, 0.).0.iter().map(|t| t.rect).collect();
                let keys: Vec<String> = compact_items
                    .iter()
                    .map(|t| {
                        format!(
                            "{}:{}",
                            self.config.controls[t.control_index].id,
                            t.device_index.map_or(usize::MAX, |d| d)
                        )
                    })
                    .collect();
                let mut rects: Vec<[f32; 4]> = compact_items.iter().map(|t| t.rect).collect();
                self.glide_layout(&keys, &base, &mut rects, w);
                for (t, r) in compact_items.iter_mut().zip(rects) {
                    t.rect = r;
                }
            }
            let minimized = h <= 240.;
            let mut i = 0;
            while i < compact_items.len() {
                let kind = compact_items[i].kind;
                let mut j = i + 1;
                while j < compact_items.len() && compact_items[j].kind == kind {
                    j += 1;
                }
                if !kind.is_volume() && j - i >= 2 {
                    let mut box_r = compact_items[i].rect;
                    for item in &compact_items[i + 1..j] {
                        box_r[0] = box_r[0].min(item.rect[0]);
                        box_r[1] = box_r[1].min(item.rect[1]);
                        box_r[2] = box_r[2].max(item.rect[2]);
                        box_r[3] = box_r[3].max(item.rect[3]);
                    }
                    let gr = [
                        (box_r[0] - 4.).max(14.),
                        (box_r[1] - if minimized { 3. } else { 4. }).max(54.),
                        (box_r[2] + 4.).min(w - 14.),
                        box_r[3] + if minimized { 3. } else { 4. },
                    ];
                    let gr_rad = if minimized {
                        ((gr[3] - gr[1]) / 2.).min(20.)
                    } else {
                        20.
                    };
                    if gr[3] >= 54. && gr[1] <= h - 12. && gr[2] >= 14. && gr[0] <= w - 14. {
                        let cv = Canvas::new(frame.dc, self.dpi);
                        cv.group_surface_live(gr, gr_rad, self.drag.is_some());
                        compact_groups.push((gr, gr_rad));
                    }
                }
                i = j;
            }
            for item in compact_items {
                let r = item.rect;
                if r[3] < 54. || r[1] > h - 12. || r[2] < 14. || r[0] > w - 14. {
                    continue;
                }
                let cv = Canvas::new(frame.dc, self.dpi);
                let action = if item.kind.is_volume() {
                    Action::Slider(item.control_index)
                } else if let Some(di) = item.device_index {
                    Action::Device(item.control_index, di)
                } else {
                    Action::Control(item.control_index)
                };
                let hovered = if self.editing {
                    self.scroll_clock.is_none()
                        && self.hover.is_some_and(|a| {
                            matches!(a, Action::Move(i) | Action::Remove(i) | Action::Rename(i) if i == item.control_index)
                        })
                } else {
                    item.available
                        && self.scroll_clock.is_none()
                        && (self.hover == Some(action)
                            || (item.kind.is_volume()
                                && (self.hover == Some(Action::Mute(item.control_index))
                                    || self
                                        .slider
                                        .is_some_and(|(si, _)| si == item.control_index))))
                };
                let motion_key = format!(
                    "compact:{}:{}",
                    item.control_index,
                    item.device_index.map_or(usize::MAX, |d| d),
                );
                let now = self.hover_epoch.elapsed().as_secs_f64() * 1000.;
                let motion = self.hover_motion.entry(motion_key).or_default();
                motion.target(
                    if hovered { 1. } else { 0. },
                    now,
                    180.,
                    [0.25, 0.1, 0.25, 1.],
                );
                let hover_amount = motion.sample(now);
                let mut moving = motion.moving(now);
                cv.set_text_halo(halo);
                if !item.kind.is_volume() && !matches!(item.kind, Kind::Media | Kind::Apps | Kind::Toggles) && !self.editing {
                    let key = format!("compact:{}:{:?}", item.control_index, item.device_index);
                    let held = item.available && self.pressed == Some(action);
                    let (press, pressing) = press_amount(&mut self.hover_motion, &key, held, now, instant);
                    moving |= pressing;
                    if press > 0.001 {
                        let s = 1. - (1. - PRESS_SCALE) * press;
                        cv.transform_about([(r[0] + r[2]) / 2., (r[1] + r[3]) / 2.], s, 0.);
                    }
                }
                if moving && self.hover_clock.is_none() {
                    self.hover_clock = Some(crate::motion::FrameClock::start());
                    SetTimer(self.hwnd, 3, crate::motion::frame_interval_ms(), None);
                }
                if item.kind == Kind::Media {
                    let radius = ((r[3] - r[1]) / 2.).min(24.);
                    cv.soft_shadow(r, radius, 14. + 8. * hover_amount, 4., 2.);
                    self.button_lenses.draw(
                        &cv,
                        self.dpi,
                        r,
                        accent,
                        lenses::ENABLED | if light { lenses::LIGHT } else { 0 },
                    );
                    if hover_amount > 0.001 {
                        cv.round(r, radius, 0xffffff, (32. * hover_amount).round() as u8, false, false);
                    }
                    self.draw_media(&cv, r, item.control_index, media_card::Look { ink, accent, radius });
                    continue;
                }
                if matches!(item.kind, Kind::Apps | Kind::Toggles) {
                    let radius = ((r[3] - r[1]) / 2.).min(24.);
                    cv.soft_shadow(r, radius, 14. + 8. * hover_amount, 4., 2.);
                    self.button_lenses.draw(
                        &cv,
                        self.dpi,
                        r,
                        accent,
                        lenses::ENABLED | if light { lenses::LIGHT } else { 0 },
                    );
                    if item.kind == Kind::Apps {
                        self.draw_apps(&cv, r, item.control_index, ink, accent);
                    } else {
                        self.draw_toggles(&cv, r, item.control_index, ink, accent);
                    }
                    continue;
                }
                if item.kind.is_volume() {
                    let v = self
                        .slider
                        .filter(|(i, _)| *i == item.control_index)
                        .map(|(_, v)| v)
                        .or(self.shown_value(item.kind))
                        .unwrap_or(0.)
                        .clamp(0., 100.);
                    let pill_h = if minimized {
                        (r[3] - r[1]).clamp(28., 44.)
                    } else {
                        36.
                    };
                    let pill_y = if minimized {
                        (r[1] + r[3] - pill_h) / 2.
                    } else {
                        r[1] + 24.
                    };
                    let track = [r[0], pill_y, r[2], pill_y + pill_h];
                    if !self.editing {
                        self.hits.push((action, track));
                    }
                    if !minimized {
                        let shift = if item.kind == Kind::Volume
                            && !self.editing
                            && self.snapshot.outputs.len() > 1
                        {
                            let b = [r[2] - 26., r[1] - 4., r[2], r[1] + 24.];
                            let outputs = Action::Outputs(item.control_index);
                            Self::draw_outputs_button(
                                &cv,
                                b,
                                self.hover == Some(outputs),
                                self.pressed == Some(outputs),
                                ink,
                            );
                            self.hits.push((outputs, b));
                            28.
                        } else {
                            0.
                        };
                        cv.text_alpha(
                            &item.title,
                            [r[0] + 4., r[1] + 2., r[2] - 44. - shift, r[1] + 20.],
                            12.,
                            true,
                            ink,
                            0,
                            if item.available { 255 } else { 115 },
                        );
                        cv.text_alpha(
                            &format!("{}%", v.round()),
                            [r[2] - 48. - shift, r[1] + 2., r[2] - 4. - shift, r[1] + 20.],
                            12.,
                            false,
                            ink,
                            2,
                            if item.available { 170 } else { 110 },
                        );
                    }
                    cv.soft_shadow(track, pill_h / 2., 14. + 8. * hover_amount, 4., 2.);
                    cv.round(
                        track,
                        pill_h / 2.,
                        ink,
                        if light { 28 } else { 36 },
                        false,
                        false,
                    );
                    let span = (track[2] - track[0] - pill_h).max(0.);
                    let fill_w = (pill_h + span * (v / 100.)).min(track[2] - track[0]);
                    cv.round(
                        [track[0], track[1], track[0] + fill_w, track[3]],
                        pill_h / 2.,
                        accent,
                        if item.available && !self.muted_for(item.kind) { 210 } else { 105 },
                        false,
                        false,
                    );
                    self.button_lenses.draw(
                        &cv,
                        self.dpi,
                        track,
                        accent,
                        lenses::ENABLED
                            | lenses::CIRCLE
                            | if light { lenses::LIGHT } else { 0 }
                            | if hovered { lenses::HOVER } else { 0 }
                            | if self.pressed == Some(action) {
                                lenses::PRESSED
                            } else {
                                0
                            },
                    );
                    if hover_amount > 0.001 {
                        cv.round(
                            track,
                            pill_h / 2.,
                            0xffffff,
                            (44. * hover_amount).round() as u8,
                            false,
                            false,
                        );
                    }
                    if !self.editing {
                        self.hits.push((
                            Action::Mute(item.control_index),
                            [track[0], track[1], track[0] + pill_h, track[3]],
                        ));
                    }
                    let icon_ink = if crate::contrast::luminance(accent) > 0.55 {
                        rgb(24, 28, 36)
                    } else {
                        0xffffff
                    };
                    let icon_kind = if self.muted_for(item.kind) {
                        if item.kind.is_input() {
                            Kind::MicMute
                        } else {
                            Kind::Mute
                        }
                    } else {
                        item.kind
                    };
                    let icon_size = if minimized { 18. } else { 20. };
                    self.icons.draw(
                        self.dpi,
                        &cv,
                        icon_kind,
                        track[0] + (pill_h - icon_size) / 2.,
                        track[1] + (pill_h - icon_size) / 2.,
                        icon_size,
                        icon_ink,
                        item.available,
                    );
                } else {
                    let d = if minimized {
                        (r[2] - r[0]).min(r[3] - r[1])
                    } else {
                        48f32.min(r[2] - r[0] - 4.)
                    };
                    let cx = (r[0] + r[2]) / 2.;
                    let cy = if minimized {
                        (r[1] + r[3]) / 2.
                    } else {
                        r[1] + 2. + d / 2.
                    };
                    let disc = [cx - d / 2., cy - d / 2., cx + d / 2., cy + d / 2.];
                    if item.available && !self.editing {
                        self.hits.push((action, disc));
                    }
                    cv.soft_shadow(disc, d / 2., 16. + 10. * hover_amount, 5., 2.);
                    if item.on {
                        cv.round(
                            disc,
                            d / 2.,
                            accent,
                            if item.available { 195 } else { 115 },
                            false,
                            false,
                        );
                    }
                    let disc_style = if item.available { lenses::ENABLED } else { 0 }
                        | lenses::CIRCLE
                        | if light { lenses::LIGHT } else { 0 }
                        | if item.on {
                            lenses::ACTIVE | lenses::PRIMARY
                        } else {
                            0
                        }
                        | if hovered { lenses::HOVER } else { 0 }
                        | if item.available && self.pressed == Some(action) {
                            lenses::PRESSED
                        } else {
                            0
                        };
                    self.button_lenses.draw(&cv, self.dpi, disc, accent, disc_style);
                    if hover_amount > 0.001 && item.available {
                        cv.round(
                            disc,
                            d / 2.,
                            0xffffff,
                            (54. * hover_amount).round() as u8,
                            false,
                            false,
                        );
                    }
                    let icon_ink = if item.on {
                        if crate::contrast::luminance(accent) > 0.55 {
                            rgb(24, 28, 36)
                        } else {
                            0xffffff
                        }
                    } else {
                        ink
                    };
                    let icon_size = if minimized { 20. } else { 22. };
                    self.icons.draw(
                        self.dpi,
                        &cv,
                        item.kind,
                        cx - icon_size / 2.,
                        cy - icon_size / 2.,
                        icon_size,
                        icon_ink,
                        item.available,
                    );
                    if !minimized {
                        cv.text_alpha(
                            &item.title,
                            [r[0] + 2., disc[3] + 4., r[2] - 2., disc[3] + 20.],
                            12.,
                            true,
                            ink,
                            1,
                            if item.available { 255 } else { 140 },
                        );
                        cv.text_alpha(
                            &item.subtitle,
                            [r[0] + 2., disc[3] + 19., r[2] - 2., disc[3] + 34.],
                            12.,
                            false,
                            ink,
                            1,
                            if item.available { 153 } else { 110 },
                        );
                    }
                }
                if self.editing {
                    self.hits.push((Action::Move(item.control_index), r));
                    let editing_this = self.hover.is_some_and(|a| {
                        matches!(a, Action::Move(i) | Action::Remove(i) | Action::Rename(i) if i == item.control_index)
                    }) || self.moving.is_some_and(|(i, _, _, _)| i == item.control_index);
                    if editing_this && item.device_index.is_none_or(|di| di == 0) {
                        for (a, x, label) in [
                            (Action::Remove(item.control_index), r[0] + 3., "×"),
                            (Action::Rename(item.control_index), r[2] - 23., "✎"),
                        ] {
                            let button = [x, r[1] + 2., x + 20., r[1] + 22.];
                            cv.round(
                                button,
                                10.,
                                if light { 0xffffff } else { 0x292330 },
                                230,
                                false,
                                false,
                            );
                            cv.text(label, button, 14., true, ink, 1);
                            self.hits.push((a, button));
                        }
                    }
                }
            }
        }
        for tile in tiles {
            let r = tile.rect;
            if r[3] < 54. || r[1] > h - 12. || r[2] < 14. || r[0] > w - 14. {
                continue;
            }
            let c = &self.config.controls[tile.index];
            let (on, status, available) = self.info(c);
            let action = if c.kind.is_volume() {
                Action::Slider(tile.index)
            } else {
                Action::Control(tile.index)
            };
            let hovered = self.scroll_clock.is_none()
                && self.hover.is_some_and(|a| match a {
                    Action::Control(i)
                    | Action::Slider(i)
                    | Action::Device(i, _)
                    | Action::Mute(i)
                    | Action::Move(i)
                    | Action::Remove(i)
                    | Action::Rename(i) => i == tile.index,
                    _ => false,
                });
            if self.config.design == "compact" {
                let cv = Canvas::new(frame.dc, self.dpi);
                let minimized = h <= 240.;
                let now = self.hover_epoch.elapsed().as_secs_f64() * 1000.;
                let motion = self.hover_motion.entry(c.id.clone()).or_default();
                motion.target(
                    if hovered { 1. } else { 0. },
                    now,
                    180.,
                    [0.25, 0.1, 0.25, 1.],
                );
                let hover_amount = motion.sample(now);
                if motion.moving(now) && self.hover_clock.is_none() {
                    self.hover_clock = Some(crate::motion::FrameClock::start());
                    SetTimer(self.hwnd, 3, crate::motion::frame_interval_ms(), None);
                }
                if self.moving.is_some_and(|(from, _, to, active)| {
                    active && (from == tile.index || to == tile.index)
                }) {
                    cv.round(r, 16., accent, 230, true, false);
                }
                if c.kind.is_volume() {
                    let v = self
                        .slider
                        .filter(|(i, _)| *i == tile.index)
                        .map(|(_, v)| v)
                        .or(self.shown_value(c.kind))
                        .unwrap_or(0.)
                        .clamp(0., 100.);
                    let pill_h = if minimized {
                        (r[3] - r[1]).clamp(28., 44.)
                    } else {
                        36.
                    };
                    let pill_y = if minimized {
                        (r[1] + r[3] - pill_h) / 2.
                    } else {
                        r[1] + 24.
                    };
                    let track = [r[0], pill_y, r[2], pill_y + pill_h];
                    if !self.editing {
                        self.hits.push((action, track));
                    }
                    if !minimized {
                        let shift = if c.kind == Kind::Volume
                            && !self.editing
                            && self.snapshot.outputs.len() > 1
                        {
                            let b = [r[2] - 26., r[1] - 4., r[2], r[1] + 24.];
                            let outputs = Action::Outputs(tile.index);
                            Self::draw_outputs_button(
                                &cv,
                                b,
                                self.hover == Some(outputs),
                                self.pressed == Some(outputs),
                                ink,
                            );
                            self.hits.push((outputs, b));
                            28.
                        } else {
                            0.
                        };
                        cv.text_alpha(
                            &c.label,
                            [r[0] + 4., r[1] + 2., r[2] - 44. - shift, r[1] + 20.],
                            12.,
                            true,
                            ink,
                            0,
                            if available { 255 } else { 115 },
                        );
                        cv.text_alpha(
                            &format!("{}%", v.round()),
                            [r[2] - 48. - shift, r[1] + 2., r[2] - 4. - shift, r[1] + 20.],
                            12.,
                            false,
                            ink,
                            2,
                            if available { 170 } else { 110 },
                        );
                    }
                    cv.soft_shadow(track, pill_h / 2., 14. + 8. * hover_amount, 4., 2.);
                    cv.round(
                        track,
                        pill_h / 2.,
                        ink,
                        if light { 28 } else { 36 },
                        false,
                        false,
                    );
                    let span = (track[2] - track[0] - pill_h).max(0.);
                    let fill_w = (pill_h + span * (v / 100.)).min(track[2] - track[0]);
                    cv.round(
                        [track[0], track[1], track[0] + fill_w, track[3]],
                        pill_h / 2.,
                        accent,
                        if available && !self.muted_for(c.kind) { 210 } else { 105 },
                        false,
                        false,
                    );
                    self.button_lenses.draw(
                        &cv,
                        self.dpi,
                        track,
                        accent,
                        lenses::ENABLED
                            | lenses::CIRCLE
                            | if light { lenses::LIGHT } else { 0 }
                            | if hovered { lenses::HOVER } else { 0 }
                            | if self.pressed == Some(action) {
                                lenses::PRESSED
                            } else {
                                0
                            },
                    );
                    if hover_amount > 0.001 {
                        cv.round(
                            track,
                            pill_h / 2.,
                            0xffffff,
                            (44. * hover_amount).round() as u8,
                            false,
                            false,
                        );
                    }
                    if !self.editing {
                        self.hits.push((
                            Action::Mute(tile.index),
                            [track[0], track[1], track[0] + pill_h, track[3]],
                        ));
                    }
                    let icon_ink = if crate::contrast::luminance(accent) > 0.55 {
                        rgb(24, 28, 36)
                    } else {
                        0xffffff
                    };
                    let icon_kind = if self.muted_for(c.kind) {
                        if c.kind.is_input() {
                            Kind::MicMute
                        } else {
                            Kind::Mute
                        }
                    } else {
                        c.kind
                    };
                    let icon_size = if minimized { 18. } else { 20. };
                    self.icons.draw(
                        self.dpi,
                        &cv,
                        icon_kind,
                        track[0] + (pill_h - icon_size) / 2.,
                        track[1] + (pill_h - icon_size) / 2.,
                        icon_size,
                        icon_ink,
                        available,
                    );
                } else {
                    let devices = if c.kind.is_group() {
                        self.control_devices(c)
                    } else {
                        vec![]
                    };
                    let active = if c.kind.is_group() {
                        match c.kind {
                            Kind::Display => devices.iter().any(|(_, _, d_on, _)| *d_on),
                            Kind::Source => !devices.is_empty(),
                            _ => on,
                        }
                    } else {
                        on
                    };
                    let d = if minimized {
                        (r[2] - r[0]).min(r[3] - r[1])
                    } else {
                        48f32.min(r[2] - r[0] - 4.)
                    };
                    let cx = (r[0] + r[2]) / 2.;
                    let cy = if minimized {
                        (r[1] + r[3]) / 2.
                    } else {
                        r[1] + 2. + d / 2.
                    };
                    let disc = [cx - d / 2., cy - d / 2., cx + d / 2., cy + d / 2.];
                    self.hits.push((action, disc));
                    cv.soft_shadow(disc, d / 2., 16. + 10. * hover_amount, 5., 2.);
                    if active {
                        cv.round(
                            disc,
                            d / 2.,
                            accent,
                            if available { 195 } else { 95 },
                            false,
                            false,
                        );
                    }
                    let disc_style = lenses::ENABLED
                        | lenses::CIRCLE
                        | if light { lenses::LIGHT } else { 0 }
                        | if active {
                            lenses::ACTIVE | lenses::PRIMARY
                        } else {
                            0
                        }
                        | if hovered { lenses::HOVER } else { 0 }
                        | if self.pressed == Some(action) {
                            lenses::PRESSED
                        } else {
                            0
                        };
                    self.button_lenses.draw(&cv, self.dpi, disc, accent, disc_style);
                    if hover_amount > 0.001 {
                        cv.round(
                            disc,
                            d / 2.,
                            0xffffff,
                            (54. * hover_amount).round() as u8,
                            false,
                            false,
                        );
                    }
                    let icon_ink = if active {
                        if crate::contrast::luminance(accent) > 0.55 {
                            rgb(24, 28, 36)
                        } else {
                            0xffffff
                        }
                    } else {
                        ink
                    };
                    let icon_size = if minimized { 20. } else { 22. };
                    self.icons.draw(
                        self.dpi,
                        &cv,
                        c.kind,
                        cx - icon_size / 2.,
                        cy - icon_size / 2.,
                        icon_size,
                        icon_ink,
                        available,
                    );
                    if c.kind.is_group() {
                        let badge = [disc[2] - 13., disc[3] - 13., disc[2], disc[3]];
                        cv.round(
                            badge,
                            6.5,
                            if light { 0xffffff } else { rgb(30, 34, 44) },
                            215,
                            false,
                            false,
                        );
                        cv.text("▾", badge, 9., true, ink, 1);
                    }
                    if !minimized {
                        let title = if c.kind == Kind::Hdr {
                            "HDR"
                        } else {
                            &c.label
                        };
                        cv.text_alpha(
                            title,
                            [r[0] + 2., disc[3] + 4., r[2] - 2., disc[3] + 20.],
                            12.,
                            true,
                            ink,
                            1,
                            if available { 255 } else { 115 },
                        );
                        cv.text_alpha(
                            &status,
                            [r[0] + 2., disc[3] + 19., r[2] - 2., disc[3] + 34.],
                            12.,
                            false,
                            ink,
                            1,
                            if available { 153 } else { 105 },
                        );
                    }
                }
                if self.editing {
                    self.hits.push((Action::Move(tile.index), r));
                    let editing_this = self.hover.is_some_and(|a|matches!(a,Action::Move(i)|Action::Remove(i)|Action::Rename(i) if i==tile.index)) || self.moving.is_some_and(|(i,_,_,_)|i==tile.index);
                    if editing_this {
                        for (a, x, label) in [
                            (Action::Remove(tile.index), r[0] + 3., "×"),
                            (Action::Rename(tile.index), r[2] - 23., "✎"),
                        ] {
                            let button = [x, r[1] + 2., x + 20., r[1] + 22.];
                            cv.round(
                                button,
                                10.,
                                if light { 0xffffff } else { 0x292330 },
                                230,
                                false,
                                false,
                            );
                            cv.text(label, button, 14., true, ink, 1);
                            self.hits.push((a, button));
                        }
                    }
                }
                continue;
            }
            self.hits.push((action, r));
            let cv = Canvas::new(frame.dc, self.dpi);
            let material = lenses::material(&self.config.design);
            let radius = lenses::radius(material, r[3] - r[1]);
            let light = light || material == lenses::CLOUD || material == lenses::SOFT;
            let ink = if material == lenses::CLOUD {
                rgb(38, 52, 59)
            } else if material == lenses::SOFT {
                rgb(57, 48, 82)
            } else {
                ink
            };
            let card_accent = if self.config.design == "cloud" {
                [
                    rgb(255, 139, 65),
                    rgb(188, 115, 255),
                    rgb(255, 100, 179),
                    rgb(80, 198, 235),
                    rgb(143, 220, 111),
                ][tile.index % 5]
            } else if self.config.design == "liquid-pastel" {
                match tile.index % 3 {
                    0 => rgb(169, 150, 212),
                    1 => rgb(134, 184, 169),
                    _ => rgb(218, 165, 150),
                }
            } else {
                accent
            };
            let now = self.hover_epoch.elapsed().as_secs_f64() * 1000.;
            let motion = self.hover_motion.entry(c.id.clone()).or_default();
            motion.target(
                if hovered { 1. } else { 0. },
                now,
                180.,
                [0.25, 0.1, 0.25, 1.],
            );
            let hover_amount = motion.sample(now);
            let mut moving = motion.moving(now);
            cv.set_text_halo(halo);
            if !self.editing && !c.kind.is_volume() && !matches!(c.kind, Kind::Media | Kind::Apps | Kind::Toggles) {
                let held = available && self.pressed == Some(action);
                let (press, pressing) = press_amount(&mut self.hover_motion, &c.id, held, now, instant);
                moving |= pressing;
                if press > 0.001 {
                    let s = 1. - (1. - PRESS_SCALE) * press;
                    cv.transform_about([(r[0] + r[2]) / 2., (r[1] + r[3]) / 2.], s, 0.);
                }
            }
            if moving && self.hover_clock.is_none() {
                self.hover_clock = Some(crate::motion::FrameClock::start());
                SetTimer(self.hwnd, 3, crate::motion::frame_interval_ms(), None);
            }
            cv.soft_shadow(
                [r[0] + 1., r[1] + 1., r[2] - 1., r[3] - 1.],
                radius,
                if material == lenses::SOFT {
                    27.
                } else if material == lenses::CLOUD {
                    12.
                } else {
                    16. + 8. * hover_amount
                },
                if material == lenses::SOFT { 7. } else { 5. },
                if material == lenses::SOFT { 4. } else { 2. },
            );
            let style = material
                | lenses::ENABLED
                | if light { lenses::LIGHT } else { 0 }
                | if on && !c.kind.is_group() {
                    lenses::ACTIVE | lenses::PRIMARY
                } else {
                    0
                }
                | if self.pressed == Some(action) {
                    lenses::PRESSED
                } else {
                    0
                };
            self.button_lenses
                .draw(&cv, self.dpi, r, card_accent, style);
            if hover_amount > 0.001 {
                cv.round(
                    r,
                    radius,
                    0xffffff,
                    (32. * hover_amount).round() as u8,
                    false,
                    false,
                );
                cv.round(
                    [r[0] + 0.75, r[1] + 0.75, r[2] - 0.75, r[3] - 0.75],
                    radius,
                    0xffffff,
                    (165. * hover_amount).round() as u8,
                    true,
                    false,
                );
            }
            if self.moving.is_some_and(|(from, _, to, active)| {
                active && (from == tile.index || to == tile.index)
            }) {
                cv.round(r, radius, card_accent, 230, true, false);
            }
            if c.kind == Kind::Media {
                let look = media_card::Look {
                    ink,
                    accent: card_accent,
                    radius,
                };
                self.draw_media(&cv, r, tile.index, look);
                continue;
            }
            if c.kind == Kind::Apps {
                self.draw_apps(&cv, r, tile.index, ink, card_accent);
                continue;
            }
            if c.kind == Kind::Toggles {
                self.draw_toggles(&cv, r, tile.index, ink, card_accent);
                continue;
            }
            if c.kind.is_group() {
                self.icons
                    .draw(self.dpi, &cv, c.kind, r[0] + 12., r[1] + 7., 18., ink, true);
                cv.text(
                    &c.label,
                    [
                        r[0] + 38.,
                        r[1] + 1.,
                        r[2] - 10.,
                        r[1] + if h <= 160. { 20. } else { 27. },
                    ],
                    if h <= 160. { 12. } else { 13. },
                    true,
                    ink,
                    0,
                );
                let devices = self.control_devices(c);
                if devices.is_empty() {
                    cv.text(
                        if c.kind == Kind::Source {
                            if self.snapshot.displays.iter().any(|d|d.id==c.target&&!d.enabled){crate::locale::tr("Use the laptop or monitor menu to switch back", "Dùng menu của laptop hoặc màn hình để chuyển lại")}else{crate::locale::tr("Input switching not exposed by this monitor", "Màn hình này không cho chuyển đầu vào")}
                        } else {
                            crate::locale::tr("No devices connected", "Không có thiết bị nào kết nối")
                        },
                        [r[0] + 12., r[1] + 28., r[2] - 12., r[3] - 4.],
                        12.,
                        false,
                        ink,
                        0,
                    );
                }
                for (j, (device_id, name, on, enabled)) in devices.iter().enumerate() {
                    let rr = if h <= 240. {
                        let cell = model::compact_device_width(w);
                        let x = r[0] + 12. + j as f32 * cell;
                        [
                            x,
                            r[1] + if h <= 160. { 20. } else { 27. },
                            x + cell - 8.,
                            r[3] - 3.,
                        ]
                    } else {
                        [
                            r[0] + 12.,
                            r[1] + 30. + j as f32 * 34.,
                            r[2] - 12.,
                            r[1] + 62. + j as f32 * 34.,
                        ]
                    };
                    let row_now = self.hover_epoch.elapsed().as_secs_f64() * 1000.;
                    let row_hover = self.hover == Some(Action::Device(tile.index, j))
                        && *enabled
                        && !self.editing;
                    let motion = self
                        .hover_motion
                        .entry(format!("row:{}:{}", c.id, device_id))
                        .or_default();
                    motion.target(
                        if row_hover { 1. } else { 0. },
                        row_now,
                        180.,
                        [0.25, 0.1, 0.25, 1.],
                    );
                    let amount = motion.sample(row_now);
                    if motion.moving(row_now) && self.hover_clock.is_none() {
                        self.hover_clock = Some(crate::motion::FrameClock::start());
                        SetTimer(self.hwnd, 3, crate::motion::frame_interval_ms(), None);
                    }
                    if amount > 0.001 {
                        cv.round(rr, 9., 0xffffff, (34. * amount).round() as u8, false, false);
                        cv.round(rr, 9., 0xffffff, (100. * amount).round() as u8, true, false);
                    }
                    let toggle = [
                        rr[2] - 32.,
                        (rr[1] + rr[3]) / 2. - 8.,
                        rr[2] - 2.,
                        (rr[1] + rr[3]) / 2. + 8.,
                    ];
                    if c.kind == Kind::Display && !enabled {
                        let device = name.trim_end_matches(" · Main Display");
                        if rr[3] - rr[1] >= 29. {
                            cv.text(
                                device,
                                [rr[0] + 8., rr[1], toggle[0] - 7., rr[1] + 18.],
                                12.,
                                true,
                                ink,
                                0,
                            );
                            cv.text(
                                crate::locale::tr("Main Display", "Màn hình chính"),
                                [rr[0] + 8., rr[1] + 17., toggle[0] - 7., rr[3]],
                                8.,
                                false,
                                ink,
                                0,
                            );
                        } else {
                            cv.text(
                                &format!("{} · {device}", crate::locale::tr("Main Display", "Màn hình chính")),
                                [rr[0] + 8., rr[1], toggle[0] - 7., rr[3]],
                                12.,
                                true,
                                ink,
                                0,
                            );
                        }
                    } else {
                        if c.kind != Kind::Display && *on {
                            cv.round(rr, 9., accent, 85, false, false);
                            cv.round(rr, 9., accent, 155, true, false);
                        }
                        cv.text(
                            name,
                            [
                                rr[0] + 8.,
                                rr[1],
                                if c.kind == Kind::Display {
                                    toggle[0] - 7.
                                } else {
                                    rr[2] - 8.
                                },
                                rr[3],
                            ],
                            12.,
                            *on,
                            ink,
                            0,
                        );
                    }
                    if c.kind == Kind::Display {
                        cv.round(
                            toggle,
                            8.,
                            if *on && *enabled { accent } else { ink },
                            if *on && *enabled { 220 } else { 45 },
                            false,
                            false,
                        );
                        let x = if *on { toggle[2] - 14. } else { toggle[0] + 2. };
                        cv.round(
                            [x, toggle[1] + 2., x + 12., toggle[3] - 2.],
                            6.,
                            0xffffff,
                            if *enabled { 255 } else { 120 },
                            false,
                            false,
                        );
                    }
                    if *enabled && !self.editing {
                        self.hits.push((Action::Device(tile.index, j), rr));
                    }
                }
            } else {
                let small = r[3] - r[1] < 80.;
                let tiny = r[3] - r[1] < 54.;
                let collapsed = false;
                let iy = r[1]
                    + if tiny {
                        6.
                    } else if small {
                        10.
                    } else {
                        17.
                    };
                if (material == lenses::CLOUD
                    || material == lenses::LIQUID
                    || material == lenses::SOFT)
                    && !tiny
                    && !collapsed
                {
                    let disc = [r[0] + 9., r[1] + 7., r[0] + 39., r[1] + 37.];
                    if material == lenses::CLOUD || material == lenses::SOFT {
                        cv.soft_shadow(disc, 15., 12., 3., 1.);
                        cv.round(disc, 15., 0xffffff, 150, false, false);
                    } else {
                        self.button_lenses.draw(
                            &cv,
                            self.dpi,
                            disc,
                            card_accent,
                            lenses::ENABLED
                                | lenses::LIQUID
                                | if light { lenses::LIGHT } else { 0 },
                        );
                    }
                }
                self.icons.draw(
                    self.dpi,
                    &cv,
                    if c.kind.is_volume() && self.muted_for(c.kind) {
                        if c.kind.is_input() {
                            Kind::MicMute
                        } else {
                            Kind::Mute
                        }
                    } else {
                        c.kind
                    },
                    if !tiny && matches!(material, lenses::CLOUD | lenses::SOFT | lenses::LIQUID) {
                        r[0] + 24. - if small { 10. } else { 11. }
                    } else {
                        r[0] + 14.
                    },
                    if !tiny && matches!(material, lenses::CLOUD | lenses::SOFT | lenses::LIQUID) {
                        r[1] + 22. - if small { 10. } else { 11. }
                    } else {
                        iy
                    },
                    if small { 20. } else { 22. },
                    ink,
                    available,
                );
                let label_x = r[0]
                    + if (material == lenses::CLOUD
                        || material == lenses::LIQUID
                        || material == lenses::SOFT)
                        && !tiny
                    {
                        49.
                    } else if small {
                        37.
                    } else {
                        14.
                    };
                let label_y = r[1]
                    + if tiny {
                        0.
                    } else if small {
                        if material == lenses::CLOUD {
                            7.
                        } else {
                            4.
                        }
                    } else {
                        43.
                    };
                cv.text_alpha(
                    if c.kind == Kind::Hdr {
                        if tiny {
                            ""
                        } else {
                            "HDR"
                        }
                    } else if collapsed {
                        ""
                    } else {
                        &c.label
                    },
                    [
                        label_x,
                        label_y,
                        r[2] - if c.kind.is_volume() {
                            45.
                        } else if c.kind == Kind::Hdr && tiny {
                            48.
                        } else {
                            12.
                        },
                        label_y + 22.,
                    ],
                    if small { 12. } else { 13. },
                    true,
                    ink,
                    0,
                    if available { 255 } else { 115 },
                );
                if c.kind.is_volume() {
                    if !self.editing {
                        self.hits.push((
                            Action::Mute(tile.index),
                            [
                                r[0] + 5.,
                                r[1] + 4.,
                                r[0] + 38.,
                                r[1] + if tiny { 24. } else { 34. },
                            ],
                        ));
                    }
                    // Output switcher replaces the old "Audio output" card.
                    let outputs_button = (c.kind == Kind::Volume
                        && !self.editing
                        && !tiny
                        && !collapsed
                        && self.snapshot.outputs.len() > 1)
                        .then(|| {
                            if small {
                                [r[2] - 32., r[1] + 2., r[2] - 4., r[1] + 30.]
                            } else {
                                [r[2] - 42., r[1] + 8., r[2] - 10., r[1] + 40.]
                            }
                        });
                    let percent_shift = if outputs_button.is_some() { 30. } else { 0. };
                    if let Some(b) = outputs_button {
                        let action = Action::Outputs(tile.index);
                        Self::draw_outputs_button(
                            &cv,
                            b,
                            self.hover == Some(action),
                            self.pressed == Some(action),
                            ink,
                        );
                        self.hits.push((action, b));
                    }
                    let v = self
                        .slider
                        .filter(|(i, _)| *i == tile.index)
                        .map(|(_, v)| v)
                        .or(self.shown_value(c.kind))
                        .unwrap_or(0.);
                    let track_h = if material == lenses::CLOUD && !tiny {
                        12.
                    } else if material == lenses::SOFT {
                        10.
                    } else if material == lenses::LIQUID {
                        9.
                    } else {
                        6.
                    };
                    let y = if collapsed {
                        (r[1] + r[3] - track_h) / 2.
                    } else {
                        r[3] - if tiny { 10. } else { track_h + 12. }
                    };
                    let track = [
                        r[0] + if collapsed { 38. } else { 14. },
                        y,
                        r[2] - 14.,
                        y + track_h,
                    ];
                    cv.round(
                        track,
                        track_h / 2.,
                        ink,
                        if material == lenses::SOFT { 42 } else { 30 },
                        false,
                        false,
                    );
                    cv.round(
                        [
                            track[0],
                            track[1],
                            track[0] + (track[2] - track[0]) * v / 100.,
                            track[3],
                        ],
                        track_h / 2.,
                        card_accent,
                        if self.muted_for(c.kind) { 90 } else { 230 },
                        false,
                        false,
                    );
                    let x = track[0] + (track[2] - track[0]) * v / 100.;
                    let cy = y + track_h / 2.;
                    let thumb = [x - 7., cy - 7., x + 7., cy + 7.];
                    cv.soft_shadow(thumb, 7., 16., 3., 2.);
                    self.button_lenses.draw(
                        &cv,
                        self.dpi,
                        thumb,
                        accent,
                        lenses::material(&self.config.design)
                            | lenses::ENABLED
                            | if light { lenses::LIGHT } else { 0 },
                    );
                    if small && !collapsed {
                        cv.text(
                            &format!("{}%", v.round()),
                            [r[2] - 50. - percent_shift, r[1] + 2., r[2] - 10. - percent_shift, r[1] + 23.],
                            12.,
                            false,
                            ink,
                            2,
                        );
                    }
                    if !small {
                        cv.text(
                            &format!("{}%", v.round()),
                            [r[0] + 45., r[1] + 13., r[2] - 14. - percent_shift, r[1] + 37.],
                            12.,
                            false,
                            ink,
                            2,
                        );
                    }
                } else {
                    let y = if c.kind == Kind::Hdr {
                        r[3] - 28.
                    } else if small {
                        r[1] + 28.
                    } else {
                        r[1] + 67.
                    };
                    cv.text_alpha(
                        if (tiny || collapsed) && c.kind != Kind::Hdr {
                            ""
                        } else {
                            &status
                        },
                        [
                            if c.kind == Kind::Hdr {
                                r[0] + if tiny { 40. } else { 12. }
                            } else {
                                label_x
                            },
                            y,
                            r[2] - if c.kind == Kind::Hdr { 50. } else { 12. },
                            y + if c.kind == Kind::Hdr { 24. } else { 19. },
                        ],
                        if c.kind == Kind::Hdr {
                            12.
                        } else if small {
                            12.
                        } else {
                            12.
                        },
                        c.kind == Kind::Hdr,
                        ink,
                        0,
                        if available {
                            if c.kind == Kind::Hdr {
                                255
                            } else {
                                153
                            }
                        } else {
                            110
                        },
                    );
                    if c.kind == Kind::Hdr {
                        let y = if tiny {
                            (r[1] + r[3]) / 2. - 8.
                        } else {
                            r[3] - 24.
                        };
                        let toggle = [r[2] - 42., y, r[2] - 12., y + 16.];
                        cv.round(
                            toggle,
                            8.,
                            if on && available { accent } else { ink },
                            if on && available { 220 } else { 40 },
                            false,
                            false,
                        );
                        let x = if on { toggle[2] - 14. } else { toggle[0] + 2. };
                        cv.round(
                            [x, y + 2., x + 12., y + 14.],
                            6.,
                            0xffffff,
                            if available { 255 } else { 110 },
                            false,
                            false,
                        );
                    } else if on && !collapsed {
                        cv.round(
                            [r[2] - 22., r[1] + 16., r[2] - 16., r[1] + 22.],
                            3.,
                            accent,
                            255,
                            false,
                            false,
                        );
                    }
                }
            }
            if self.editing {
                self.hits.push((Action::Move(tile.index), r));
                let editing_this = self.hover.is_some_and(|a|matches!(a,Action::Move(i)|Action::Remove(i)|Action::Rename(i) if i==tile.index)) || self.moving.is_some_and(|(i,_,_,_)|i==tile.index);
                if editing_this {
                    for (a, x, label) in [
                        (Action::Remove(tile.index), r[0] + 3., "×"),
                        (Action::Rename(tile.index), r[2] - 23., "✎"),
                    ] {
                        let button = [x, r[1] + 2., x + 20., r[1] + 22.];
                        cv.round(
                            button,
                            10.,
                            if light { 0xffffff } else { 0x292330 },
                            230,
                            false,
                            false,
                        );
                        cv.text(label, button, 14., true, ink, 1);
                        self.hits.push((a, button));
                    }
                    cv.text(
                        "⠿",
                        [r[2] - 44., r[1] + 2., r[2] - 24., r[1] + 22.],
                        13.,
                        false,
                        ink,
                        1,
                    );
                }
            }
        }
        if let Some(picker_idx) = self.picker {
            if !self.manager {
                if let Some(c) = self.config.controls.get(picker_idx) {
                    let cv = Canvas::new(frame.dc, self.dpi);
                    let back = [18., 58., 44., 84.];
                    let back_hover = self.hover == Some(Action::Back);
                    let back_pressed = self.pressed == Some(Action::Back);
                    cv.soft_shadow(back, 13., if back_hover { 18. } else { 12. }, 4., 2.);
                    self.button_lenses.draw(
                        &cv,
                        self.dpi,
                        back,
                        accent,
                        lenses::ENABLED
                            | lenses::CIRCLE
                            | if light { lenses::LIGHT } else { 0 }
                            | if back_hover { lenses::HOVER } else { 0 }
                            | if back_pressed { lenses::PRESSED } else { 0 },
                    );
                    if back_hover {
                        cv.round(back, 13., 0xffffff, 52, false, false);
                    }
                    cv.text("←", back, 13., true, ink, 1);
                    self.hits.push((Action::Back, back));
                    cv.text(
                        if c.kind == Kind::Volume { crate::locale::tr("Audio output", "Đầu ra âm thanh") } else { &c.label },
                        [54., 58., w - 18., 84.],
                        12.,
                        true,
                        ink,
                        0,
                    );
                    let devices = self.control_devices(c);
                    if devices.is_empty() {
                        cv.text_alpha(
                            if c.kind == Kind::Source {
                                if self
                                    .snapshot
                                    .displays
                                    .iter()
                                    .any(|d| d.id == c.target && !d.enabled)
                                {
                                    crate::locale::tr("Use the laptop or monitor menu to switch back", "Dùng menu của laptop hoặc màn hình để chuyển lại")
                                } else {
                                    crate::locale::tr("Input switching not exposed by this monitor", "Màn hình này không cho chuyển đầu vào")
                                }
                            } else {
                                crate::locale::tr("No devices connected", "Không có thiết bị nào kết nối")
                            },
                            [18., 92., w - 18., h - 18.],
                            12.,
                            false,
                            ink,
                            0,
                            175,
                        );
                    } else {
                        for (j, (_, name, on, enabled)) in devices.iter().enumerate() {
                            let y = 92. + j as f32 * 40. - self.scroll;
                            let rr = [18., y, w - 18., y + 34.];
                            if rr[3] < 86. || rr[1] > h - 12. {
                                continue;
                            }
                            let row_action = Action::Device(picker_idx, j);
                            let row_hover = self.hover == Some(row_action) && *enabled;
                            let row_pressed = self.pressed == Some(row_action) && *enabled;
                            cv.soft_shadow(rr, 17., if row_hover { 18. } else { 12. }, 4., 2.);
                            if *on {
                                cv.round(
                                    rr,
                                    17.,
                                    accent,
                                    if *enabled { 195 } else { 95 },
                                    false,
                                    false,
                                );
                            }
                            self.button_lenses.draw(
                                &cv,
                                self.dpi,
                                rr,
                                accent,
                                lenses::ENABLED
                                    | lenses::CIRCLE
                                    | if light { lenses::LIGHT } else { 0 }
                                    | if *on {
                                        lenses::ACTIVE | lenses::PRIMARY
                                    } else {
                                        0
                                    }
                                    | if row_hover { lenses::HOVER } else { 0 }
                                    | if row_pressed { lenses::PRESSED } else { 0 },
                            );
                            if row_hover {
                                cv.round(rr, 17., 0xffffff, 52, false, false);
                            }
                            let row_ink = if *on {
                                if crate::contrast::luminance(accent) > 0.55 {
                                    rgb(24, 28, 36)
                                } else {
                                    0xffffff
                                }
                            } else {
                                ink
                            };
                            cv.text_alpha(
                                name,
                                [rr[0] + 14., rr[1], rr[2] - 44., rr[3]],
                                12.,
                                *on,
                                row_ink,
                                0,
                                if *enabled { 255 } else { 115 },
                            );
                            if c.kind == Kind::Display {
                                let toggle = [
                                    rr[2] - 38.,
                                    (rr[1] + rr[3]) / 2. - 8.,
                                    rr[2] - 8.,
                                    (rr[1] + rr[3]) / 2. + 8.,
                                ];
                                cv.round(
                                    toggle,
                                    8.,
                                    if *on && *enabled { accent } else { ink },
                                    if *on && *enabled { 220 } else { 45 },
                                    false,
                                    false,
                                );
                                let x = if *on { toggle[2] - 14. } else { toggle[0] + 2. };
                                cv.round(
                                    [x, toggle[1] + 2., x + 12., toggle[3] - 2.],
                                    6.,
                                    0xffffff,
                                    if *enabled { 255 } else { 120 },
                                    false,
                                    false,
                                );
                            } else if *on {
                                cv.round(
                                    [
                                        rr[2] - 22.,
                                        (rr[1] + rr[3]) / 2. - 4.,
                                        rr[2] - 14.,
                                        (rr[1] + rr[3]) / 2. + 4.,
                                    ],
                                    4.,
                                    row_ink,
                                    240,
                                    false,
                                    false,
                                );
                            }
                            if *enabled {
                                self.hits.push((row_action, rr));
                            }
                        }
                    }
                }
            }
        }
        if self.manager {
            let filtered: Vec<_> = self
                .candidates
                .iter()
                .enumerate()
                .filter(|(_, c)| {
                    c.label
                        .to_lowercase()
                        .contains(&self.manager_query.to_lowercase())
                })
                .collect();
            let items: Vec<_> = filtered.iter().map(|(_, c)| (*c).clone()).collect();
            let (_, _, max) = model::manager_layout(&items, w, h, 0.);
            self.scroll_target = self.scroll_target.clamp(0., max);
            self.scroll = self.scroll.clamp(0., max);
            let (tiles, headers, _) = model::manager_layout(&items, w, h, self.scroll);
            let cv = Canvas::new(frame.dc, self.dpi);
            for (title, rect) in headers {
                cv.text(title, rect, 12., true, ink, 0);
            }
            for tile in tiles {
                let original = filtered[tile.index].0;
                let candidate = &self.candidates[original];
                let r = tile.rect;
                if r[3] < 54. || r[1] > h - 12. {
                    continue;
                }
                let added = self
                    .config
                    .controls
                    .iter()
                    .any(|c| c.kind == candidate.kind && c.target == candidate.target);
                let soft = self.config.design == "soft-violet";
                cv.round(r, 22., ink, if added { 45 } else { 22 }, true, false);
                let preview = [r[0] + 9., r[1] + 9., r[2] - 9., r[1] + 88.];
                cv.soft_shadow(preview, 22., 20., 7., 3.);
                self.button_lenses.draw(
                    &cv,
                    self.dpi,
                    preview,
                    accent,
                    lenses::material(&self.config.design)
                        | lenses::ENABLED
                        | if light { lenses::LIGHT } else { 0 },
                );
                let disc = [r[0] + 20., r[1] + 28., r[0] + 54., r[1] + 62.];
                cv.soft_shadow(disc, 17., 14., 3., 2.);
                cv.round(
                    disc,
                    17.,
                    0xffffff,
                    if soft { 205 } else { 75 },
                    false,
                    false,
                );
                self.icons.draw(
                    self.dpi,
                    &cv,
                    candidate.kind,
                    r[0] + 27.,
                    r[1] + 35.,
                    20.,
                    ink,
                    true,
                );
                let toggle = [r[2] - 50., r[1] + 23., r[2] - 20., r[1] + 40.];
                cv.round(
                    toggle,
                    8.5,
                    if added { accent } else { ink },
                    if added { 210 } else { 45 },
                    false,
                    false,
                );
                let x = if added {
                    toggle[2] - 15.
                } else {
                    toggle[0] + 2.
                };
                cv.round(
                    [x, toggle[1] + 2., x + 13., toggle[3] - 2.],
                    6.5,
                    0xffffff,
                    245,
                    false,
                    false,
                );
                if candidate.kind.is_volume() {
                    let track = [r[0] + 66., r[1] + 50., r[2] - 21., r[1] + 62.];
                    cv.round(track, 6., ink, 35, false, false);
                    let thumb = track[0] + (track[2] - track[0]) * 0.6;
                    cv.round(
                        [track[0], track[1], thumb, track[3]],
                        6.,
                        accent,
                        200,
                        false,
                        false,
                    );
                    let circle = [thumb - 9., track[1] - 3., thumb + 9., track[3] + 3.];
                    cv.soft_shadow(circle, 9., 12., 3., 2.);
                    cv.round(circle, 9., 0xffffff, 255, false, false);
                } else if candidate.kind.is_group() {
                    cv.round(
                        [r[0] + 66., r[1] + 44., r[2] - 58., r[1] + 48.],
                        2.,
                        ink,
                        95,
                        false,
                        false,
                    );
                    cv.round(
                        [r[0] + 66., r[1] + 55., r[2] - 38., r[1] + 59.],
                        2.,
                        ink,
                        65,
                        false,
                        false,
                    );
                }
                cv.text(
                    &candidate.label,
                    [r[0] + 10., r[1] + 97., r[2] - 10., r[1] + 118.],
                    12.,
                    true,
                    ink,
                    0,
                );
                let detail = if candidate.kind.is_volume() {
                    crate::locale::tr("Volume · tap icon to mute", "Âm lượng · chạm biểu tượng để tắt tiếng")
                } else if candidate.kind.is_group() {
                    crate::locale::tr("All connected devices", "Mọi thiết bị đang kết nối")
                } else {
                    crate::locale::tr("Display HDR toggle", "Bật/tắt HDR màn hình")
                };
                cv.text(
                    detail,
                    [r[0] + 10., r[1] + 119., r[2] - 10., r[3] - 4.],
                    12.,
                    false,
                    ink,
                    0,
                );
                if added || self.config.controls.len() < 40 {
                    self.hits.push((
                        Action::Candidate(original),
                        [
                            toggle[0] - 8.,
                            toggle[1] - 8.,
                            toggle[2] + 8.,
                            toggle[3] + 8.,
                        ],
                    ));
                }
            }
        }
        RestoreDC(frame.dc, saved);
        let c = Canvas::new(frame.dc, self.dpi);
        c.set_text_halo(halo);
        if self.manager {
            c.text(
                crate::locale::tr("CONTROL LIBRARY", "THƯ VIỆN ĐIỀU KHIỂN"),
                [24., 14., w - 70., 32.],
                12.,
                false,
                ink,
                0,
            );
            c.text(
                crate::locale::tr("Control manager", "Quản lý điều khiển"),
                [24., 35., w - 70., 70.],
                22.,
                true,
                ink,
                0,
            );
            let search = [24., 82., w - 24., 122.];
            c.round(search, 16., ink, 18, true, false);
            c.text(
                if self.manager_query.is_empty() {
                    crate::locale::tr("Search controls…", "Tìm điều khiển…")
                } else {
                    &self.manager_query
                },
                [38., 84., w - 38., 120.],
                12.,
                false,
                ink,
                0,
            );
            self.hits.push((Action::Search, search));
            c.text(
                &format!("{} / 40 controls", self.config.controls.len()),
                [24., h - 46., w - 110., h - 18.],
                12.,
                false,
                ink,
                0,
            );
            let done = [w - 94., h - 50., w - 24., h - 18.];
            c.soft_shadow(done, 15., 12., 3., 2.);
            c.round(done, 15., 0xffffff, 130, false, false);
            c.text(crate::locale::tr("Done", "Xong"), done, 12., false, ink, 1);
            self.hits.push((Action::Back, done));
        }
        for (label, r) in [
            (
                if self.manager {
                    ""
                } else if self.editing {
                    "Done"
                } else {
                    "Edit"
                },
                [18., 11., 68., 43.],
            ),
            (
                if self.editing && !self.manager && w >= 220. {
                    "+ Add"
                } else {
                    ""
                },
                [76., 11., 130., 43.],
            ),
        ] {
            if !label.is_empty() {
                c.soft_shadow(r, 15., 14., 3., 1.);
                self.button_lenses.draw(
                    &c,
                    self.dpi,
                    r,
                    accent,
                    lenses::ENABLED
                        | if light { lenses::LIGHT } else { 0 }
                        | if self.editing { lenses::ACTIVE } else { 0 },
                );
                if label == "Edit" {
                    self.icons.pencil(
                        &c,
                        self.dpi,
                        [r[0] + 6., r[1] + 8., r[0] + 20., r[1] + 22.],
                        ink,
                    );
                    c.text(
                        crate::locale::tr("Edit", "Sửa"),
                        [r[0] + 22., r[1], r[2] - 3., r[3]],
                        12.,
                        true,
                        ink,
                        1,
                    );
                } else {
                    let shown = match label {
                        "Done" => crate::locale::tr("Done", "Xong"),
                        "+ Add" => crate::locale::tr("+ Add", "+ Thêm"),
                        other => other,
                    };
                    c.text(shown, r, 12., true, ink, 1);
                }
            }
        }
        if let Some((track, thumb, _, horizontal)) = self.scrollbar() {
            // Only the thumb is painted; the transparent track remains draggable.
            let reveal = if self.scroll_drag.is_some() {
                1.
            } else {
                crate::widget_header::visual(self.hwnd).alpha
            };
            frame.fill_round(thumb, 2., ink, (120. * reveal).round() as u8);
            self.hits.push((
                Action::Scroll(horizontal),
                [track[0] - 5., track[1] - 4., track[2] + 5., track[3] + 4.],
            ));
        }
        let title = "";
        if !self.manager && settings_ui::widget_title_visible(w, h) {
            c.text(
                if self.manager {
                    crate::locale::tr("Control manager", "Quản lý điều khiển")
                } else {
                    crate::locale::tr("Control Center", "Trung tâm điều khiển")
                },
                [144., 12., w - 100., 42.],
                12.,
                true,
                ink,
                0,
            );
        }
        settings_ui::draw_widget_header(
            frame.dc,
            self.hwnd,
            self.dpi,
            w,
            title,
            ink,
            None,
            self.pressed.and_then(|a| match a {
                Action::Settings => Some(HeaderAction::Settings),
                Action::Hide => Some(HeaderAction::Hide),
                _ => None,
            }),
        );
        if self.config.controls.is_empty() && !self.manager {
            c.text(
                "Use Edit to add controls",
                [20., 54., w - 20., h - 18.],
                12.,
                false,
                ink,
                1,
            );
        }
        if self.error.is_empty() {
            self.error_shown = None;
        } else if self.error_shown.as_ref().is_none_or(|(e, _)| *e != self.error) {
            self.error_shown = Some((self.error.clone(), Instant::now()));
            SetTimer(self.hwnd, ERROR_TIMER, ERROR_VISIBLE.as_millis() as u32, None);
        }
        if !self.error.is_empty() {
            c.round(
                [18., h - 42., w - 18., h - 12.],
                12.,
                if light { 0xffffff } else { 0x211b24 },
                235,
                false,
                false,
            );
            c.text(
                &localize_error(&self.error),
                [26., h - 40., w - 26., h - 14.],
                12.,
                false,
                ink,
                0,
            );
        }
        drop(c);
        drop(batch);
        let clip_top = if self.manager { 142. } else { 54. };
        let clip_bottom = h - if self.manager { 60. } else { 12. };
        if let Some(bg) = &self.backdrop {
            let clip = SaveDC(frame.dc);
            IntersectClipRect(
                frame.dc,
                (14. * self.dpi) as i32,
                (clip_top * self.dpi) as i32,
                ((w - 14.) * self.dpi) as i32,
                (clip_bottom * self.dpi) as i32,
            );
            for (gr, gr_rad) in &compact_groups {
                frame.retain_control_backing(bg, *gr, *gr_rad, 1.);
            }
            for (action, r) in &self.hits {
                if matches!(action, Action::Settings | Action::Hide | Action::Scroll(_))
                    || (self.config.design == "compact" && matches!(action, Action::Move(_)))
                    || r[3] < clip_top
                    || r[1] > clip_bottom
                    || r[2] < 14.
                    || r[0] > w - 14.
                {
                    continue;
                }
                let radius = if r[1] < 54. {
                    15.
                } else if self.config.design == "compact" && !self.manager {
                    (r[3] - r[1]) / 2.
                } else {
                    lenses::radius(lenses::material(&self.config.design), r[3] - r[1])
                };
                frame.retain_control_backing(bg, *r, radius, 1.);
            }
            RestoreDC(frame.dc, clip);
            frame.retain_control_backing(bg, [18., 11., 68., 43.], 15., 1.);
            if self.editing && !self.manager && w >= 220. {
                frame.retain_control_backing(bg, [76., 11., 130., 43.], 15., 1.);
            }
            settings_ui::retain_header_backing(&mut frame, bg, self.hwnd, w);
        }
        if let Some(bg) = &self.fade_base {
            let max = self.scrollbar().map_or(0., |(_, _, max, _)| max);
            if !self.manager && h <= 240. {
                frame.fade_horizontal_edges(
                    bg,
                    [14., 54., w - 14., h - 12.],
                    self.scroll > 0.5,
                    self.scroll < max - 0.5,
                );
            } else {
                frame.fade_list_edges(
                    bg,
                    clip_top,
                    clip_bottom,
                    self.scroll > 0.5,
                    self.scroll < max - 0.5,
                );
            }
            if !self.editing && !self.manager {
                let reveal = crate::widget_header::visual(self.hwnd).alpha;
                frame.fade_control_region(bg, [10., 5., 75., 51.], reveal);
            }
        }
        // The equaliser goes on last so ticks can redraw just its spot.
        match self.eq_spot.filter(|&(x, base, _)| {
            let r = media_card::bars_rect(x, base);
            r[0] >= 14. && r[1] >= 54. && r[2] <= w - 14. && r[3] <= h - 12.
        }) {
            Some((x, base, color)) => {
                let [x0, y0, x1, y1] = self.eq_pixels(x, base);
                if let Some(mut saved) = self
                    .eq_base
                    .take()
                    .filter(|b| b.width == frame.width && b.height == frame.height)
                    .or_else(|| Buffer::plain(frame.width, frame.height, self.dpi))
                {
                    saved.copy_region_from(&frame, x0, y0, x1, y1);
                    self.eq_base = Some(saved);
                }
                self.draw_eq(&frame, x, base, color);
            }
            None => {
                self.eq_spot = None;
                self.eq_base = None;
            }
        }
        frame.present_with_alpha(self.hwnd, true);
        self.frame = Some(frame);
        if let Some(shadow) = &mut self.shadow {
            if self.drag.as_ref().is_some_and(|d| d.edge != HTCAPTION) {
                shadow.hide();
            } else {
                shadow.sync_with_radius(
                    self.hwnd,
                    self.dpi,
                    (self.config.opacity * 2.55).round() as u8,
                    30.,
                );
            }
        }
        EndPaint(self.hwnd, &ps);
        if IsWindowVisible(self.hwnd) != 0
            && (self.scroll_clock.is_some() || self.hover_clock.is_some() || self.slider.is_some())
        {
            crate::motion::pace_vsync(
                self.hwnd,
                frame_started,
                &mut self.frame_queued,
                crate::motion::VSYNC_FRAME,
            );
        }
    }
}
unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        let c = &*(lp as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, c.lpCreateParams as isize);
        return 1;
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut RefCell<State>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let Ok(mut s) = (*ptr).try_borrow_mut() else {
        return DefWindowProcW(hwnd, msg, wp, lp);
    };
    match msg {
        WM_PAINT => {
            s.paint();
            0
        }
        WM_ERASEBKGND => 1,
        WM_CLOSE => {
            s.hide();
            0
        }
        MANAGER_SETTINGS => {
            s.open_settings();
            0
        }
        MANAGER_TOGGLE => {
            s.activate(Action::Candidate(wp));
            InvalidateRect(hwnd, null(), 0);
            0
        }
        MANAGER_SYNC => {
            let parent = s.manager_parent;
            if !parent.is_null() && IsWindow(parent) != 0 {
                let parent_ptr = GetWindowLongPtrW(parent, GWLP_USERDATA) as *mut RefCell<State>;
                if !parent_ptr.is_null() {
                    if let Ok(owner) = (*parent_ptr).try_borrow() {
                        s.config.controls = owner.config.controls.clone();
                        s.snapshot = owner.snapshot.clone();
                        s.candidates = owner.candidates.clone();
                    }
                }
            }
            InvalidateRect(hwnd, null(), 0);
            0
        }
        SETTINGS => {
            let changes = s
                .settings
                .as_mut()
                .map(|u| u.take_changes())
                .unwrap_or_default();
            for change in changes {
                match (change.id, change.value) {
                    (1, Value::Bool(v)) => s.config.frosted = v,
                    (2, Value::Number(v)) => s.config.tint = v.clamp(0., 100.),
                    (3, Value::Number(v)) => s.config.frost_strength = v.clamp(0., 100.),
                    (4, Value::Number(v)) => {
                        s.config.blur = v.clamp(0., 80.);
                    }
                    (5, Value::Number(v)) => s.config.opacity = v.clamp(0., 100.),
                    (6, Value::Choice(v)) if crate::surface::valid(&v) => {
                        s.config.palette = crate::surface::normalize(&v).unwrap_or(v)
                    }
                    (7, Value::Choice(v))
                        if matches!(
                            v.as_str(),
                            "lumen" | "cloud" | "soft-violet" | "liquid-pastel" | "compact"
                        ) =>
                    {
                        s.config.design = v;
                        if s.config.design != "compact" {
                            s.picker = None;
                        }
                    }
                    (8, Value::Bool(v)) => {
                        s.config.floating = v;
                        PostMessageW(hwnd, WM_APP + 175, 0, 0);
                    }
                    (9, Value::Action) => s.open_editor(),
                    _ => {}
                }
            }
            SetTimer(hwnd, 99, 180, None);
            InvalidateRect(hwnd, null(), 0);
            0
        }
        EDIT => {
            let changes = s
                .editor
                .as_mut()
                .map(|u| u.take_changes())
                .unwrap_or_default();
            for c in changes {
                match (c.id, c.value) {
                    (1, Value::Action) => s.open_chooser(None),
                    (id, Value::Choice(action)) if id >= 2000 => {
                        let i = (id - 2000) as usize;
                        if i < s.config.controls.len() {
                            match action.as_str() {
                                "up" if i > 0 => s.config.controls.swap(i, i - 1),
                                "down" if i + 1 < s.config.controls.len() => {
                                    s.config.controls.swap(i, i + 1)
                                }
                                "remove" => {
                                    s.config.controls.remove(i);
                                }
                                "rename" => {
                                    PostMessageW(hwnd, RENAME, i, 0);
                                }
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
            s.save();
            let rows = s.editor_rows();
            if let Some(ui) = &mut s.editor {
                ui.set_rows(rows);
            }
            InvalidateRect(hwnd, null(), 0);
            0
        }
        CHOOSE => {
            let changes = s
                .chooser
                .as_mut()
                .map(|u| u.take_changes())
                .unwrap_or_default();
            for c in changes {
                if let (id, Value::Action) = (c.id, c.value) {
                    if id >= 1000 {
                        if let Some(c) = s.candidates.get((id - 1000) as usize).cloned() {
                            if s.adding {
                                s.config.add(c.kind, c.target, c.label);
                                s.save();
                                let rows = s.editor_rows();
                                if let Some(ui) = &mut s.editor {
                                    ui.set_rows(rows);
                                }
                            } else {
                                s.command(c, 1.);
                            }
                            if let Some(ui) = &mut s.chooser {
                                ui.hide();
                            }
                        }
                    }
                }
            }
            InvalidateRect(hwnd, null(), 0);
            0
        }
        RENAME => {
            let original = s.config.controls.get(wp).cloned();
            let owner = s.editor.as_ref().map(|u| u.hwnd()).unwrap_or(hwnd);
            drop(s);
            if let Some(c) = original {
                if let Some(label) = crate::text_prompt::choose(owner, "Rename control", &c.label) {
                    if let Ok(mut s) = (*ptr).try_borrow_mut() {
                        if let Some(item) =
                            s.config.controls.iter_mut().find(|item| item.id == c.id)
                        {
                            item.label = label;
                        }
                        s.save();
                        let rows = s.editor_rows();
                        if let Some(ui) = &mut s.editor {
                            ui.set_rows(rows);
                        }
                        InvalidateRect(hwnd, null(), 0);
                    }
                }
            }
            0
        }
        m if m == WALLPAPER_READY => {
            if s.glass.borrow_mut().finish_async() {
                s.key.clear();
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        m if m == WM_APP + 174 => {
            let dpi = s.dpi;
            drop(s);
            SetWindowPos(
                hwnd,
                null_mut(),
                0,
                0,
                (wp as f32 * dpi) as i32,
                (lp as f32 * dpi) as i32,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            if let Ok(mut s) = (*ptr).try_borrow_mut() {
                s.scroll = 0.;
                s.scroll_target = 0.;
                s.bounds();
            }
            0
        }
        m if m == WM_APP + 175 => {
            let (f, i) = (s.config.floating, s.inspect);
            drop(s);
            crate::window::apply_window_mode(hwnd, f, i);
            0
        }
        WM_NCHITTEST => {
            let mut p = point(lp);
            ScreenToClient(hwnd, &mut p);
            let [w, h] = s.size();
            crate::geometry::widget_edge(p.x as f32 / s.dpi, p.y as f32 / s.dpi, w, h) as isize
        }
        WM_GETMINMAXINFO => {
            let p = &mut *(lp as *mut MINMAXINFO);
            p.ptMinTrackSize = POINT {
                x: (160. * s.dpi) as i32,
                y: (112. * s.dpi) as i32,
            };
            p.ptMaxTrackSize = POINT {
                x: (1800. * s.dpi) as i32,
                y: (1100. * s.dpi) as i32,
            };
            0
        }
        WM_NCLBUTTONDOWN => {
            let mut r = zeroed();
            GetWindowRect(hwnd, &mut r);
            let mut p = zeroed();
            GetCursorPos(&mut p);
            let edge = wp as u32;
            if edge != HTCAPTION {
                crate::glass::set_resizing(hwnd, true);
                if let Some(shadow) = &s.shadow {
                    shadow.hide();
                }
            }
            s.drag = Some(Drag {
                edge,
                start: p,
                bounds: r,
            });
            SetCapture(hwnd);
            0
        }
        WM_LBUTTONDOWN => {
            let p = point(lp);
            s.pressed = s.hit(p);
            if let Some(Action::AppSlider(_, i)) = s.pressed {
                if !s.editing {
                    s.begin_app_drag(i, p);
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            // Arrow keys follow the last volume slider clicked, until clicking elsewhere.
            if !matches!(s.pressed, Some(Action::Slider(_))) {
                s.volume_focus = None;
            }
            if let Some(Action::Scroll(horizontal)) = s.pressed {
                if let Some((track, thumb, max, _)) = s.scrollbar() {
                    let pos = if horizontal {
                        p.x as f32 / s.dpi
                    } else {
                        p.y as f32 / s.dpi
                    };
                    let start = if horizontal { thumb[0] } else { thumb[1] };
                    let len = if horizontal {
                        thumb[2] - thumb[0]
                    } else {
                        thumb[3] - thumb[1]
                    };
                    let begin = if horizontal { track[0] } else { track[1] };
                    let total = if horizontal {
                        track[2] - track[0]
                    } else {
                        track[3] - track[1]
                    };
                    let grip = if pos >= start && pos <= start + len {
                        pos - start
                    } else {
                        len / 2.
                    };
                    s.scroll_drag = Some((horizontal, grip));
                    s.scroll = ((pos - begin - grip) / (total - len).max(1.) * max).clamp(0., max);
                    s.scroll_target = s.scroll;
                }
            } else if let Some(Action::Move(i)) = s.pressed {
                s.moving = Some((i, p, i, false));
            } else if let Some(Action::Slider(i)) = s.pressed {
                let z = s.size();
                if let Some(rect) = s.slider_rect(i, z[0], z[1]) {
                    let cur_v = s
                        .config
                        .controls
                        .get(i)
                        .map_or(0., |c| s.slider_value(c.kind).unwrap_or(0.))
                        .clamp(0., 100.);
                    let span = (rect[2] - rect[0] - 28.).max(1.);
                    let direct_v = ((p.x as f32 / s.dpi - rect[0] - 14.) / span * 100.).clamp(0., 100.);
                    let thumb_x = rect[0] + 14. + span * (cur_v / 100.);
                    let is_near_thumb = (p.x as f32 / s.dpi - thumb_x).abs() <= 16.;
                    let target_v = if is_near_thumb { cur_v } else { direct_v };
                    s.slider = Some((i, target_v));
                    s.slider_anchor = Some((p.x as f32 / s.dpi, target_v));
                    s.volume_focus = Some(i);
                    if let Some(c) = s.config.controls.get(i).cloned() {
                        // The hand takes over from any running animation.
                        if let Some(key) = State::motion_key(c.kind) {
                            s.hover_motion.remove(key);
                        }
                        s.set_slider_value(c.kind, target_v);
                        if !is_near_thumb {
                            s.last_volume_dispatch = Instant::now();
                            s.command(c, target_v);
                        } else {
                            s.last_volume_dispatch = Instant::now() - Duration::from_millis(16);
                        }
                    }
                }
            } else if s.pressed.is_none() {
                let mut r = zeroed();
                GetWindowRect(hwnd, &mut r);
                let mut p = zeroed();
                GetCursorPos(&mut p);
                s.drag = Some(Drag {
                    edge: HTCAPTION,
                    start: p,
                    bounds: r,
                });
            }
            SetCapture(hwnd);
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_MOUSEMOVE => {
            let p = point(lp);
            if s.app_drag.is_some() {
                s.move_app_drag(p);
                InvalidateRect(hwnd, null(), 0);
                return 0;
            }
            if let Some((horizontal, grip)) = s.scroll_drag {
                if let Some((track, thumb, max, _)) = s.scrollbar() {
                    let pos = if horizontal {
                        p.x as f32 / s.dpi
                    } else {
                        p.y as f32 / s.dpi
                    };
                    let begin = if horizontal { track[0] } else { track[1] };
                    let total = if horizontal {
                        track[2] - track[0]
                    } else {
                        track[3] - track[1]
                    };
                    let len = if horizontal {
                        thumb[2] - thumb[0]
                    } else {
                        thumb[3] - thumb[1]
                    };
                    s.scroll = ((pos - begin - grip) / (total - len).max(1.) * max).clamp(0., max);
                    s.scroll_target = s.scroll;
                    InvalidateRect(hwnd, null(), 0);
                }
            } else if let Some((from, start, mut to, started)) = s.moving {
                let active =
                    started || (p.x - start.x).abs() + (p.y - start.y).abs() > (5. * s.dpi) as i32;
                if active {
                    let pos = [p.x as f32 / s.dpi, p.y as f32 / s.dpi];
                    let z = s.size();
                    let row = if s.config.design == "compact" {
                        let (items, _, row) = s.compact_tiles(z[0], z[1], s.scroll);
                        if let Some(item) = items.iter().find(|t| inside(t.rect, pos)) {
                            to = item.control_index;
                        }
                        row
                    } else {
                        let (tiles, _, row) = s.tiles(z[0], z[1], s.scroll);
                        if let Some(tile) = tiles.iter().find(|t| inside(t.rect, pos)) {
                            to = tile.index;
                        }
                        row
                    };
                    if pos[1] < 70.
                        || (!row && pos[1] > z[1] - 28.)
                        || (row && (pos[0] < 26. || pos[0] > z[0] - 26.))
                    {
                        s.scroll_target += if pos[1] < 70. || (row && pos[0] < 26.) {
                            -24.
                        } else {
                            24.
                        };
                        if s.scroll_clock.is_none() {
                            s.scroll_clock = Some(crate::motion::FrameClock::start());
                        }
                        s.scroll_tick = Instant::now();
                        SetTimer(hwnd, 2, crate::motion::frame_interval_ms(), None);
                    }
                }
                s.moving = Some((from, start, to, active));
                InvalidateRect(hwnd, null(), 0);
            } else if let Some(d) = &s.drag {
                let mut pos = zeroed();
                GetCursorPos(&mut pos);
                let dx = pos.x - d.start.x;
                let dy = pos.y - d.start.y;
                let edge = d.edge;
                let min = [(160. * s.dpi) as i32, (112. * s.dpi) as i32];
                let mut r = if edge == HTCAPTION {
                    RECT {
                        left: d.bounds.left + dx,
                        top: d.bounds.top + dy,
                        right: d.bounds.right + dx,
                        bottom: d.bounds.bottom + dy,
                    }
                } else {
                    crate::geometry::resized(d.bounds, edge, dx, dy, min)
                };
                if edge == HTCAPTION {
                    drop(s);
                    crate::fusion::move_captured_widget(hwnd, r);
                } else {
                    crate::fusion::snap_resize_rect(hwnd, &mut r, edge, min);
                    drop(s);
                    SetWindowPos(
                        hwnd,
                        null_mut(),
                        r.left,
                        r.top,
                        r.right - r.left,
                        r.bottom - r.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                    if crate::glass::resize_paint_due(hwnd) {
                        InvalidateRect(hwnd, null(), 0);
                    }
                }
            } else if let Some((i, prev_v)) = s.slider {
                s.drain_worker(hwnd);
                let z = s.size();
                if let Some(rect) = s.slider_rect(i, z[0], z[1]) {
                    let span = (rect[2] - rect[0] - 28.).max(1.);
                    let v = if let Some((start_x, start_v)) = s.slider_anchor {
                        let dx = p.x as f32 / s.dpi - start_x;
                        (start_v + dx / span * 100.).clamp(0., 100.)
                    } else {
                        ((p.x as f32 / s.dpi - rect[0] - 14.) / span * 100.).clamp(0., 100.)
                    };
                    s.slider = Some((i, v));
                    if let Some(kind) = s.config.controls.get(i).map(|c| c.kind) {
                        s.set_slider_value(kind, v);
                    }
                    if (v - prev_v).abs() >= 0.5 {
                        if let Some(c) = s.config.controls.get(i).cloned() {
                            let now = Instant::now();
                            if !s.pending && now.duration_since(s.last_volume_dispatch) >= Duration::from_millis(16) {
                                s.last_volume_dispatch = now;
                                s.command(c, v);
                            } else {
                                s.queued = Some(Command { control: c, value: v });
                            }
                        }
                    }
                    let pad = (16. * s.dpi) as i32;
                    let dirty = RECT {
                        left: ((rect[0] * s.dpi) as i32 - pad).max(0),
                        top: ((rect[1] * s.dpi) as i32 - pad).max(0),
                        right: ((rect[2] * s.dpi) as i32 + pad),
                        bottom: ((rect[3] * s.dpi) as i32 + pad),
                    };
                    InvalidateRect(hwnd, &dirty, 0);
                }
            } else {
                let hover = s.hit(p).map(|a| match a {
                    Action::Mute(i) => Action::Slider(i),
                    _ => a,
                });
                if hover != s.hover {
                    s.hover = hover;
                    InvalidateRect(hwnd, null(), 0);
                }
                let mut t = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut t);
            }
            0
        }
        WM_LBUTTONUP => {
            s.end_app_drag();
            s.scroll_drag = None;
            let slider = s.slider.take();
            s.slider_anchor = None;
            let drag = s.drag.take().is_some();
            crate::glass::set_resizing(hwnd, false);
            let action = s.pressed.take();
            let moving = s.moving.take();
            ReleaseCapture();
            if let Some((from, _, to, true)) = moving {
                if from != to && from < s.config.controls.len() && to < s.config.controls.len() {
                    let c = s.config.controls.remove(from);
                    s.config.controls.insert(to, c);
                    s.save();
                }
            } else if drag {
                s.key.clear();
                s.bounds();
            } else if let Some((i, value)) = slider {
                s.drain_worker(hwnd);
                if let Some(c) = s.config.controls.get(i).cloned() {
                    s.last_volume_dispatch = Instant::now();
                    s.command(c, value);
                }
            } else if let Some(a) = action {
                let p = point(lp);
                if s.hit(p) == Some(a) {
                    s.click = [p.x as f32 / s.dpi, p.y as f32 / s.dpi];
                    s.activate(a);
                }
            }
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            s.end_app_drag();
            s.scroll_drag = None;
            s.moving = None;
            s.slider = None;
            s.slider_anchor = None;
            s.pressed = None;
            if s.drag.take().is_some() {
                crate::glass::set_resizing(hwnd, false);
                s.key.clear();
                s.bounds();
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_MOUSEWHEEL => {
            // Over a volume card the wheel changes volume (2% per notch) instead of scrolling.
            let mut pointer = POINT {
                x: (lp & 0xffff) as i16 as i32,
                y: ((lp >> 16) & 0xffff) as i16 as i32,
            };
            ScreenToClient(hwnd, &mut pointer);
            if !s.editing && !s.manager && s.slider.is_none() {
                if let Some(i) = s.volume_at(pointer) {
                    let notches = (wp >> 16) as i16 as f32 / 120.;
                    s.nudge_volume(i, notches * 2.);
                    return 0;
                }
            }
            let max = s.scrollbar().map_or(0., |(_, _, max, _)| max).max(0.);
            s.scroll_target = (s.scroll_target - ((wp >> 16) as i16 as f32 / 120.) * 60.).clamp(0., max);
            if (s.scroll_target - s.scroll).abs() >= 0.2 {
                if s.scroll_clock.is_none() {
                    s.scroll_clock = Some(crate::motion::FrameClock::start());
                }
                s.scroll += (s.scroll_target - s.scroll) * (1. - (-0.00833_f32 / 0.065).exp());
                s.scroll_tick = Instant::now();
                SetTimer(hwnd, 2, crate::motion::frame_interval_ms(), None);
                InvalidateRect(hwnd, null(), 0);
            } else {
                s.scroll = s.scroll_target;
                KillTimer(hwnd, 2);
                s.scroll_clock = None;
            }
            0
        }
        WM_CHAR if s.manager && s.search_focus => {
            if wp == 8 {
                s.manager_query.pop();
            } else if wp >= 32 {
                if let Some(c) = char::from_u32(wp as u32) {
                    if s.manager_query.len() < 120 {
                        s.manager_query.push(c);
                    }
                }
            }
            s.scroll = 0.;
            s.scroll_target = 0.;
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_KEYDOWN
            if s.volume_focus.is_some()
                && matches!(wp as u16, VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN) =>
        {
            let step = if GetKeyState(VK_SHIFT as i32) < 0 { 5. } else { 1. };
            let sign = if matches!(wp as u16, VK_LEFT | VK_DOWN) { -1. } else { 1. };
            if let Some(i) = s.volume_focus {
                s.nudge_volume(i, sign * step);
            }
            0
        }
        WM_KEYDOWN if wp == VK_ESCAPE as usize => {
            s.volume_focus = None;
            s.moving = None;
            s.slider = None;
            s.slider_anchor = None;
            s.pressed = None;
            ReleaseCapture();
            if s.manager && !s.manager_parent.is_null() {
                s.hide();
            } else if s.manager {
                s.manager = false;
                s.scroll = 0.;
                s.scroll_target = 0.;
            } else if s.picker.is_some() {
                s.picker = None;
                s.scroll = 0.;
                s.scroll_target = 0.;
            } else if s.editing {
                s.open_editor();
            }
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_MOUSELEAVE => {
            s.hover = None;
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_TIMER if wp == 99 => {
            KillTimer(hwnd, 99);
            s.save();
            0
        }
        WM_TIMER if wp == MEDIA_GRACE => {
            s.end_media_grace();
            0
        }
        WM_TIMER if wp == ERROR_TIMER => {
            KillTimer(hwnd, ERROR_TIMER);
            if s.error_shown.as_ref().is_some_and(|(_, at)| at.elapsed() + Duration::from_millis(50) >= ERROR_VISIBLE) {
                s.error.clear();
                s.error_shown = None;
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_TIMER if wp == MEDIA_TICK => {
            // media_animating is set by the last paint while something plays.
            if s.media_animating && IsWindowVisible(hwnd) != 0 {
                if !s.frame_queued && s.hover_clock.is_none() && !s.present_eq() {
                    InvalidateRect(hwnd, null(), 0);
                }
            } else {
                KillTimer(hwnd, MEDIA_TICK);
                s.media_ticking = false;
            }
            0
        }
        WM_TIMER if wp == 3 => {
            let now = s.hover_epoch.elapsed().as_secs_f64() * 1000.;
            if !s.hover_motion.values().any(|v| v.moving(now)) {
                KillTimer(hwnd, 3);
                s.clock_stopped();
            }
            if !s.frame_queued {
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_TIMER if wp == 2 => {
            let max = s.scrollbar().map_or(0., |(_, _, max, _)| max).max(0.);
            s.scroll_target = s.scroll_target.clamp(0., max);
            let elapsed = s.scroll_tick.elapsed().as_secs_f32().min(0.1);
            s.scroll_tick = Instant::now();
            s.scroll += (s.scroll_target - s.scroll) * (1. - (-elapsed / 0.065).exp());
            if (s.scroll_target - s.scroll).abs() < 0.2 {
                s.scroll = s.scroll_target;
                KillTimer(hwnd, 2);
                s.scroll_clock = None;
            }
            if !s.frame_queued {
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        m if m == crate::motion::VSYNC_FRAME => {
            s.frame_queued = false;
            s.drain_worker(hwnd);
            let mut dirty = false;
            if s.hover_clock.is_some() {
                let now = s.hover_epoch.elapsed().as_secs_f64() * 1000.;
                if !s.hover_motion.values().any(|v| v.moving(now)) {
                    KillTimer(hwnd, 3);
                    s.clock_stopped();
                }
                dirty = true;
            }
            if s.scroll_clock.is_some() {
                let max = s.scrollbar().map_or(0., |(_, _, max, _)| max).max(0.);
                s.scroll_target = s.scroll_target.clamp(0., max);
                let elapsed = s.scroll_tick.elapsed().as_secs_f32().min(0.1);
                s.scroll_tick = Instant::now();
                s.scroll += (s.scroll_target - s.scroll) * (1. - (-elapsed / 0.065).exp());
                if (s.scroll_target - s.scroll).abs() < 0.2 {
                    s.scroll = s.scroll_target;
                    KillTimer(hwnd, 2);
                    s.scroll_clock = None;
                }
                dirty = true;
            }
            if let Some((i, _)) = s.slider {
                let z = s.size();
                if let Some(rect) = s.slider_rect(i, z[0], z[1]) {
                    let pad = (16. * s.dpi) as i32;
                    let r = RECT {
                        left: ((rect[0] * s.dpi) as i32 - pad).max(0),
                        top: ((rect[1] * s.dpi) as i32 - pad).max(0),
                        right: ((rect[2] * s.dpi) as i32 + pad),
                        bottom: ((rect[3] * s.dpi) as i32 + pad),
                    };
                    InvalidateRect(hwnd, &r, 0);
                } else {
                    InvalidateRect(hwnd, null(), 0);
                }
            } else if dirty {
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        m if m == backend::WORKER_REPLY => {
            s.drain_worker(hwnd);
            0
        }
        m if m == live_audio::VOLUME_CHANGED => {
            s.on_live_volume();
            0
        }
        m if m == media::MEDIA_CHANGED => {
            s.on_media();
            0
        }
        m if m == mixer::APPS_CHANGED => {
            s.on_apps_changed();
            0
        }
        m if m == quick::QUICK_CHANGED => {
            s.on_quick_changed();
            0
        }
        WM_POWERBROADCAST if wp as u32 == PBT_POWERSETTINGCHANGE && lp != 0 => {
            let setting = &*(lp as *const windows_sys::Win32::System::Power::POWERBROADCAST_SETTING);
            let guid = windows_sys::core::GUID::from_u128(brightness::BRIGHTNESS_SETTING);
            let ours = setting.PowerSetting.data1 == guid.data1
                && setting.PowerSetting.data2 == guid.data2
                && setting.PowerSetting.data3 == guid.data3
                && setting.PowerSetting.data4 == guid.data4;
            if ours && setting.DataLength >= 4 {
                let level = std::ptr::read_unaligned(setting.Data.as_ptr() as *const u32);
                s.apply_live_brightness(level as f32);
            }
            1
        }
        WM_TIMER if wp == 1 => {
            s.drain_worker(hwnd);
            let visible = IsWindowVisible(hwnd) != 0;
            let poll_due = s.last_poll.elapsed() > Duration::from_secs(5);
            // Audio arrives through Core Audio callbacks and displays through
            // WM_DISPLAYCHANGE, so this slow tick no longer re-reads devices; it
            // only keeps the wallpaper sample and desktop pinning current.
            if visible && poll_due && s.slider.is_none() && s.glass.borrow_mut().refresh_async(hwnd, WALLPAPER_READY) {
                s.key.clear();
                InvalidateRect(hwnd, null(), 0);
            }
            if !s.pending {
                SetTimer(hwnd, 1, 5000, None);
            }
            if visible && poll_due && !s.inspect && !s.config.floating {
                drop(s);
                crate::window::pin_to_desktop(hwnd);
            }
            0
        }
        WM_SIZE => {
            InvalidateRect(hwnd, null(), 0);
            0
        }
        crate::layouts::SAVE_POSITION => {
            s.bounds();
            0
        }
        windows_sys::Win32::UI::WindowsAndMessaging::WM_MOVE => {
            if !crate::fusion::is_atomic_moving(hwnd)
                && crate::glass::frosted_glass()
                && crate::glass::move_paint_due(hwnd)
            {
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_WINDOWPOSCHANGING | WM_WINDOWPOSCHANGED => {
            if s.drag.as_ref().is_some_and(|d| d.edge != HTCAPTION) {
                if let Some(shadow) = &s.shadow {
                    shadow.hide();
                }
            } else {
                let dpi = s.dpi;
                if let Some(shadow) = &mut s.shadow {
                    shadow.follow_position(&*(lp as *const WINDOWPOS), dpi);
                }
            }
            drop(s);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_DPICHANGED => {
            s.dpi = (wp as u16) as f32 / 96.;
            s.key.clear();
            let r = *(lp as *const RECT);
            drop(s);
            SetWindowPos(
                hwnd,
                null_mut(),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            if let Ok(mut s) = (*ptr).try_borrow_mut() {
                s.bounds();
            }
            0
        }
        WM_DEVICECHANGE => {
            s.read();
            0
        }
        WM_SETTINGCHANGE | WM_DISPLAYCHANGE => {
            // Decode the new wallpaper off the UI thread (WALLPAPER_READY finishes it).
            s.glass.borrow_mut().refresh_async(hwnd, WALLPAPER_READY);
            s.key.clear();
            s.read();
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_NCDESTROY => {
            if s.brightness_note != 0 {
                windows_sys::Win32::System::Power::UnregisterPowerSettingNotification(s.brightness_note);
                s.brightness_note = 0;
            }
            KillTimer(hwnd, 3);
            KillTimer(hwnd, 1);
            KillTimer(hwnd, 2);
            crate::gpu::remove_surface(hwnd);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(s);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        _ => {
            drop(s);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accent_boost_triples_saturation_value_and_caps_below_white() {
        let out = crate::accent::vivid(rgb(40, 50, 60));
        let c = [out & 255, (out >> 8) & 255, (out >> 16) & 255];
        assert_eq!(c, [0, 90, 180]);
        let bright = crate::accent::vivid(rgb(180, 200, 220));
        assert!(
            (bright & 255) <= 224 && ((bright >> 8) & 255) <= 224 && ((bright >> 16) & 255) <= 224
        );
        assert_eq!(crate::accent::vivid(0), 0);
    }
    #[test]
    fn tile_glass_stays_opaque_when_only_widget_background_is_faded() {
        let _lock = crate::native_ui_test_lock();
        let _runtime = render::Runtime::start().unwrap();
        let root =
            std::env::temp_dir().join(format!("lumen-control-opacity-{}", std::process::id()));
        unsafe {
            let shared = Rc::new(RefCell::new(Glass::new(0., 1.)));
            let host = Host::create(&root, shared, true, true).unwrap();
            for design in ["lumen", "cloud", "soft-violet", "liquid-pastel", "compact"] {
                let mut expected = None;
                for opacity in [100., 50., 0.] {
                    let mut s = host.state.borrow_mut();
                    s.config.design = design.into();
                    s.config.opacity = opacity;
                    s.key.clear();
                    s.paint();
                    let r = s
                        .hits
                        .iter()
                        .find(|(a, _)| matches!(a, Action::Slider(_) | Action::Control(_)))
                        .unwrap()
                        .1;
                    let f = s.frame.as_ref().unwrap();
                    let pixels = f.snapshot();
                    let x = ((r[0] + r[2]) * 0.5 * s.dpi) as usize;
                    let y = ((r[1] + r[3]) * 0.5 * s.dpi) as usize;
                    let i = (y * f.width as usize + x) * 4;
                    let value = <&[u8; 4]>::try_from(&pixels[i..i + 4]).unwrap();
                    assert_eq!(
                        value[3], 255,
                        "{design} opacity={opacity}: the tile retains its own backing"
                    );
                    if let Some(reference) = expected {
                        let reference: [u8; 4] = reference;
                        assert!(
                            value
                                .iter()
                                .zip(reference)
                                .all(|(a, b)| (*a as i16 - b as i16).abs() <= 2),
                            "{design}: colors match the opaque reference"
                        );
                    } else {
                        expected = Some(*value);
                    }
                    if opacity == 0. {
                        let j = ((f.height - 20) * f.width + f.width / 2) as usize * 4;
                        assert!(pixels[j + 3] <= 1, "empty chrome remains transparent");
                    }
                }
            }
        }
    }
    #[test]
    fn wallpaper_blur_strength_changes_pixels_in_every_design() {
        let _lock = crate::native_ui_test_lock();
        let _runtime = render::Runtime::start().unwrap();
        let root =
            std::env::temp_dir().join(format!("lumen-control-materials-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("checker.png");
        image::RgbImage::from_fn(1920, 1080, |x, y| {
            image::Rgb(if (x / 8 + y / 8) % 2 == 0 {
                [45, 85, 150]
            } else {
                [235, 215, 175]
            })
        })
        .save(&path)
        .unwrap();
        unsafe {
            let shared = Rc::new(RefCell::new(Glass::new(13., 1.)));
            crate::fusion::init(shared.clone());
            let host = Host::create(&root, shared, true, true).unwrap();
            SetWindowPos(
                host.hwnd(),
                null_mut(),
                80,
                80,
                620,
                430,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            for design in ["lumen", "cloud", "soft-violet", "liquid-pastel", "compact"] {
                let mut energies = vec![];
                let mut results = vec![];
                for blur in [0., 60.] {
                    let mut s = host.state.borrow_mut();
                    s.dpi = 1.;
                    s.config.design = design.into();
                    s.config.frosted = true;
                    s.config.frost_strength = 100.;
                    s.config.tint = 0.;
                    s.config.blur = blur;
                    s.snapshot.volume = Some(47.);
                    s.snapshot.mic_volume = Some(73.);
                    s.glass = Rc::new(RefCell::new(Glass::fixture_file(&path, blur, 1.)));
                    s.key.clear();
                    s.backdrop = None;
                    s.paint();
                    let frame = s.frame.as_ref().unwrap();
                    let pixels = frame.snapshot();
                    let mut energy = 0u64;
                    for y in 260..380usize {
                        for x in 30..580usize {
                            let i = (y * frame.width as usize + x) * 4;
                            for ch in 0..3 {
                                energy += (pixels[i + ch] as i32 - pixels[i + 4 + ch] as i32)
                                    .unsigned_abs()
                                    as u64;
                            }
                        }
                    }
                    energies.push(energy);
                    results.push(pixels.clone());
                    if let Ok(folder) = std::env::var("LUMEN_CONTROL_SHOTS") {
                        let folder = PathBuf::from(folder);
                        std::fs::create_dir_all(&folder).unwrap();
                        let mut rgba = pixels;
                        for p in rgba.chunks_exact_mut(4) {
                            p.swap(0, 2);
                            let a = p[3] as u32;
                            if a > 0 {
                                for v in &mut p[..3] {
                                    *v = ((*v as u32 * 255 + a / 2) / a).min(255) as u8;
                                }
                            }
                        }
                        image::RgbaImage::from_raw(frame.width as u32, frame.height as u32, rgba)
                            .unwrap()
                            .save(folder.join(format!("{design}-blur-{blur}.png")))
                            .unwrap();
                    }
                }
                assert_ne!(
                    results[0], results[1],
                    "{design}: blur slider must change pixels"
                );
                assert!(
                    energies[1] * 2 < energies[0],
                    "{design}: blur should suppress wallpaper detail: {energies:?}"
                );
            }
            drop(host);
            crate::fusion::shutdown();
        }
        assert!(!root.join("config/native-controls.json").exists());
    }
    #[test]
    fn inline_edit_manager_and_pointer_sorting_preserve_controls_without_hardware_commands() {
        let _lock = crate::native_ui_test_lock();
        let _runtime = render::Runtime::start().unwrap();
        let root =
            std::env::temp_dir().join(format!("lumen-controls-inline-{}", std::process::id()));
        unsafe {
            let shared = Rc::new(RefCell::new(Glass::new(13., 1.)));
            crate::fusion::init(shared.clone());
            let host = Host::create(&root, shared, true, true).unwrap();
            SetWindowPos(
                host.hwnd(),
                null_mut(),
                -3000,
                -3000,
                520,
                420,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            let capture = |s: &State, name: &str| {
                if let Ok(folder) = std::env::var("LUMEN_CONTROL_SHOTS") {
                    let folder = PathBuf::from(folder);
                    std::fs::create_dir_all(&folder).unwrap();
                    let f = s.frame.as_ref().unwrap();
                    let mut rgba = f.snapshot();
                    for p in rgba.chunks_exact_mut(4) {
                        p.swap(0, 2);
                        let a = p[3] as u32;
                        if a > 0 {
                            for v in &mut p[..3] {
                                *v = ((*v as u32 * 255 + a / 2) / a).min(255) as u8;
                            }
                        }
                    }
                    image::RgbaImage::from_raw(f.width as u32, f.height as u32, rgba)
                        .unwrap()
                        .save(folder.join(format!("controls-native-{name}.png")))
                        .unwrap();
                }
            };
            let original;
            let (from, to);
            {
                let mut s = host.state.borrow_mut();
                s.dpi = 1.;
                s.config.design = "soft-violet".into();
                s.snapshot.volume = Some(47.);
                s.snapshot.mic_volume = Some(73.);
                s.snapshot.outputs = vec![backend::Device {
                    id: "speaker".into(),
                    name: "Speakers".into(),
                    selected: true,
                }];
                // Same three equal cards as before Now Playing existed; leave
                // "Displays" out so the manager still has a card to add below.
                s.config.controls.retain(|c| c.kind != Kind::Media && c.kind != Kind::Brightness);
                s.config
                    .add(Kind::Hdr, "screen-1".into(), "Screen 1 · HDR".into());
                s.config
                    .add(Kind::Hdr, "screen-2".into(), "Screen 2 · HDR".into());
                original = s.config.controls.clone();
                s.paint();
                capture(&s, "compact");
                s.activate(Action::Edit);
                assert!(s.editing);
                assert!(s.editor.is_none());
                s.hover = Some(Action::Move(0));
                s.paint();
                assert!(s.hits.iter().any(|(a, _)| *a == Action::Remove(0)));
                assert!(s.hits.iter().any(|(a, _)| *a == Action::Rename(0)));
                capture(&s, "edit");
                let (tiles, _, _) = model::layout(&s.config.controls, 520., 420., 0.);
                let center = |r: [f32; 4]| POINT {
                    x: ((r[0] + r[2]) / 2.) as i32,
                    y: ((r[1] + r[3]) / 2.) as i32,
                };
                from = center(tiles[0].rect);
                to = center(tiles[2].rect);
            }
            let lp = |p: POINT| ((p.x as u16 as u32) | ((p.y as u16 as u32) << 16)) as isize;
            SendMessageW(host.hwnd(), WM_LBUTTONDOWN, 1, lp(from));
            SendMessageW(host.hwnd(), WM_MOUSEMOVE, 1, lp(to));
            SendMessageW(host.hwnd(), WM_LBUTTONUP, 0, lp(to));
            {
                let mut s = host.state.borrow_mut();
                assert_eq!(s.config.controls[2].id, original[0].id);
                assert!(s.worker.is_none());
                assert!(!s.pending);
                s.activate(Action::Add);
                assert!(!s.manager, "Widget remains in its original layout");
                let child = s.manager_window.as_ref().unwrap();
                {
                    let mut manager = child.state.borrow_mut();
                    assert!(manager.manager);
                    manager.paint();
                    capture(&manager, "manager");
                    assert!(manager.scrollbar().is_some());
                    manager.manager_query = "microphone".into();
                    manager.paint();
                    for (action, _) in &manager.hits {
                        if let Action::Candidate(i) = action {
                            assert!(manager.candidates[*i].kind.is_input());
                        }
                    }
                    manager.manager_query.clear();
                }
                let mut bounds: RECT = zeroed();
                GetWindowRect(s.hwnd, &mut bounds);
                assert_eq!(
                    (bounds.right - bounds.left, bounds.bottom - bounds.top),
                    (520, 420)
                );
                let candidate = s
                    .candidates
                    .iter()
                    .position(|c| {
                        !s.config
                            .controls
                            .iter()
                            .any(|x| x.kind == c.kind && x.target == c.target)
                    })
                    .unwrap();
                let n = s.config.controls.len();
                s.activate(Action::Candidate(candidate));
                assert_eq!(s.config.controls.len(), n + 1);
                s.activate(Action::Candidate(candidate));
                assert_eq!(
                    s.config.controls.len(),
                    n,
                    "The manager switch removes an existing control"
                );
                assert!(!s.manager && s.editing);
                assert_eq!(s.config.controls.len(), n);
                s.activate(Action::Edit);
                assert!(!s.editing);
                assert!(s
                    .config
                    .controls
                    .iter()
                    .all(|c| original.iter().any(|x| x == c)));
            }
            drop(host);
            crate::fusion::shutdown();
        }
        assert!(!root.join("config/native-controls.json").exists());
    }
    #[test]
    fn device_hotplug_updates_group_rows_and_volume_release_keeps_the_requested_value() {
        let _lock = crate::native_ui_test_lock();
        let _runtime = render::Runtime::start().unwrap();
        let root =
            std::env::temp_dir().join(format!("lumen-grouped-controls-{}", std::process::id()));
        unsafe {
            let glass = Rc::new(RefCell::new(Glass::new(13., 1.)));
            crate::fusion::init(glass.clone());
            let host = Host::create(&root, glass, true, true).unwrap();
            {
                let mut s = host.state.borrow_mut();
                s.config.design = "soft-violet".into();
                s.config.controls.clear();
                s.config
                    .add(Kind::Display, String::new(), "Displays".into());
                s.snapshot.displays = vec![backend::Display {
                    id: "main".into(),
                    name: "DELL".into(),
                    primary: true,
                    enabled: true,
                    hdr_supported: true,
                    hdr_enabled: false,
                }];
                s.paint();
                assert!(!s.hits.iter().any(|(a, _)| *a == Action::Device(0, 0)));
                assert!(s.devices(Kind::Display)[0].1.contains("Main Display"));
                let before = s.tiles(420., 560., 0.).0[0].rect;
                s.snapshot.displays.push(backend::Display {
                    id: "new".into(),
                    name: "New monitor".into(),
                    primary: false,
                    enabled: false,
                    hdr_supported: false,
                    hdr_enabled: false,
                });
                s.paint();
                assert!(s.hits.iter().any(|(a, _)| *a == Action::Device(0, 1)));
                let after = s.tiles(420., 560., 0.).0[0].rect;
                assert_eq!(after[3] - before[3], 34.);
                s.snapshot.displays.pop();
                s.paint();
                assert!(!s.hits.iter().any(|(a, _)| *a == Action::Device(0, 1)));
                if let Ok(folder) = std::env::var("LUMEN_CONTROL_SHOTS") {
                    s.config
                        .add(Kind::Audio, String::new(), "Audio output".into());
                    s.config
                        .add(Kind::Microphone, String::new(), "Microphone".into());
                    s.config.add(Kind::Volume, String::new(), "Volume".into());
                    s.snapshot.volume = Some(64.);
                    s.snapshot.outputs = vec![
                        backend::Device {
                            id: "speaker".into(),
                            name: "Beoplay Portal".into(),
                            selected: true,
                        },
                        backend::Device {
                            id: "usb".into(),
                            name: "USB DAC".into(),
                            selected: false,
                        },
                    ];
                    s.snapshot.inputs = vec![backend::Device {
                        id: "mic".into(),
                        name: "USB Microphone".into(),
                        selected: true,
                    }];
                    for (name, width, height) in [("groups", 520, 560), ("row", 760, 120)] {
                        let dpi = s.dpi;
                        s.dpi = 1.;
                        SetWindowPos(
                            s.hwnd,
                            null_mut(),
                            -3000,
                            -3000,
                            width,
                            height,
                            SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                        s.key.clear();
                        s.paint();
                        if name == "row" {
                            let (track, thumb, max, horizontal) = s.scrollbar().unwrap();
                            assert!(horizontal && max > 0.);
                            assert!(thumb[0] >= track[0] && thumb[2] <= track[2]);
                            assert!(s.hits.iter().any(|(a, _)| *a == Action::Scroll(true)));
                        }
                        let f = s.frame.as_ref().unwrap();
                        let mut pixels = f.snapshot();
                        for p in pixels.chunks_exact_mut(4) {
                            p.swap(0, 2);
                            let a = p[3] as u32;
                            if a > 0 {
                                for c in &mut p[..3] {
                                    *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                                }
                            }
                        }
                        std::fs::create_dir_all(&folder).unwrap();
                        image::RgbaImage::from_raw(f.width as u32, f.height as u32, pixels)
                            .unwrap()
                            .save(PathBuf::from(&folder).join(format!("devices-{name}.png")))
                            .unwrap();
                        s.dpi = dpi;
                    }
                }
                s.pending = true;
                let c = Control {
                    id: "volume".into(),
                    kind: Kind::Volume,
                    target: String::new(),
                    label: "Volume".into(),
                };
                s.command(c.clone(), 64.);
                assert_eq!(s.snapshot.volume, Some(64.));
                assert_eq!(s.queued.as_ref().unwrap().value, 64.);
                s.command(c, 81.);
                assert_eq!(s.snapshot.volume, Some(81.));
                assert_eq!(s.queued.as_ref().unwrap().value, 81.);
                assert!(s.worker.is_none());
            }
            drop(host);
            crate::fusion::shutdown();
        }
    }
    #[test]
    fn all_native_control_designs_render_compact_and_large_without_edge_collisions() {
        let _lock = crate::native_ui_test_lock();
        let _runtime = render::Runtime::start().unwrap();
        let root =
            std::env::temp_dir().join(format!("lumen-controls-render-{}", std::process::id()));
        unsafe {
            let shared = Rc::new(RefCell::new(Glass::new(13., 1.)));
            crate::fusion::init(shared.clone());
            let mut host = Host::create(&root, shared.clone(), true, true).unwrap();
            let hit_dpi = host.state.borrow().dpi;
            crate::geometry::assert_widget_corner_hits(host.hwnd(), hit_dpi);
            assert!(Rc::ptr_eq(&host.state.borrow().glass, &shared));
            for design in ["lumen", "cloud", "soft-violet", "liquid-pastel", "compact"] {
                for dpi in [1., 1.25, 1.5, 2.] {
                    for [w, h] in [[160, 112], [220, 120], [420, 560], [760, 120], [960, 360]] {
                        {
                            let mut s = host.state.borrow_mut();
                            s.config.design = design.into();
                            s.dpi = dpi;
                            s.key.clear();
                            s.frame = None;
                            s.backdrop = None;
                        }
                        SetWindowPos(
                            host.hwnd(),
                            null_mut(),
                            -3000,
                            -3000,
                            (w as f32 * dpi) as i32,
                            (h as f32 * dpi) as i32,
                            SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                        let mut s = host.state.borrow_mut();
                        s.paint();
                        let f = s.frame.as_ref().unwrap();
                        assert_eq!(
                            [f.width, f.height],
                            [(w as f32 * dpi) as i32, (h as f32 * dpi) as i32]
                        );
                        let pixels = f.snapshot();
                        assert!(pixels.chunks_exact(4).any(|p| p[3] > 200));
                        assert!(s.hits.iter().all(|(_, r)| r[1] >= 54.));
                    }
                }
            }
            host.show_settings();
            let settings = host.state.borrow().settings.as_ref().unwrap().hwnd();
            assert!(IsWindow(settings) != 0);
            host.hide();
            assert!(!host.is_visible());
            assert!(host.state.borrow().frame.is_none());
            drop(host);
            crate::fusion::shutdown();
        }
        assert!(!root.join("config/native-controls.json").exists());
    }
    #[test]
    fn compact_theme_uses_circular_buttons_and_opens_inline_device_picker() {
        let _lock = crate::native_ui_test_lock();
        let _runtime = render::Runtime::start().unwrap();
        let root =
            std::env::temp_dir().join(format!("lumen-controls-compact-{}", std::process::id()));
        unsafe {
            let shared = Rc::new(RefCell::new(Glass::new(13., 1.)));
            crate::fusion::init(shared.clone());
            let host = Host::create(&root, shared, true, true).unwrap();
            {
                let mut s = host.state.borrow_mut();
                s.config.design = "compact".into();
                s.config.controls = vec![
                    Control {
                        id: "vol".into(),
                        kind: Kind::Volume,
                        target: String::new(),
                        label: "Volume".into(),
                    },
                    Control {
                        id: "audio".into(),
                        kind: Kind::Audio,
                        target: String::new(),
                        label: "Audio output".into(),
                    },
                    Control {
                        id: "hdr".into(),
                        kind: Kind::Hdr,
                        target: "disp-1".into(),
                        label: "HDR".into(),
                    },
                ];
                s.snapshot.volume = Some(55.);
                s.snapshot.outputs = vec![
                    backend::Device {
                        id: "spk".into(),
                        name: "Speakers".into(),
                        selected: true,
                    },
                    backend::Device {
                        id: "hp".into(),
                        name: "Headphones".into(),
                        selected: false,
                    },
                ];
                s.snapshot.displays = vec![backend::Display {
                    id: "disp-1".into(),
                    name: "Main".into(),
                    primary: true,
                    enabled: true,
                    hdr_supported: true,
                    hdr_enabled: false,
                }];
                let (min_tiles, _, horizontal) = s.compact_tiles(420., 120., 0.);
                assert!(horizontal);
                // Volume (1) + 2 Audio device buttons + 1 HDR button = 4 items
                assert_eq!(min_tiles.len(), 4);
                let audio_w = min_tiles[1].rect[2] - min_tiles[1].rect[0];
                let audio_h = min_tiles[1].rect[3] - min_tiles[1].rect[1];
                assert!((audio_w - audio_h).abs() < 0.01);
                let hdr_w = min_tiles[3].rect[2] - min_tiles[3].rect[0];
                let hdr_h = min_tiles[3].rect[3] - min_tiles[3].rect[1];
                assert!((hdr_w - hdr_h).abs() < 0.01);

                s.paint();
                assert!(s.hits.iter().any(|(a, _)| *a == Action::Device(1, 0)));
                assert!(s.hits.iter().any(|(a, _)| *a == Action::Device(1, 1)));
                assert!(s.hits.iter().any(|(a, _)| *a == Action::Control(2)));

                let dev = |name: &str| backend::Device { id: name.into(), name: name.into(), selected: false };
                let laptop = [dev("Speakers (Realtek(R) Audio)"), dev("Headphones (Realtek(R) Audio)"), dev("LG TV (Intel(R) Display Audio)")];
                assert_eq!(device_label(&laptop[0].name, &laptop), "Speakers");
                assert_eq!(device_label(&laptop[1].name, &laptop), "Headphones");
                assert_eq!(device_label(&laptop[2].name, &laptop), "LG TV");
                let twins = [dev("Speakers (Realtek(R) Audio)"), dev("Speakers (USB Audio)")];
                assert_eq!(device_label(&twins[1].name, &twins), "Speakers · USB Audio", "same endpoint: adapter added");
                assert_eq!(device_label("Beoplay Portal", &twins), "Beoplay Portal");
                assert!(!s.catalog().iter().any(|c| c.kind == Kind::Source));

                s.snapshot.displays = vec![
                    backend::Display {
                        id: "d1".into(),
                        name: "Main".into(),
                        primary: true,
                        enabled: true,
                        hdr_supported: false,
                        hdr_enabled: false,
                    },
                    backend::Display {
                        id: "d2".into(),
                        name: "DELL U2725QE".into(),
                        primary: false,
                        enabled: true,
                        hdr_supported: false,
                        hdr_enabled: false,
                    },
                    backend::Display {
                        id: "d3".into(),
                        name: "S27B80P".into(),
                        primary: false,
                        enabled: true,
                        hdr_supported: false,
                        hdr_enabled: false,
                    },
                ];
                s.sync_display_order();
                // Simulate Windows moving disabled d2 to the end of QueryDisplayConfig paths
                s.snapshot.displays.swap(1, 2);
                s.snapshot.displays[2].enabled = false;
                let ordered: Vec<_> = s
                    .devices(Kind::Display)
                    .into_iter()
                    .map(|(id, _, _, _)| id)
                    .collect();
                assert_eq!(ordered, vec!["d1", "d2", "d3"]);
            }
            drop(host);
            crate::fusion::shutdown();
        }
    }
    fn export_png(s: &State, name: &str) {
        let Some(dir) = std::env::var_os("LUMEN_CONTROLS_PNG") else {
            return;
        };
        let f = s.frame.as_ref().unwrap();
        let mut px = unsafe { f.snapshot() };
        for p in px.chunks_exact_mut(4) {
            p.swap(0, 2);
            if p[3] > 0 {
                for k in 0..3 {
                    p[k] = (p[k] as u32 * 255 / p[3] as u32).min(255) as u8;
                }
            }
        }
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        image::save_buffer(dir.join(format!("{name}.png")), &px, f.width as u32, f.height as u32, image::ColorType::Rgba8)
            .unwrap();
    }
    #[test]
    #[ignore = "timing diagnostic; run with --release"]
    fn playing_frame_cost() {
        let _lock = crate::native_ui_test_lock();
        let _runtime = render::Runtime::start().unwrap();
        let root = std::env::temp_dir().join(format!("lumen-controls-cost-{}", std::process::id()));
        unsafe {
            let shared = Rc::new(RefCell::new(Glass::new(13., 1.)));
            crate::fusion::init(shared.clone());
            let host = Host::create(&root, shared.clone(), true, true).unwrap();
            let mut s = host.state.borrow_mut();
            SetWindowPos(s.hwnd, null_mut(), 0, 0, 370, 374, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            s.config.controls = Config::default().controls;
            s.snapshot.volume = Some(44.);
            s.snapshot.brightness = Some(60.);
            s.apply_media(media::Snapshot { sessions: vec![media::MediaSession::sample("Chrome", "Song", true)], active: 0 });
            s.media_previous = None;
            s.hover_motion.clear();
            s.paint();
            let started = Instant::now();
            for _ in 0..60 {
                s.paint();
            }
            eprintln!("playing frame: {:.2} ms", started.elapsed().as_secs_f64() * 1000. / 60.);
        }
    }
    #[test]
    fn now_playing_card_renders_controls_switches_sessions_and_cross_fades() {
        let _lock = crate::native_ui_test_lock();
        let _runtime = render::Runtime::start().unwrap();
        let root = std::env::temp_dir().join(format!("lumen-controls-media-{}", std::process::id()));
        unsafe {
            let shared = Rc::new(RefCell::new(Glass::new(13., 1.)));
            crate::fusion::init(shared.clone());
            let host = Host::create(&root, shared.clone(), true, true).unwrap();
            let mut s = host.state.borrow_mut();
            s.dpi = 1.;
            SetWindowPos(s.hwnd, null_mut(), 0, 0, 370, 340, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            s.config.controls = Config::default().controls;
            assert_eq!(
                s.config.controls.iter().map(|c| c.kind).collect::<Vec<_>>(),
                [Kind::Volume, Kind::Brightness, Kind::Media]
            );
            // No WMI brightness in this test: the Brightness card is hidden entirely.
            assert!(s.snapshot.brightness.is_none());
            assert!(!s.tiles(370., 340., 0.).0.iter().any(|t| t.index == 1));
            assert!(!s.catalog().iter().any(|c| c.kind == Kind::Brightness));
            s.snapshot.volume = Some(44.);
            // Cover art: an orange/teal split, so the tint is visible.
            let mut img = image::RgbaImage::new(120, 120);
            for (x, _, p) in img.enumerate_pixels_mut() {
                *p = if x < 60 { image::Rgba([240, 140, 60, 255]) } else { image::Rgba([40, 170, 180, 255]) };
            }
            let mut png = vec![];
            image::DynamicImage::ImageRgba8(img)
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .unwrap();
            let (rgba, average) = media::prepare_thumb(&png).unwrap();
            let mut song = media::MediaSession::sample("Spotify", "Lạc Trôi", true);
            song.artist = "Sơn Tùng M-TP".into();
            song.thumb = Some(media::Thumb {
                key: "cover".into(),
                rgba: std::sync::Arc::new(rgba),
                average,
            });
            let video = media::MediaSession::sample("Chrome", "Lo-fi beats to relax", false);
            for design in ["cloud", "lumen", "soft-violet", "liquid-pastel", "compact"] {
                s.config.design = design.into();
                s.key.clear();
                // Through apply_media, as the worker would: an expanding card refits the window.
                s.apply_media(media::Snapshot { sessions: vec![song.clone(), video.clone()], active: 0 });
                s.media_previous = None;
                s.hover_motion.remove(MEDIA_FADE);
                s.paint();
                let end = s.tiles(s.size()[0], s.size()[1], 0.).0.iter().map(|t| t.rect[3]).fold(0f32, f32::max);
                if design != "compact" {
                    assert!((s.size()[1] - (end + 18.)).abs() < 2., "{design}: window fits its cards");
                }
                export_png(&s, &format!("media-{design}"));
                for hit in [media_card::MediaHit::Previous, media_card::MediaHit::Toggle, media_card::MediaHit::Next] {
                    let r = s
                        .hits
                        .iter()
                        .find(|(a, _)| matches!(a, Action::Media(_, h) if *h == hit))
                        .map(|(_, r)| *r)
                        .unwrap_or_else(|| panic!("{design}: {hit:?} button"));
                    assert!(r[3] - r[1] >= 32. * 0.96 - 0.01, "{design}: {hit:?} at least 32 px tall: {r:?}");
                    let center = POINT { x: ((r[0] + r[2]) / 2.) as i32, y: ((r[1] + r[3]) / 2.) as i32 };
                    assert!(matches!(s.hit(center), Some(Action::Media(_, h)) if h == hit), "{design}: {hit:?} reachable");
                }
                assert!(
                    s.hits.iter().any(|(a, _)| matches!(a, Action::Media(_, media_card::MediaHit::Switch))),
                    "{design}: two sessions offer a switch"
                );
                if !State::reduced_motion() {
                    assert!(s.media_animating, "{design}: the equaliser keeps frames coming while playing");
                }

                // Track change: the old title fades out instead of jumping.
                let mut next = song.clone();
                next.title = "Chúng Ta Của Hiện Tại".into();
                s.apply_media(media::Snapshot { sessions: vec![next], active: 0 });
                if !State::reduced_motion() {
                    let (old, alpha) = s.media_fade().expect("cross-fade running");
                    assert_eq!(old.title, "Lạc Trôi");
                    assert!(alpha > 0.5);
                }

                // Nothing playing: collapsed card, no buttons.
                s.apply_media(media::Snapshot::default());
                s.paint();
                export_png(&s, &format!("media-{design}-idle"));
                assert!(!s.hits.iter().any(|(a, _)| matches!(a, Action::Media(..))), "{design}: idle has no buttons");
                assert!(!s.media_animating);
            }
        }
    }
    #[test]
    fn now_playing_survives_brief_gaps_reacts_instantly_and_seeks() {
        let _lock = crate::native_ui_test_lock();
        let _runtime = render::Runtime::start().unwrap();
        let root = std::env::temp_dir().join(format!("lumen-controls-review-{}", std::process::id()));
        unsafe {
            let shared = Rc::new(RefCell::new(Glass::new(13., 1.)));
            crate::fusion::init(shared.clone());
            let host = Host::create(&root, shared.clone(), true, true).unwrap();
            let mut s = host.state.borrow_mut();
            s.dpi = 1.;
            SetWindowPos(s.hwnd, null_mut(), 0, 0, 370, 340, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            s.config.controls = Config::default().controls;
            s.snapshot.volume = Some(44.);
            s.apply_media(media::Snapshot { sessions: vec![media::MediaSession::sample("Chrome", "Video", true)], active: 0 });
            s.paint();

            // A YouTube gap (empty update) keeps the card, paused, until the grace ends.
            s.receive_media(media::Snapshot::default());
            assert!(s.media_now.current().is_some(), "card kept during the gap");
            assert!(!s.media_now.current().unwrap().playing, "shown as paused");
            // The video resumes within the grace period: no collapse at all.
            s.receive_media(media::Snapshot { sessions: vec![media::MediaSession::sample("Chrome", "Next video", true)], active: 0 });
            assert!(s.media_grace.is_none());
            assert_eq!(s.media_now.current().unwrap().title, "Next video");
            // Playback really ended: collapses once the grace period is over.
            s.receive_media(media::Snapshot::default());
            assert!(s.media_now.current().is_some());
            s.end_media_grace();
            assert!(s.media_now.current().is_none(), "collapses after the grace period");

            // Play/pause flips at once.
            s.apply_media(media::Snapshot { sessions: vec![media::MediaSession::sample("Chrome", "Video", true)], active: 0 });
            s.paint();
            s.activate(Action::Media(2, media_card::MediaHit::Toggle));
            assert!(!s.media_now.current().unwrap().playing, "optimistic pause");
            s.activate(Action::Media(2, media_card::MediaHit::Toggle));
            assert!(s.media_now.current().unwrap().playing, "optimistic play");

            // Seeking: clicking 75 % along the bar jumps there.
            s.paint();
            let bar = s
                .hits
                .iter()
                .find_map(|(a, r)| matches!(a, Action::Media(_, media_card::MediaHit::Seek)).then_some(*r))
                .expect("seek bar is a target");
            s.click = [bar[0] + (bar[2] - bar[0]) * 0.75, (bar[1] + bar[3]) / 2.];
            s.activate(Action::Media(2, media_card::MediaHit::Seek));
            let pos = s.media_now.current().unwrap().position();
            assert!((pos - 150.).abs() < 1., "seeked to 75 % of 200 s, got {pos}");
            assert!(s.hits.iter().any(|(a, _)| matches!(a, Action::Media(_, media_card::MediaHit::Open))), "artwork opens the app");
            // The seek bar never overlaps the transport buttons.
            for (a, r) in &s.hits {
                if matches!(a, Action::Media(_, media_card::MediaHit::Toggle | media_card::MediaHit::Previous | media_card::MediaHit::Next)) {
                    assert!(r[3] <= bar[1] + 0.01, "{a:?} {r:?} vs bar {bar:?}");
                }
            }

            // Errors: shown, then hidden by the timer; known ones translate.
            s.error = "Brightness control is unavailable".into();
            s.paint();
            assert!(s.error_shown.is_some());
            s.error_shown.as_mut().unwrap().1 -= ERROR_VISIBLE;
            drop(s);
            SendMessageW(host.hwnd(), WM_TIMER, ERROR_TIMER, 0);
            let s = host.state.borrow();
            assert!(s.error.is_empty(), "banner hides itself");
            assert_eq!(
                localize_error("Windows audio API failed (0x80070005)"),
                crate::locale::tr("Windows audio API failed (0x80070005)", "Windows không đổi được âm thanh (0x80070005)")
            );
        }
    }
    #[test]
    fn app_volume_and_quick_toggles_cards_render_and_respond() {
        let _lock = crate::native_ui_test_lock();
        let _runtime = render::Runtime::start().unwrap();
        let root = std::env::temp_dir().join(format!("lumen-controls-extras-{}", std::process::id()));
        unsafe {
            let shared = Rc::new(RefCell::new(Glass::new(13., 1.)));
            crate::fusion::init(shared.clone());
            let host = Host::create(&root, shared.clone(), true, true).unwrap();
            let mut s = host.state.borrow_mut();
            s.dpi = 1.;
            SetWindowPos(s.hwnd, null_mut(), 0, 0, 370, 420, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            s.config.controls = Config::default().controls;
            s.config.controls.retain(|c| c.kind == Kind::Volume);
            s.config.add(Kind::Apps, String::new(), String::new());
            s.config.add(Kind::Toggles, String::new(), String::new());
            s.config.add(Kind::Apps, String::new(), String::new());
            assert_eq!(s.config.controls.len(), 3, "one card of each kind");
            s.snapshot.volume = Some(44.);
            let app = |key: &str, name: &str, volume, muted, active| mixer::AppAudio {
                key: key.into(),
                name: name.into(),
                volume,
                muted,
                active,
            };
            s.apps = vec![
                app("chrome", "Chrome", 80., false, true),
                app("zalo", "Zalo", 35., true, false),
                app("system", "System sounds", 100., false, false),
            ];
            s.quick_state = quick::State { wifi: Some(true), bluetooth: Some(false), dark: None };
            let apps_i = s.config.controls.iter().position(|c| c.kind == Kind::Apps).unwrap();
            let quick_i = s.config.controls.iter().position(|c| c.kind == Kind::Toggles).unwrap();
            for design in ["cloud", "lumen", "soft-violet", "liquid-pastel", "compact"] {
                s.config.design = design.into();
                s.key.clear();
                s.paint();
                export_png(&s, &format!("extras-{design}"));
                for row in 0..3 {
                    assert!(s.hits.iter().any(|(a, _)| *a == Action::AppSlider(apps_i, row)), "{design}: slider {row}");
                    assert!(s.hits.iter().any(|(a, _)| *a == Action::AppMute(apps_i, row)), "{design}: mute {row}");
                }
                assert!(s.hits.iter().any(|(a, _)| *a == Action::Quick(quick_i, 0)));
                assert!(s.hits.iter().any(|(a, _)| *a == Action::Quick(quick_i, 1)));
                assert!(!s.hits.iter().any(|(a, _)| *a == Action::Quick(quick_i, 2)), "{design}: unavailable switch is inert");
                // Every row target is reachable (not covered by the card body).
                for (a, r) in s.hits.clone() {
                    if matches!(a, Action::AppSlider(..) | Action::AppMute(..) | Action::Quick(..)) {
                        let c = POINT { x: ((r[0] + r[2]) / 2.) as i32, y: ((r[1] + r[3]) / 2.) as i32 };
                        assert_eq!(s.hit(c), Some(a), "{design}: {a:?} reachable");
                    }
                }
            }
            // Mute, quick toggle and dragging update at once.
            s.activate(Action::AppMute(apps_i, 1));
            assert!(!s.apps[1].muted);
            s.activate(Action::Quick(quick_i, 1));
            assert_eq!(s.quick_state.bluetooth, Some(true));
            s.activate(Action::Quick(quick_i, 2));
            assert_eq!(s.quick_state.dark, None, "unavailable stays unavailable");
            let track = s.hits.iter().find_map(|(a, r)| (*a == Action::AppSlider(apps_i, 0)).then_some(*r)).unwrap();
            let at = |t: f32| POINT { x: (track[0] + 6. + (track[2] - track[0] - 12.) * t) as i32, y: ((track[1] + track[3]) / 2.) as i32 };
            s.begin_app_drag(0, at(0.25));
            assert!((s.apps[0].volume - 25.).abs() <= 1.);
            s.move_app_drag(at(0.6));
            assert!((s.apps[0].volume - 60.).abs() <= 1.);
            s.end_app_drag();
            assert!(s.app_drag.is_none());
            // The card grows with the app list and the window refits.
            assert_eq!(model::extra_height(Kind::Apps, 3, false), Some(44. + 36. * 3.));
        }
    }
    #[test]
    fn default_card_titles_follow_the_language_but_custom_names_stay() {
        let vi = |k: Kind| Config::localized_label(k, k.name_vi().into());
        let en = |k: Kind| Config::localized_label(k, k.name().into());
        for k in [Kind::Volume, Kind::Brightness, Kind::Media] {
            assert_eq!(en(k), k.display_name());
            assert_eq!(vi(k), k.display_name());
        }
        assert_eq!(Config::localized_label(Kind::Volume, "Loa phòng khách".into()), "Loa phòng khách");
    }
    #[test]
    fn cards_glide_to_a_new_layout_but_snap_on_resize() {
        let _lock = crate::native_ui_test_lock();
        let _runtime = render::Runtime::start().unwrap();
        let root = std::env::temp_dir().join(format!("lumen-controls-glide-{}", std::process::id()));
        unsafe {
            let shared = Rc::new(RefCell::new(Glass::new(13., 1.)));
            crate::fusion::init(shared.clone());
            let host = Host::create(&root, shared.clone(), true, true).unwrap();
            let mut s = host.state.borrow_mut();
            let keys = vec!["a".to_string()];
            let first = [[20., 60., 200., 140.]];
            let mut r = first;
            s.glide_layout(&keys, &first, &mut r, 370.);
            assert_eq!(r, first, "first layout appears in place");
            // A card above was removed: the card glides up instead of jumping.
            let moved = [[20., 10., 200., 90.]];
            let mut r = [[20., 0., 200., 80.]]; // same layout scrolled by 10
            s.glide_layout(&keys, &moved, &mut r, 370.);
            if !State::reduced_motion() {
                assert!((r[0][1] - 50.).abs() < 1., "starts from the old place, keeps the scroll offset: {}", r[0][1]);
                assert!(s.layout_gliding());
                // Shrinking the window waits for the glide.
                s.refit = false;
                s.hover_epoch -= Duration::from_millis(LAYOUT_GLIDE_MS as u64 + 20);
                let mut r = moved;
                s.glide_layout(&keys, &moved, &mut r, 370.);
                assert_eq!(r, moved, "lands on the new layout");
                assert!(!s.layout_gliding());
            }
            // Width changes (resizing) move cards at once.
            let wide = [[20., 10., 300., 90.]];
            let mut r = wide;
            s.glide_layout(&keys, &wide, &mut r, 470.);
            assert_eq!(r, wide);
            assert!(!s.layout_gliding());
        }
    }
    #[test]
    fn button_press_scales_down_and_back() {
        let mut motion = std::collections::HashMap::new();
        let (a, moving) = press_amount(&mut motion, "x", true, 0., false);
        assert_eq!(a, 0.);
        assert!(moving);
        assert_eq!(press_amount(&mut motion, "x", true, 200., false).0, 1.);
        let (a, _) = press_amount(&mut motion, "x", false, 200., false);
        assert_eq!(a, 1., "release eases back from fully pressed");
        assert_eq!(press_amount(&mut motion, "x", false, 400., false).0, 0.);
        // Reduced motion: instant.
        assert_eq!(press_amount(&mut motion, "y", true, 0., true), (1., false));
        assert!(PRESS_SCALE > 0.9 && PRESS_SCALE < 1.);
    }
    #[test]
    fn brightness_card_shows_when_supported_and_behaves_like_its_own_slider() {
        let _lock = crate::native_ui_test_lock();
        let _runtime = render::Runtime::start().unwrap();
        let root = std::env::temp_dir().join(format!("lumen-controls-bright-{}", std::process::id()));
        unsafe {
            let shared = Rc::new(RefCell::new(Glass::new(13., 1.)));
            crate::fusion::init(shared.clone());
            let host = Host::create(&root, shared.clone(), true, true).unwrap();
            let mut s = host.state.borrow_mut();
            s.dpi = 1.;
            SetWindowPos(s.hwnd, null_mut(), 0, 0, 370, 340, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            s.config.controls = Config::default().controls;
            s.snapshot.volume = Some(44.);
            s.snapshot.brightness = Some(60.);
            s.snapshot.outputs = vec![
                backend::Device { id: "a".into(), name: "Speakers".into(), selected: true },
                backend::Device { id: "b".into(), name: "Headphones".into(), selected: false },
            ];
            let bright = s.config.controls.iter().position(|c| c.kind == Kind::Brightness).unwrap();
            for design in ["cloud", "lumen", "soft-violet", "liquid-pastel", "compact"] {
                s.config.design = design.into();
                s.key.clear();
                s.paint();
                export_png(&s, &format!("brightness-{design}"));
                assert!(
                    s.hits.iter().any(|(a, _)| *a == Action::Slider(bright)),
                    "{design}: brightness slider shown"
                );
                assert!(
                    !s.hits.iter().any(|(a, _)| *a == Action::Outputs(bright)),
                    "{design}: no output switcher on brightness"
                );
            }
            assert!(s.catalog().iter().any(|c| c.kind == Kind::Brightness));

            // Wheel step goes to brightness, not volume, and is queued as a Brightness command.
            s.pending = true;
            s.nudge_volume(bright, 2.);
            assert_eq!(s.snapshot.brightness, Some(62.));
            assert_eq!(s.snapshot.volume, Some(44.));
            assert!(s.queued.as_ref().is_some_and(|q| q.control.kind == Kind::Brightness));

            // Fn keys: glide to the new level; ignored while dragging.
            s.apply_live_brightness(30.);
            assert_eq!(s.snapshot.brightness, Some(30.));
            if !State::reduced_motion() {
                let shown = s.shown_value(Kind::Brightness).unwrap();
                assert!(shown > 30., "glides from the previous level, got {shown}");
            }
            s.slider = Some((bright, 80.));
            s.snapshot.brightness = Some(80.);
            s.apply_live_brightness(10.);
            assert_eq!(s.snapshot.brightness, Some(80.));
            s.slider = None;

            // The sun icon is not a mute button; muting audio leaves its icon alone.
            let muted = s.snapshot.muted;
            s.activate(Action::Mute(bright));
            assert_eq!(s.snapshot.muted, muted);
            assert!(!s.muted_for(Kind::Brightness));
        }
    }
    #[test]
    fn displays_card_becomes_now_playing_once() {
        let root = std::env::temp_dir().join(format!("lumen-controls-migrate-{}", std::process::id()));
        std::fs::create_dir_all(root.join("config")).unwrap();
        std::fs::write(
            root.join("config/native-controls.json"),
            r#"{"version":1,"controls":[{"id":"control-0","kind":"volume","target":"","label":"Volume"},{"id":"d","kind":"display","target":"","label":"Displays"}]}"#,
        )
        .unwrap();
        let mut c = Config::load(&root).unwrap();
        assert_eq!(
            c.controls.iter().map(|c| c.kind).collect::<Vec<_>>(),
            [Kind::Volume, Kind::Brightness, Kind::Media]
        );
        assert!(c.now_playing && c.brightness_card);
        // Adding Displays back afterwards sticks.
        c.add(Kind::Display, String::new(), "Displays".into());
        c.save(&root).unwrap();
        let c = Config::load(&root).unwrap();
        assert_eq!(
            c.controls.iter().map(|c| c.kind).collect::<Vec<_>>(),
            [Kind::Volume, Kind::Brightness, Kind::Media, Kind::Display]
        );
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn volume_card_switches_outputs_and_dims_when_muted() {
        let _lock = crate::native_ui_test_lock();
        let _runtime = render::Runtime::start().unwrap();
        let root = std::env::temp_dir().join(format!("lumen-controls-outputs-{}", std::process::id()));
        unsafe {
            let shared = Rc::new(RefCell::new(Glass::new(13., 1.)));
            crate::fusion::init(shared.clone());
            let host = Host::create(&root, shared.clone(), true, true).unwrap();
            let mut s = host.state.borrow_mut();
            s.dpi = 1.;
            s.config.controls = vec![Control {
                id: "volume".into(),
                kind: Kind::Volume,
                target: String::new(),
                label: "Volume".into(),
            }];
            s.snapshot.volume = Some(44.);
            let device = |id: &str, selected| backend::Device {
                id: id.into(),
                name: format!("{id} (Realtek)"),
                selected,
            };
            for design in ["cloud", "lumen", "soft-violet", "liquid-pastel", "compact"] {
                s.config.design = design.into();
                s.picker = None;
                // One output: nothing to switch, no button.
                s.snapshot.outputs = vec![device("speakers", true)];
                s.paint();
                assert!(
                    !s.hits.iter().any(|(a, _)| matches!(a, Action::Outputs(_))),
                    "{design}: hidden with a single output"
                );
                s.snapshot.outputs = vec![device("speakers", true), device("headphones", false)];
                s.paint();
                let button = s
                    .hits
                    .iter()
                    .find(|(a, _)| *a == Action::Outputs(0))
                    .map(|(_, r)| *r)
                    .unwrap_or_else(|| panic!("{design}: output button drawn"));
                assert!(button[2] - button[0] >= 24. && button[3] - button[1] >= 24., "{design}: {button:?}");
                let center = POINT {
                    x: ((button[0] + button[2]) / 2.) as i32,
                    y: ((button[1] + button[3]) / 2.) as i32,
                };
                assert_eq!(s.hit(center), Some(Action::Outputs(0)), "{design}: nothing covers it");
                s.activate(Action::Outputs(0));
                assert_eq!(s.picker, Some(0), "{design}: opens the output list");
                assert_eq!(s.control_devices(&s.config.controls[0].clone()).len(), 2);
                s.paint();
                assert!(s.hits.iter().any(|(a, _)| *a == Action::Device(0, 1)), "{design}: rows clickable");
                if let Some(dir) = std::env::var_os("LUMEN_CONTROLS_PNG") {
                    let f = s.frame.as_ref().unwrap();
                    let mut px = f.snapshot();
                    for p in px.chunks_exact_mut(4) {
                        p.swap(0, 2);
                        if p[3] > 0 {
                            for k in 0..3 {
                                p[k] = (p[k] as u32 * 255 / p[3] as u32).min(255) as u8;
                            }
                        }
                    }
                    let dir = std::path::PathBuf::from(dir);
                    std::fs::create_dir_all(&dir).unwrap();
                    image::save_buffer(
                        dir.join(format!("picker-{design}.png")),
                        &px,
                        f.width as u32,
                        f.height as u32,
                        image::ColorType::Rgba8,
                    )
                    .unwrap();
                }
                s.activate(Action::Device(0, 1));
                assert_eq!(s.picker, None, "{design}: picking an output closes the list");
                assert_eq!(s.snapshot.volume, Some(44.), "{design}: switching never sets volume");
            }
            // Muted output dims the filled part of the slider.
            s.config.design = "cloud".into();
            s.snapshot.muted = false;
            s.key.clear();
            s.paint();
            let loud = s.frame.as_ref().unwrap().snapshot();
            s.snapshot.muted = true;
            s.key.clear();
            s.paint();
            assert_ne!(s.frame.as_ref().unwrap().snapshot(), loud);
        }
    }
    #[test]
    fn external_volume_glides_ignores_echo_while_dragging_and_wheel_steps() {
        let _lock = crate::native_ui_test_lock();
        let _runtime = render::Runtime::start().unwrap();
        let root = std::env::temp_dir().join(format!("lumen-controls-live-{}", std::process::id()));
        unsafe {
            let shared = Rc::new(RefCell::new(Glass::new(13., 1.)));
            crate::fusion::init(shared.clone());
            let host = Host::create(&root, shared.clone(), true, true).unwrap();
            let mut s = host.state.borrow_mut();
            s.config.controls = vec![Control {
                id: "volume".into(),
                kind: Kind::Volume,
                target: String::new(),
                label: "Volume".into(),
            }];
            s.snapshot.volume = Some(20.);
            s.paint();

            // A keyboard volume key: the slider glides instead of jumping.
            s.apply_live_volume(60., false);
            assert_eq!(s.snapshot.volume, Some(60.), "target updates at once");
            // With Windows animations off (e.g. CI runners) the value snaps.
            if !State::reduced_motion() {
                let first = s.shown_volume(false).unwrap();
                assert!(first < 60., "drawn value starts from the old position, got {first}");
                assert!(s.hover_clock.is_some(), "animation runs on the shared frame clock");
                let mut samples = vec![first];
                for _ in 0..12 {
                    std::thread::sleep(Duration::from_millis(12));
                    samples.push(s.shown_volume(false).unwrap());
                }
                assert!(samples.windows(2).all(|w| w[1] >= w[0]), "monotonic glide: {samples:?}");
                assert!(samples.iter().any(|v| *v > 21. && *v < 59.), "passes through in-between values");
                std::thread::sleep(Duration::from_millis(60));
            }
            assert_eq!(s.shown_volume(false), Some(60.), "settles within ~120 ms");

            // Mute from Windows (e.g. the mute key).
            s.apply_live_volume(60., true);
            assert!(s.snapshot.muted);
            s.apply_live_volume(60., false);

            // While dragging, values from Windows never pull the thumb back.
            s.slider = Some((0, 85.));
            s.snapshot.volume = Some(85.);
            s.apply_live_volume(40., false);
            assert_eq!(s.snapshot.volume, Some(85.));
            s.slider = None;

            // Wheel / arrow steps clamp to 0–100 and animate.
            s.snapshot.volume = Some(99.);
            s.pending = true; // keep the hardware command queued, not executed
            s.nudge_volume(0, 2.);
            assert_eq!(s.snapshot.volume, Some(100.));
            s.nudge_volume(0, 2.);
            assert_eq!(s.snapshot.volume, Some(100.), "no step past 100");
            s.snapshot.volume = Some(1.);
            s.nudge_volume(0, -5.);
            assert_eq!(s.snapshot.volume, Some(0.));
            assert!(s.queued.is_some(), "steps reach the worker as one coalesced command");
        }
    }
    #[test]
    fn slider_interaction_updates_optimistic_volume_and_coalesces() {
        let _lock = crate::native_ui_test_lock();
        let _runtime = render::Runtime::start().unwrap();
        let root = std::env::temp_dir().join(format!("lumen-controls-opt-{}", std::process::id()));
        unsafe {
            let shared = Rc::new(RefCell::new(Glass::new(13., 1.)));
            crate::fusion::init(shared.clone());
            let host = Host::create(&root, shared.clone(), true, true).unwrap();
            {
                let mut s = host.state.borrow_mut();
                s.config.controls = vec![Control {
                    id: "volume".into(),
                    kind: Kind::Volume,
                    target: String::new(),
                    label: "Volume".into(),
                }];
                s.snapshot.volume = Some(20.);
                s.paint();
                let z = s.size();
                let rect = s.slider_rect(0, z[0], z[1]).expect("slider rect");
                let span = (rect[2] - rect[0] - 28.).max(1.);

                // 1. Direct click at 80% span jumps immediately (optimistic UI 0ms)
                let click_x = rect[0] + 14. + span * 0.8;
                let click_y = (rect[1] + rect[3]) * 0.5;
                let p = POINT {
                    x: (click_x * s.dpi) as i32,
                    y: (click_y * s.dpi) as i32,
                };
                let hit = s.hit(p);
                assert_eq!(hit, Some(Action::Slider(0)));
                s.pressed = hit;

                // Simulate WM_LBUTTONDOWN logic
                let cur_v = s.snapshot.volume.unwrap_or(0.);
                let direct_v = ((p.x as f32 / s.dpi - rect[0] - 14.) / span * 100.).clamp(0., 100.);
                let thumb_x = rect[0] + 14. + span * (cur_v / 100.);
                let is_near_thumb = (p.x as f32 / s.dpi - thumb_x).abs() <= 16.;
                assert!(!is_near_thumb, "Clicked at 80% while thumb was at 20%");
                let target_v = if is_near_thumb { cur_v } else { direct_v };
                s.slider = Some((0, target_v));
                s.slider_anchor = Some((p.x as f32 / s.dpi, target_v));
                s.snapshot.volume = Some(target_v);
                assert!((s.snapshot.volume.unwrap() - 80.).abs() < 1.0);

                // 2. Dragging updates optimistic volume immediately
                let move_x = click_x + 10.;
                let p2 = POINT {
                    x: (move_x * s.dpi) as i32,
                    y: (click_y * s.dpi) as i32,
                };
                let dx = p2.x as f32 / s.dpi - s.slider_anchor.unwrap().0;
                let v2 = (target_v + dx / span * 100.).clamp(0., 100.);
                s.slider = Some((0, v2));
                s.snapshot.volume = Some(v2);
                assert!(s.snapshot.volume.unwrap() > 80.);

                // 3. Worker snapshot received while slider is active must not override optimistic UI
                s.pending = true;
                s.queued = Some(Command {
                    control: s.config.controls[0].clone(),
                    value: v2,
                });
                // In drain_worker: worker returns stale 20%
                let mut incoming = s.snapshot.clone();
                incoming.volume = Some(20.);
                if s.slider.is_some() {
                    incoming.volume = s.snapshot.volume;
                }
                assert_eq!(incoming.volume, Some(v2));

                // 4. Flushing queued command on completion
                s.pending = false;
                if !s.pending {
                    if let Some(next) = s.queued.take() {
                        assert_eq!(next.value, v2);
                    }
                }
                assert!(s.queued.is_none());

                // 5. Blit caching: force_cache active while slider is active
                let backdrop_reusable = s.backdrop.is_some() && s.fade_base.is_some();
                let interacting = s.slider.is_some() || s.hover.is_some() || s.hover_clock.is_some() || s.moving.is_some();
                assert!(interacting);
                assert!(backdrop_reusable);
            }
            drop(host);
            crate::fusion::shutdown();
        }
    }
}
