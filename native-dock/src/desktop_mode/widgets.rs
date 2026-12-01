//! 4-Card Square Desktop Widget Cluster for Lumina Desktop Mode (Pro) — v2 Polish.
//! - Cached frosted wallpaper backdrops (`background: Option<Buffer>`) so periodic
//!   ticks never re-blur the wallpaper.
//! - Dirty-only repaints (Calendar on day change, Battery on %/AC change, System on
//!   rounded % change, Clock once per second).
//! - Smooth anti-aliased 2x SVG Analog Clock dial (60 ticks + 12 numerals) and
//!   smooth SVG circular Battery Ring (zero jaggies).
use super::{config::Config, icons, rgb, taskbar::primary_monitor_rect};
use crate::{
    compositor::Buffer,
    glass::Glass,
    model::wide,
    render::{self, Canvas},
};
use std::{
    cell::RefCell,
    mem::{size_of, zeroed},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    rc::Rc,
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{
        LibraryLoader::GetModuleHandleW,
        Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
        SystemInformation::{GetLocalTime, GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::GetSystemTimes,
    },
    UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
};

const CARD_SIZE_DIP: f32 = 160.0;
const CARD_RADIUS_DIP: f32 = 26.0;
const GRID_GAP_DIP: f32 = 14.0;
const GRID_TOP_DIP: f32 = 46.0;
const GRID_RIGHT_DIP: f32 = 24.0;
const TIMER_TICK: usize = 1;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CardKind {
    Calendar = 0,
    Clock = 1,
    Battery = 2,
    System = 3,
}

impl CardKind {
    const ALL: [Self; 4] = [Self::Calendar, Self::Clock, Self::Battery, Self::System];
}

struct CardHost {
    state: Box<RefCell<CardState>>,
    hwnd: HWND,
    kind: CardKind,
}

struct CardState {
    hwnd: HWND,
    root: PathBuf,
    kind: CardKind,
    glass: Rc<RefCell<Glass>>,
    dpi: f32,
    light: bool,
    visible: bool,
    frame: Option<Buffer>,
    background: Option<Buffer>,
    bg_key: String,
    // Cached live metrics for dirty-only repaints
    last_day: u16,
    battery_pct: u8,
    charging: bool,
    cpu_pct: f32,
    ram_pct: f32,
    prev_idle: u64,
    prev_kernel: u64,
    prev_user: u64,
}

pub struct WidgetCluster {
    cards: Vec<CardHost>,
}

impl WidgetCluster {
    pub unsafe fn create(
        root: &Path,
        glass: Rc<RefCell<Glass>>,
        config: &Config,
    ) -> Result<Self, String> {
        let class = wide("LumenDesktopModeCard");
        let instance = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(card_proc),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..zeroed()
        };
        if RegisterClassW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            return Err(std::io::Error::last_os_error().to_string());
        }

        let (mon, dpi) = primary_monitor_rect();
        let sz = (CARD_SIZE_DIP * dpi).round() as i32;
        let mut cards = Vec::with_capacity(4);

        for kind in CardKind::ALL {
            let [x, y] = config.widget_positions[kind as usize]
                .unwrap_or_else(|| default_card_pos(mon, dpi, kind));
            let mut state = Box::new(RefCell::new(CardState {
                hwnd: null_mut(),
                root: root.to_path_buf(),
                kind,
                glass: glass.clone(),
                dpi,
                light: config.theme.is_light(),
                visible: false,
                frame: None,
                background: None,
                bg_key: String::new(),
                last_day: 0,
                battery_pct: 100,
                charging: false,
                cpu_pct: 0.0,
                ram_pct: 0.0,
                prev_idle: 0,
                prev_kernel: 0,
                prev_user: 0,
            }));

            let ex = crate::gpu::window_ex_style() | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let hwnd = CreateWindowExW(
                ex,
                class.as_ptr(),
                wide("Lumina Desktop Card").as_ptr(),
                WS_POPUP,
                x,
                y,
                sz,
                sz,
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
                let wd = GetDpiForWindow(hwnd);
                if wd > 0 {
                    s.dpi = wd as f32 / 96.0;
                }
                s.sample_metrics();
            }
            crate::desktop_layer::register(hwnd, true);
            cards.push(CardHost { state, hwnd, kind });
        }

        Ok(Self { cards })
    }

    pub fn hwnds(&self) -> Vec<HWND> {
        self.cards.iter().map(|c| c.hwnd).collect()
    }

    pub unsafe fn sync(&mut self, config: &Config) {
        let light = config.theme.is_light();
        for card in &mut self.cards {
            let want = config.enabled
                && config.widgets_enabled
                && match card.kind {
                    CardKind::Calendar => config.widget_calendar,
                    CardKind::Clock => config.widget_clock,
                    CardKind::Battery => config.widget_battery,
                    CardKind::System => config.widget_system,
                };
            let mut s = card.state.borrow_mut();
            let mut dirty = false;
            if s.light != light {
                s.light = light;
                s.bg_key.clear();
                dirty = true;
            }
            if want {
                if !s.visible {
                    s.visible = true;
                    s.sample_metrics();
                    ShowWindow(card.hwnd, SW_SHOWNOACTIVATE);
                    crate::desktop_layer::pin(card.hwnd);
                    let interval = match card.kind {
                        CardKind::Clock => 1000,
                        CardKind::System => 2000,
                        CardKind::Battery => 4000,
                        CardKind::Calendar => 30_000,
                    };
                    SetTimer(card.hwnd, TIMER_TICK, interval, None);
                    dirty = true;
                }
                if dirty {
                    InvalidateRect(card.hwnd, null(), 0);
                }
            } else if s.visible {
                s.visible = false;
                KillTimer(card.hwnd, TIMER_TICK);
                ShowWindow(card.hwnd, SW_HIDE);
            }
        }
    }

    pub unsafe fn hide_all(&mut self) {
        for card in &mut self.cards {
            let mut s = card.state.borrow_mut();
            if s.visible {
                s.visible = false;
                KillTimer(card.hwnd, TIMER_TICK);
                ShowWindow(card.hwnd, SW_HIDE);
            }
        }
    }

    pub unsafe fn pin_to_desktop(&self) {
        for card in &self.cards {
            if card.state.borrow().visible {
                crate::desktop_layer::pin(card.hwnd);
            }
        }
    }

    pub unsafe fn on_display_change(&mut self, config: &Config) {
        let (mon, dpi) = primary_monitor_rect();
        let sz = (CARD_SIZE_DIP * dpi).round() as i32;
        for card in &mut self.cards {
            let [x, y] = config.widget_positions[card.kind as usize]
                .unwrap_or_else(|| default_card_pos(mon, dpi, card.kind));
            let mut s = card.state.borrow_mut();
            s.dpi = dpi;
            s.bg_key.clear();
            SetWindowPos(card.hwnd, null_mut(), x, y, sz, sz, SWP_NOZORDER | SWP_NOACTIVATE);
            if s.visible {
                InvalidateRect(card.hwnd, null(), 0);
            }
        }
    }
}

impl Drop for WidgetCluster {
    fn drop(&mut self) {
        unsafe {
            for card in &self.cards {
                KillTimer(card.hwnd, TIMER_TICK);
                crate::desktop_layer::register(card.hwnd, false);
                DestroyWindow(card.hwnd);
            }
        }
    }
}

fn default_card_pos(mon: RECT, dpi: f32, kind: CardKind) -> [i32; 2] {
    let sz = (CARD_SIZE_DIP * dpi).round() as i32;
    let gap = (GRID_GAP_DIP * dpi).round() as i32;
    let top = mon.top + (GRID_TOP_DIP * dpi).round() as i32;
    let right_col = mon.right - (GRID_RIGHT_DIP * dpi).round() as i32 - sz;
    let left_col = right_col - gap - sz;
    let row2 = top + sz + gap;
    match kind {
        CardKind::Calendar => [left_col, top],
        CardKind::Clock => [right_col, top],
        CardKind::Battery => [left_col, row2],
        CardKind::System => [right_col, row2],
    }
}

impl CardState {
    /// Returns true only if the displayed value changed (prevents idle repaints).
    unsafe fn sample_metrics(&mut self) -> bool {
        match self.kind {
            CardKind::Calendar => {
                let mut st: SYSTEMTIME = zeroed();
                GetLocalTime(&mut st);
                if st.wDay != self.last_day {
                    self.last_day = st.wDay;
                    true
                } else {
                    false
                }
            }
            CardKind::Clock => true,
            CardKind::Battery => {
                let mut ps: SYSTEM_POWER_STATUS = zeroed();
                if GetSystemPowerStatus(&mut ps) != 0 && ps.BatteryFlag != 128 {
                    let pct = ps.BatteryLifePercent.min(100);
                    let chg = ps.ACLineStatus == 1;
                    if pct != self.battery_pct || chg != self.charging {
                        self.battery_pct = pct;
                        self.charging = chg;
                        return true;
                    }
                }
                false
            }
            CardKind::System => {
                let prev_cpu = self.cpu_pct.round() as i32;
                let prev_ram = self.ram_pct.round() as i32;
                let mut idle: FILETIME = zeroed();
                let mut kernel: FILETIME = zeroed();
                let mut user: FILETIME = zeroed();
                if GetSystemTimes(&mut idle, &mut kernel, &mut user) != 0 {
                    let ci = ((idle.dwHighDateTime as u64) << 32) | idle.dwLowDateTime as u64;
                    let ck = ((kernel.dwHighDateTime as u64) << 32) | kernel.dwLowDateTime as u64;
                    let cu = ((user.dwHighDateTime as u64) << 32) | user.dwLowDateTime as u64;
                    if self.prev_kernel > 0 || self.prev_user > 0 {
                        let total =
                            ck.wrapping_sub(self.prev_kernel) + cu.wrapping_sub(self.prev_user);
                        let idle_d = ci.wrapping_sub(self.prev_idle);
                        if total > 0 && total >= idle_d {
                            self.cpu_pct =
                                ((1.0 - idle_d as f32 / total as f32) * 100.0).clamp(0.0, 100.0);
                        }
                    }
                    self.prev_idle = ci;
                    self.prev_kernel = ck;
                    self.prev_user = cu;
                }
                let mut mem: MEMORYSTATUSEX = zeroed();
                mem.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
                if GlobalMemoryStatusEx(&mut mem) != 0 {
                    self.ram_pct = mem.dwMemoryLoad as f32;
                }
                prev_cpu != self.cpu_pct.round() as i32 || prev_ram != self.ram_pct.round() as i32
            }
        }
    }

    unsafe fn paint(&mut self) {
        let mut r: RECT = zeroed();
        GetClientRect(self.hwnd, &mut r);
        if r.right <= 0 || r.bottom <= 0 {
            return;
        }
        let w = r.right as f32 / self.dpi;
        let h = r.bottom as f32 / self.dpi;

        let Some(mut frame) = self
            .frame
            .take()
            .filter(|b| b.matches_geometry(r.right, r.bottom, self.dpi, CARD_RADIUS_DIP))
            .or_else(|| Buffer::new(r.right, r.bottom, self.dpi, CARD_RADIUS_DIP))
        else {
            return;
        };

        // Cached frosted wallpaper backdrop — computed ONCE per position/size/theme!
        let mut win_rc: RECT = zeroed();
        GetWindowRect(self.hwnd, &mut win_rc);
        let key = format!(
            "{}:{}:{}:{}:{}:{}",
            win_rc.left,
            win_rc.top,
            r.right,
            r.bottom,
            self.light,
            crate::glass::frosted_glass()
        );
        let reusable = self
            .background
            .as_ref()
            .is_some_and(|b| b.width == r.right && b.height == r.bottom && b.dpi == self.dpi);

        if !reusable || key != self.bg_key {
            let bg_col = if self.light {
                rgb(240, 244, 250)
            } else {
                rgb(18, 20, 26)
            };
            let brush = CreateSolidBrush(bg_col);
            FillRect(frame.dc, &r, brush);
            DeleteObject(brush);

            if crate::glass::frosted_glass() && self.glass.borrow().available() {
                self.glass
                    .borrow()
                    .draw_blended(frame.dc, self.hwnd, r.right, r.bottom, 165);
            }
            let bg_c = Canvas::new(frame.dc, self.dpi);
            let pane = [1.0, 1.0, w - 1.0, h - 1.0];
            bg_c.round(
                pane,
                CARD_RADIUS_DIP,
                bg_col,
                if self.light { 165 } else { 162 },
                false,
                false,
            );
            bg_c.coating(pane, CARD_RADIUS_DIP);
            bg_c.stroke(
                pane,
                CARD_RADIUS_DIP,
                if self.light { rgb(0, 0, 0) } else { rgb(255, 255, 255) },
                if self.light { 34 } else { 58 },
                1.1,
            );
            drop(bg_c);
            frame.bevel_for(self.hwnd);

            if let Some(bg) = self
                .background
                .take()
                .filter(|b| b.width == r.right && b.height == r.bottom && b.dpi == self.dpi)
                .or_else(|| Buffer::plain(r.right, r.bottom, self.dpi))
            {
                bg.copy_from(frame.dc);
                self.background = Some(bg);
                self.bg_key = key;
            }
        } else if let Some(bg) = &self.background {
            frame.copy_from(bg.dc);
        }

        let _batch = render::AlphaBatch::new(frame.dc, self.dpi);
        frame.background_alpha_for(self.hwnd, if self.light { 226 } else { 212 });

        let c = Canvas::new(frame.dc, self.dpi);
        let ink = if self.light {
            rgb(18, 22, 30)
        } else {
            rgb(245, 247, 252)
        };
        let muted = if self.light {
            rgb(92, 100, 114)
        } else {
            rgb(168, 176, 192)
        };

        match self.kind {
            CardKind::Calendar => paint_calendar_card(&c, w, h, ink, muted),
            CardKind::Clock => paint_clock_card(&c, w, h, self.dpi),
            CardKind::Battery => {
                paint_battery_card(&c, w, h, self.dpi, ink, self.battery_pct, self.charging, self.light)
            }
            CardKind::System => paint_system_card(&c, w, h, ink, muted, self.cpu_pct, self.ram_pct),
        }

        drop(c);
        frame.present(self.hwnd);
        self.frame = Some(frame);
    }

    unsafe fn save_position(&mut self) {
        self.bg_key.clear();
        let mut rc: RECT = zeroed();
        if GetWindowRect(self.hwnd, &mut rc) == 0 {
            return;
        }
        if let Ok(mut cfg) = Config::load(&self.root) {
            cfg.widget_positions[self.kind as usize] = Some([rc.left, rc.top]);
            let _ = cfg.save(&self.root);
        }
        InvalidateRect(self.hwnd, null(), 0);
    }
}

fn paint_calendar_card(c: &Canvas, w: f32, h: f32, ink: u32, muted: u32) {
    let mut st: SYSTEMTIME = unsafe { zeroed() };
    unsafe { GetLocalTime(&mut st) };
    let vi = crate::locale::vietnamese();
    let weekday = if vi {
        match st.wDayOfWeek {
            0 => "CHỦ NHẬT",
            1 => "THỨ HAI",
            2 => "THỨ BA",
            3 => "THỨ TƯ",
            4 => "THỨ NĂM",
            5 => "THỨ SÁU",
            _ => "THỨ BẢY",
        }
    } else {
        match st.wDayOfWeek {
            0 => "SUNDAY",
            1 => "MONDAY",
            2 => "TUESDAY",
            3 => "WEDNESDAY",
            4 => "THURSDAY",
            5 => "FRIDAY",
            _ => "SATURDAY",
        }
    };
    let month_year = if vi {
        format!("Tháng {} {}", st.wMonth, st.wYear)
    } else {
        let m = match st.wMonth {
            1 => "January",
            2 => "February",
            3 => "March",
            4 => "April",
            5 => "May",
            6 => "June",
            7 => "July",
            8 => "August",
            9 => "September",
            10 => "October",
            11 => "November",
            _ => "December",
        };
        format!("{m} {}", st.wYear)
    };
    let day = format!("{}", st.wDay);

    c.text_weighted(weekday, [18.0, 18.0, w - 18.0, 36.0], 12.0, 700, rgb(239, 68, 68), 0);
    c.text_weighted(&day, [16.0, 36.0, w - 16.0, 102.0], 50.0, 400, ink, 0);
    c.text_weighted(&month_year, [18.0, h - 34.0, w - 18.0, h - 14.0], 11.5, 400, muted, 0);
}

fn paint_clock_card(c: &Canvas, w: f32, h: f32, dpi: f32) {
    let mut st: SYSTEMTIME = unsafe { zeroed() };
    unsafe { GetLocalTime(&mut st) };
    let cx = w * 0.5;
    let cy = h * 0.5;
    let r = (w.min(h) * 0.5) - 12.0;
    let dial_px = (r * 2.0 * dpi * 2.0).round() as u32;

    // Crisp cached SVG dial with 60 minute ticks!
    icons::draw_icon("w_clock_dial", dial_px, 0, |_| icons::svg_clock_dial(), |img| {
        c.image(img, [cx - r, cy - r, cx + r, cy + r]);
    });

    // Crisp 12-hour numerals
    for hour in 1..=12 {
        let angle = (hour as f32) * std::f32::consts::TAU / 12.0 - std::f32::consts::FRAC_PI_2;
        let nr = r - 17.5;
        let nx = cx + angle.cos() * nr;
        let ny = cy + angle.sin() * nr;
        let label = format!("{hour}");
        c.text_weighted(
            &label,
            [nx - 12.0, ny - 8.0, nx + 12.0, ny + 8.0],
            11.0,
            600,
            rgb(24, 28, 36),
            1,
        );
    }

    let sec = st.wSecond as f32;
    let min = st.wMinute as f32 + sec / 60.0;
    let hr = (st.wHour % 12) as f32 + min / 60.0;

    let hr_a = hr * std::f32::consts::TAU / 12.0 - std::f32::consts::FRAC_PI_2;
    let min_a = min * std::f32::consts::TAU / 60.0 - std::f32::consts::FRAC_PI_2;
    let sec_a = sec * std::f32::consts::TAU / 60.0 - std::f32::consts::FRAC_PI_2;

    // Hour hand
    c.line(
        &[(cx, cy), (cx + hr_a.cos() * r * 0.44, cy + hr_a.sin() * r * 0.44)],
        rgb(18, 22, 30),
        255,
        3.5,
    );
    // Minute hand
    c.line(
        &[(cx, cy), (cx + min_a.cos() * r * 0.68, cy + min_a.sin() * r * 0.68)],
        rgb(18, 22, 30),
        255,
        2.5,
    );
    // Orange second hand + counterweight
    c.line(
        &[
            (cx - sec_a.cos() * 11.0, cy - sec_a.sin() * 11.0),
            (cx + sec_a.cos() * r * 0.78, cy + sec_a.sin() * r * 0.78),
        ],
        rgb(249, 115, 22),
        255,
        1.4,
    );
    c.round([cx - 3.2, cy - 3.2, cx + 3.2, cy + 3.2], 3.2, rgb(249, 115, 22), 255, false, false);
    c.round([cx - 1.3, cy - 1.3, cx + 1.3, cy + 1.3], 1.3, rgb(248, 250, 252), 255, false, false);
}

#[allow(clippy::too_many_arguments)]
fn paint_battery_card(
    c: &Canvas,
    w: f32,
    h: f32,
    dpi: f32,
    ink: u32,
    pct: u8,
    charging: bool,
    light: bool,
) {
    let ring_sz = 62.0;
    let px = (ring_sz * dpi * 2.0).round() as u32;
    let key = format!("w_bat_{}_{}_{}", pct, charging as u8, light as u8);
    icons::draw_icon(
        &key,
        px,
        0,
        move |_| icons::svg_battery_ring(pct, charging, light),
        |img| {
            c.image(img, [16.0, 16.0, 16.0 + ring_sz, 16.0 + ring_sz]);
        },
    );

    let label = format!("{pct}%");
    c.text_weighted(&label, [18.0, h - 56.0, w - 18.0, h - 16.0], 32.0, 600, ink, 0);
}

fn paint_system_card(c: &Canvas, w: f32, h: f32, ink: u32, muted: u32, cpu: f32, ram: f32) {
    c.text_weighted(
        crate::locale::tr("System", "Hệ thống"),
        [18.0, 16.0, w - 18.0, 36.0],
        13.0,
        600,
        ink,
        0,
    );

    let bar_x0 = 18.0;
    let bar_w = w - 36.0;

    let y1 = 52.0;
    c.text_weighted("CPU", [bar_x0, y1, bar_x0 + 50.0, y1 + 18.0], 11.0, 500, muted, 0);
    c.text_weighted(
        &format!("{:.0}%", cpu),
        [w - 68.0, y1, w - 18.0, y1 + 18.0],
        12.5,
        700,
        ink,
        2,
    );
    c.round([bar_x0, y1 + 22.0, bar_x0 + bar_w, y1 + 29.0], 3.5, rgb(255, 255, 255), 34, false, false);
    let cw = (bar_w * (cpu / 100.0)).clamp(6.0, bar_w);
    c.round([bar_x0, y1 + 22.0, bar_x0 + cw, y1 + 29.0], 3.5, rgb(59, 130, 246), 245, false, false);

    let y2 = h - 56.0;
    c.text_weighted("RAM", [bar_x0, y2, bar_x0 + 50.0, y2 + 18.0], 11.0, 500, muted, 0);
    c.text_weighted(
        &format!("{:.0}%", ram),
        [w - 68.0, y2, w - 18.0, y2 + 18.0],
        12.5,
        700,
        ink,
        2,
    );
    c.round([bar_x0, y2 + 22.0, bar_x0 + bar_w, y2 + 29.0], 3.5, rgb(255, 255, 255), 34, false, false);
    let rw = (bar_w * (ram / 100.0)).clamp(6.0, bar_w);
    c.round([bar_x0, y2 + 22.0, bar_x0 + rw, y2 + 29.0], 3.5, rgb(74, 222, 128), 245, false, false);
}

unsafe extern "system" fn card_proc(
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
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<CardState>;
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
        WM_TIMER if wparam == TIMER_TICK => {
            if let Ok(mut s) = cell.try_borrow_mut() {
                if s.sample_metrics() {
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            0
        }
        WM_MOUSEACTIVATE => MA_NOACTIVATE as isize,
        WM_NCHITTEST => HTCAPTION as isize,
        WM_EXITSIZEMOVE => {
            if let Ok(mut s) = cell.try_borrow_mut() {
                s.save_position();
            }
            crate::desktop_layer::pin(hwnd);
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
