//! Top macOS-inspired Menu Bar for Lumina Desktop Mode (Pro).
//! 100% native Rust Win32 layered window + AppBar work-area reservation.
//! Compliant with `scripts/check-safe.mjs` (zero hooks, zero synthetic keystrokes).
use super::{
    config::Config,
    icons,
    popup::{open_glass_menu, PopupItem, POPUP_HOVER_OWNER_MSG, POPUP_RESULT_MSG},
    rgb,
    taskbar::{focus_window_safe, primary_monitor_rect, TopAppBar},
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
    mem::{size_of, zeroed},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    rc::Rc,
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{
        DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
        LibraryLoader::GetModuleHandleW,
        Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE},
        Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
        SystemInformation::GetLocalTime,
        Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION},
    },
    UI::{
        HiDpi::GetDpiForWindow,
        Shell::ShellExecuteW,
        WindowsAndMessaging::*,
    },
};

pub const BAR_HEIGHT_DIP: f32 = 28.0;
const TIMER_TICK: usize = 1;
const APPBAR_CALLBACK: u32 = WM_APP + 240;
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
pub const ACTION_MSG: u32 = WM_APP + 241;

#[derive(Clone, Copy, PartialEq, Eq)]
enum HitItem {
    Logo,
    AppName,
    File,
    Edit,
    View,
    Window,
    Help,
    Battery,
    Wifi,
    Search,
    ControlCenter,
    Bell,
    Clock,
}

#[derive(Clone, Copy)]
struct HitBox {
    item: HitItem,
    rect: [f32; 4],
}

pub struct MenuBar {
    state: Box<RefCell<State>>,
    hwnd: HWND,
}

struct State {
    hwnd: HWND,
    owner: HWND,
    root: PathBuf,
    glass: Rc<RefCell<Glass>>,
    dpi: f32,
    light: bool,
    visible: bool,
    frame: Option<Buffer>,
    background: Option<Buffer>,
    bg_key: String,
    appbar: TopAppBar,
    active_app: String,
    active_hwnd: HWND,
    battery_pct: u8,
    battery_present: bool,
    charging: bool,
    unread_notifs: usize,
    time_str: String,
    hover: Option<HitItem>,
    hits: Vec<HitBox>,
    custom_logo: Option<Image>,
    custom_logo_path: Option<String>,
    pull_start: Option<(i32, i32)>,
    pending_actions: Vec<DesktopAction>,
}

impl MenuBar {
    pub unsafe fn create(
        owner: HWND,
        root: &Path,
        glass: Rc<RefCell<Glass>>,
        config: &Config,
    ) -> Result<Self, String> {
        let class = wide("LumenDesktopModeMenuBar");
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

        let (mon, dpi) = primary_monitor_rect();
        let w = (mon.right - mon.left).max(320);
        let h = (BAR_HEIGHT_DIP * dpi).round().max(24.0) as i32;

        let mut state = Box::new(RefCell::new(State {
            hwnd: null_mut(),
            owner,
            root: root.to_path_buf(),
            glass,
            dpi,
            light: config.theme.is_light(),
            visible: false,
            frame: None,
            background: None,
            bg_key: String::new(),
            appbar: TopAppBar::new(null_mut(), APPBAR_CALLBACK),
            active_app: "Lumina".into(),
            active_hwnd: null_mut(),
            battery_pct: 100,
            battery_present: false,
            charging: false,
            unread_notifs: 0,
            time_str: String::new(),
            hover: None,
            hits: Vec::new(),
            custom_logo: config
                .custom_logo_path
                .as_deref()
                .and_then(|p| Image::load(Path::new(p))),
            custom_logo_path: config.custom_logo_path.clone(),
            pull_start: None,
            pending_actions: Vec::new(),
        }));

        let ex = crate::gpu::window_ex_style() | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE;
        let hwnd = CreateWindowExW(
            ex,
            class.as_ptr(),
            wide("Lumina Desktop Menu Bar").as_ptr(),
            WS_POPUP,
            mon.left,
            mon.top,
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
        {
            let mut s = state.borrow_mut();
            s.hwnd = hwnd;
            let wd = GetDpiForWindow(hwnd);
            if wd > 0 {
                s.dpi = wd as f32 / 96.0;
            }
            s.appbar = TopAppBar::new(hwnd, APPBAR_CALLBACK);
            s.poll_system();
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
        s.reposition();
        ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        SetTimer(self.hwnd, TIMER_TICK, 500, None);
        InvalidateRect(self.hwnd, null(), 0);
    }

    pub unsafe fn hide(&mut self) {
        let mut s = self.state.borrow_mut();
        s.visible = false;
        KillTimer(self.hwnd, TIMER_TICK);
        s.appbar.unregister();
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
        let next_light = config.theme.is_light();
        if s.light != next_light {
            s.light = next_light;
            s.bg_key.clear();
        }
        if s.custom_logo_path != config.custom_logo_path {
            s.custom_logo_path = config.custom_logo_path.clone();
            s.custom_logo = config
                .custom_logo_path
                .as_deref()
                .and_then(|p| Image::load(Path::new(p)));
        }
        if s.visible {
            InvalidateRect(self.hwnd, null(), 0);
        }
    }

    pub unsafe fn on_display_change(&mut self) {
        let mut s = self.state.borrow_mut();
        s.bg_key.clear();
        if s.visible {
            s.reposition();
            InvalidateRect(self.hwnd, null(), 0);
        }
    }

    pub unsafe fn on_resume(&mut self) {
        let mut s = self.state.borrow_mut();
        s.hover = None;
        s.bg_key.clear();
        if s.visible {
            s.reposition();
            InvalidateRect(self.hwnd, null(), 0);
        }
    }

    pub fn take_actions(&mut self) -> Vec<DesktopAction> {
        std::mem::take(&mut self.state.borrow_mut().pending_actions)
    }

    pub unsafe fn set_unread_notifs(&mut self, count: usize) {
        let mut s = self.state.borrow_mut();
        if s.unread_notifs != count {
            s.unread_notifs = count;
            if s.visible {
                InvalidateRect(self.hwnd, null(), 0);
            }
        }
    }
}

impl Drop for MenuBar {
    fn drop(&mut self) {
        unsafe {
            KillTimer(self.hwnd, TIMER_TICK);
            self.state.borrow_mut().appbar.unregister();
            DestroyWindow(self.hwnd);
        }
    }
}

impl State {
    unsafe fn reposition(&mut self) {
        let (mon, dpi) = primary_monitor_rect();
        self.dpi = dpi;
        let w = (mon.right - mon.left).max(320);
        let h = (BAR_HEIGHT_DIP * dpi).round().max(24.0) as i32;
        let rc = RECT {
            left: mon.left,
            top: mon.top,
            right: mon.left + w,
            bottom: mon.top + h,
        };
        self.appbar.register(rc);
        SetWindowPos(
            self.hwnd,
            HWND_TOPMOST,
            rc.left,
            rc.top,
            w,
            h,
            SWP_NOACTIVATE,
        );
    }

    unsafe fn push_action(&mut self, action: DesktopAction) {
        self.pending_actions.push(action);
        if !self.owner.is_null() {
            PostMessageW(self.owner, ACTION_MSG, 0, 0);
        }
    }

    unsafe fn poll_system(&mut self) -> bool {
        let mut changed = false;

        // 1. Active foreground application name (skip shell overlays & Desktop wallpaper so
        //    `self.active_hwnd` always points to a real user window for Minimize/Maximize/Tile!).
        let fg = GetForegroundWindow();
        if !fg.is_null() && fg != self.hwnd {
            let mut cls = [0u16; 64];
            let clen = GetClassNameW(fg, cls.as_mut_ptr(), cls.len() as i32) as usize;
            let cname = String::from_utf16_lossy(&cls[..clen]);
            if matches!(cname.as_str(), "Progman" | "WorkerW") {
                if self.active_app != "Desktop" {
                    self.active_app = "Desktop".into();
                    changed = true;
                }
            } else if !matches!(
                cname.as_str(),
                "Shell_TrayWnd"
                    | "Shell_SecondaryTrayWnd"
                    | "NotifyIconOverflowWindow"
                    | "TopLevelWindowForOverflowXamlIsland"
                    | "LumenDesktopModeGlassPopup"
                    | "LumenDesktopModeGlassDock"
                    | "LumenDesktopModeIsland"
                    | "LumenDesktopModeCard"
                    | "LumenDesktopModeNotifBanner"
                    | "LumenDesktopModeNotifCenter"
            ) {
                let mut pid = 0u32;
                GetWindowThreadProcessId(fg, &mut pid);
                if pid != 0 && pid != std::process::id() {
                    if let Some(name) = process_friendly_name(pid) {
                        if name != self.active_app || fg != self.active_hwnd {
                            self.active_app = name;
                            self.active_hwnd = fg;
                            changed = true;
                        }
                    }
                }
            }
        }

        // 2. Battery status.
        let mut ps: SYSTEM_POWER_STATUS = zeroed();
        if GetSystemPowerStatus(&mut ps) != 0 {
            let present = ps.BatteryFlag != 128 && ps.BatteryLifePercent <= 100;
            let pct = if present { ps.BatteryLifePercent } else { 100 };
            let chg = ps.ACLineStatus == 1;
            if present != self.battery_present || pct != self.battery_pct || chg != self.charging {
                self.battery_present = present;
                self.battery_pct = pct;
                self.charging = chg;
                changed = true;
            }
        }

        // 3. Date & time.
        let new_time = format_menubar_time();
        if new_time != self.time_str {
            self.time_str = new_time;
            changed = true;
        }

        changed
    }

    unsafe fn paint(&mut self) {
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

        let w = r.right as f32 / self.dpi;
        let h = r.bottom as f32 / self.dpi;

        // Cached frosted wallpaper backdrop — only recomputed on resize/theme/wallpaper change.
        let bg_col = if self.light {
            rgb(242, 245, 250)
        } else {
            rgb(14, 17, 24)
        };
        let key = format!(
            "{}:{}:{}:{:.1}",
            r.right,
            r.bottom,
            self.light,
            crate::glass::frosted_glass() as u8 as f32
        );
        let reusable = self
            .background
            .as_ref()
            .is_some_and(|b| b.width == r.right && b.height == r.bottom && b.dpi == self.dpi);
        if !reusable || key != self.bg_key {
            let brush = CreateSolidBrush(bg_col);
            FillRect(frame.dc, &r, brush);
            DeleteObject(brush);

            if crate::glass::frosted_glass() && self.glass.borrow().available() {
                self.glass
                    .borrow()
                    .draw_blended(frame.dc, self.hwnd, r.right, r.bottom, 185);
            }
            let bg_c = Canvas::new(frame.dc, self.dpi);
            bg_c.round(
                [0.0, 0.0, w, h],
                0.0,
                bg_col,
                if self.light { 125 } else { 118 },
                false,
                false,
            );
            bg_c.line(
                &[(0.0, h - 0.5), (w, h - 0.5)],
                if self.light { rgb(0, 0, 0) } else { rgb(255, 255, 255) },
                if self.light { 26 } else { 28 },
                1.0,
            );
            drop(bg_c);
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
        let alpha = if self.light { 210u8 } else { 188u8 };
        frame.background_alpha_for(self.hwnd, alpha);

        let ink = if self.light {
            rgb(18, 22, 30)
        } else {
            rgb(245, 247, 252)
        };
        let muted = if self.light {
            rgb(64, 72, 86)
        } else {
            rgb(212, 220, 232)
        };
        let hover_col = if self.light {
            rgb(0, 0, 0)
        } else {
            rgb(255, 255, 255)
        };
        let icon_px = (16.0 * self.dpi * 2.0).round() as u32;

        self.hits.clear();
        let c = Canvas::new(frame.dc, self.dpi);

        let cy = h * 0.5;
        let mut x = 10.0;

        // --- Left side: Logo + Active App + File/Edit/View/Window/Help ---
        let logo_rect = [x, 2.0, x + 28.0, h - 2.0];
        if self.hover == Some(HitItem::Logo) {
            c.round(logo_rect, 6.0, hover_col, 34, false, false);
        }
        if let Some(img) = &self.custom_logo {
            c.image(img, [x + 6.0, cy - 8.0, x + 22.0, cy + 8.0]);
        } else {
            icons::draw_icon("mb_logo", icon_px, ink, icons::svg_lumina_logo, |img| {
                c.image(img, [x + 6.0, cy - 8.0, x + 22.0, cy + 8.0]);
            });
        }
        self.hits.push(HitBox { item: HitItem::Logo, rect: logo_rect });
        x += 32.0;

        let app_label = truncate_label(&self.active_app, 20);
        let app_w = (app_label.chars().count() as f32 * 7.2 + 16.0).clamp(44.0, 160.0);
        let app_rect = [x, 2.0, x + app_w, h - 2.0];
        if self.hover == Some(HitItem::AppName) {
            c.round(app_rect, 5.0, hover_col, 34, false, false);
        }
        c.text_weighted(&app_label, app_rect, 12.0, 600, ink, 1);
        self.hits.push(HitBox { item: HitItem::AppName, rect: app_rect });
        x += app_w + 4.0;

        let menu_items = [
            (HitItem::File, crate::locale::tr("File", "Tệp")),
            (HitItem::Edit, crate::locale::tr("Edit", "Sửa")),
            (HitItem::View, crate::locale::tr("View", "Xem")),
            (HitItem::Window, crate::locale::tr("Window", "Cửa sổ")),
            (HitItem::Help, crate::locale::tr("Help", "Trợ giúp")),
        ];
        for (item, label) in menu_items {
            let iw = (label.chars().count() as f32 * 6.8 + 16.0).max(36.0);
            let rect = [x, 2.0, x + iw, h - 2.0];
            if self.hover == Some(item) {
                c.round(rect, 5.0, hover_col, 30, false, false);
            }
            c.text_weighted(label, rect, 11.5, 400, muted, 1);
            self.hits.push(HitBox { item, rect });
            x += iw + 2.0;
        }

        // --- Right side: Date/Time, Control Center, Search, Wi-Fi, Battery ---
        let mut rx = w - 10.0;

        // Date & Time
        let tw = (self.time_str.chars().count() as f32 * 6.8 + 16.0).max(96.0);
        let clock_rect = [rx - tw, 2.0, rx, h - 2.0];
        if self.hover == Some(HitItem::Clock) {
            c.round(clock_rect, 5.0, hover_col, 32, false, false);
        }
        c.text_weighted(&self.time_str, clock_rect, 11.5, 500, ink, 1);
        self.hits.push(HitBox { item: HitItem::Clock, rect: clock_rect });
        rx -= tw + 4.0;

        // Notification Center Bell SVG icon (with red unread badge)
        let bell_rect = [rx - 28.0, 2.0, rx, h - 2.0];
        if self.hover == Some(HitItem::Bell) {
            c.round(bell_rect, 6.0, hover_col, 32, false, false);
        }
        let bcx = (bell_rect[0] + bell_rect[2]) * 0.5;
        icons::draw_icon("mb_bell", icon_px, ink, icons::svg_bell, |img| {
            c.image(img, [bcx - 7.5, cy - 7.5, bcx + 7.5, cy + 7.5]);
        });
        if self.unread_notifs > 0 {
            c.round([bcx + 2.5, cy - 7.0, bcx + 7.5, cy - 2.0], 2.5, rgb(239, 68, 68), 255, false, false);
        }
        self.hits.push(HitBox { item: HitItem::Bell, rect: bell_rect });
        rx -= 30.0;

        // Control Center toggle pills SVG icon
        let cc_rect = [rx - 28.0, 2.0, rx, h - 2.0];
        if self.hover == Some(HitItem::ControlCenter) {
            c.round(cc_rect, 6.0, hover_col, 32, false, false);
        }
        let ccx = (cc_rect[0] + cc_rect[2]) * 0.5;
        icons::draw_icon("mb_cc", icon_px, ink, icons::svg_control_center, |img| {
            c.image(img, [ccx - 7.5, cy - 7.5, ccx + 7.5, cy + 7.5]);
        });
        self.hits.push(HitBox { item: HitItem::ControlCenter, rect: cc_rect });
        rx -= 30.0;

        // Search SVG icon
        let sr_rect = [rx - 26.0, 2.0, rx, h - 2.0];
        if self.hover == Some(HitItem::Search) {
            c.round(sr_rect, 6.0, hover_col, 32, false, false);
        }
        let scx = (sr_rect[0] + sr_rect[2]) * 0.5;
        icons::draw_icon("mb_search", icon_px, ink, icons::svg_search, |img| {
            c.image(img, [scx - 7.0, cy - 7.0, scx + 7.0, cy + 7.0]);
        });
        self.hits.push(HitBox { item: HitItem::Search, rect: sr_rect });
        rx -= 28.0;

        // Wi-Fi SVG icon
        let wf_rect = [rx - 26.0, 2.0, rx, h - 2.0];
        if self.hover == Some(HitItem::Wifi) {
            c.round(wf_rect, 6.0, hover_col, 32, false, false);
        }
        let wcx = (wf_rect[0] + wf_rect[2]) * 0.5;
        icons::draw_icon("mb_wifi", icon_px, ink, icons::svg_wifi, |img| {
            c.image(img, [wcx - 7.5, cy - 7.5, wcx + 7.5, cy + 7.5]);
        });
        self.hits.push(HitBox { item: HitItem::Wifi, rect: wf_rect });
        rx -= 28.0;

        // Battery % + icon (shown if battery is present)
        if self.battery_present {
            let pct_str = format!("{}%", self.battery_pct);
            let bw = 62.0;
            let bat_rect = [rx - bw, 2.0, rx, h - 2.0];
            if self.hover == Some(HitItem::Battery) {
                c.round(bat_rect, 5.0, hover_col, 32, false, false);
            }
            c.text_weighted(&pct_str, [bat_rect[0] + 2.0, 2.0, bat_rect[0] + 34.0, h - 2.0], 11.0, 500, muted, 2);
            let bx = bat_rect[0] + 38.0;
            let by = cy - 5.0;
            c.stroke([bx, by, bx + 18.0, by + 10.0], 2.5, ink, 210, 1.1);
            c.round([bx + 18.5, by + 3.0, bx + 20.5, by + 7.0], 1.0, ink, 190, false, false);
            let fill_w = (14.0 * (self.battery_pct as f32 / 100.0)).clamp(1.5, 14.0);
            let fill_col = if self.charging {
                rgb(34, 197, 94)
            } else if self.battery_pct <= 20 {
                rgb(239, 68, 68)
            } else {
                rgb(52, 211, 153)
            };
            c.round([bx + 2.0, by + 2.0, bx + 2.0 + fill_w, by + 8.0], 1.2, fill_col, 245, false, false);
            self.hits.push(HitBox { item: HitItem::Battery, rect: bat_rect });
        }

        drop(c);
        frame.upload(self.hwnd);
        self.frame = Some(frame);
    }

    fn hit_test(&self, px: i32, py: i32) -> Option<(HitItem, [f32; 4])> {
        let x = px as f32 / self.dpi;
        let y = py as f32 / self.dpi;
        self.hits
            .iter()
            .find(|h| x >= h.rect[0] && x <= h.rect[2] && y >= h.rect[1] && y <= h.rect[3])
            .map(|h| (h.item, h.rect))
    }

    unsafe fn handle_click(&mut self, item: HitItem, rect: [f32; 4]) {
        let mut origin: RECT = zeroed();
        GetWindowRect(self.hwnd, &mut origin);
        let sx = origin.left + (rect[0] * self.dpi).round() as i32;
        let sy = origin.bottom;

        match item {
            HitItem::Logo => self.popup_logo_menu(sx, sy),
            HitItem::AppName => self.popup_app_menu(sx, sy),
            HitItem::File => self.popup_file_menu(sx, sy),
            HitItem::Edit => self.popup_edit_menu(sx, sy),
            HitItem::View => self.popup_view_menu(sx, sy),
            HitItem::Window => self.popup_window_menu(sx, sy),
            HitItem::Help => self.popup_help_menu(sx, sy),
            HitItem::Battery => self.push_action(DesktopAction::ToggleBattery),
            HitItem::Wifi => open_uri("ms-availablenetworks:"),
            HitItem::Search => self.push_action(DesktopAction::OpenSearch),
            HitItem::ControlCenter => self.push_action(DesktopAction::ToggleControlCenter),
            HitItem::Bell => self.push_action(DesktopAction::ToggleNotificationCenter),
            HitItem::Clock => self.push_action(DesktopAction::ToggleCalendar),
        }
    }

    unsafe fn run_popup(&self, ctx: isize, x: i32, y: i32, items: &[(usize, &str)]) {
        let popup_items: Vec<PopupItem> = items
            .iter()
            .map(|&(id, label)| {
                if id == 0 {
                    PopupItem::sep()
                } else {
                    PopupItem::item(id as u32, label)
                }
            })
            .collect();
        open_glass_menu(self.hwnd, ctx, x, y + 4, self.light, popup_items);
    }

    unsafe fn popup_logo_menu(&mut self, x: i32, y: i32) {
        use crate::locale::tr;
        self.run_popup(
            1,
            x,
            y,
            &[
                (1, tr("Lumina Settings…", "Cài đặt Lumina…")),
                (2, tr("Windows Settings…", "Cài đặt Windows…")),
                (0, ""),
                (3, tr("Task Manager", "Trình quản lý tác vụ")),
                (4, tr("Peek Windows Taskbar", "Nhá thanh Taskbar Windows")),
                (0, ""),
                (5, tr("Exit to Windows (Off Desktop Mode)", "Về giao diện Windows (Tắt chế độ Mac)")),
                (6, tr("Quit Lumina", "Thoát hẳn Lumina")),
            ],
        );
    }

    unsafe fn popup_app_menu(&mut self, x: i32, y: i32) {
        use crate::locale::tr;
        self.run_popup(
            2,
            x,
            y,
            &[
                (1, tr("Minimize Window", "Thu nhỏ cửa sổ")),
                (2, tr("Maximize / Restore", "Phóng to / Khôi phục")),
                (0, ""),
                (3, tr("Close Window", "Đóng cửa sổ")),
            ],
        );
    }

    unsafe fn popup_file_menu(&mut self, x: i32, y: i32) {
        use crate::locale::tr;
        self.run_popup(
            3,
            x,
            y,
            &[
                (1, tr("Open File Explorer", "Mở File Explorer")),
                (2, tr("Open Downloads", "Mở thư mục Tải xuống")),
                (3, tr("Open Desktop", "Mở thư mục Desktop")),
                (4, tr("Open Documents", "Mở thư mục Tài liệu")),
            ],
        );
    }

    unsafe fn popup_edit_menu(&mut self, x: i32, y: i32) {
        use crate::locale::tr;
        self.run_popup(
            4,
            x,
            y,
            &[
                (1, tr("Copy Date & Time", "Sao chép Ngày & Giờ")),
                (2, tr("Clear Clipboard", "Xóa bộ nhớ tạm (Clipboard)")),
                (0, ""),
                (3, tr("Open Clipboard Settings", "Cài đặt Clipboard Windows")),
            ],
        );
    }

    unsafe fn popup_view_menu(&mut self, x: i32, y: i32) {
        use crate::locale::tr;
        self.run_popup(
            5,
            x,
            y,
            &[
                (1, tr("Toggle Dynamic Island", "Bật / Tắt Dynamic Island")),
                (2, tr("Toggle Glass Dock", "Bật / Tắt Dock kính")),
                (3, tr("Toggle 4-Card Widget Cluster", "Bật / Tắt cụm 4 Widget vuông")),
                (0, ""),
                (10, tr("Widget: YouTube Music", "Widget: YouTube Music")),
                (11, tr("Widget: Sticky Notes", "Widget: Ghi chú dán")),
                (12, tr("Widget: Weather & Forecast", "Widget: Thời tiết & Dự báo")),
                (13, tr("Widget: Focus & Pomodoro", "Widget: Hẹn giờ Pomodoro")),
                (0, ""),
                (4, tr("Switch Dark / Light Theme", "Đổi giao diện Tối / Sáng")),
            ],
        );
    }

    unsafe fn popup_window_menu(&mut self, x: i32, y: i32) {
        use crate::locale::tr;
        self.run_popup(
            6,
            x,
            y,
            &[
                (1, tr("Minimize", "Thu nhỏ")),
                (2, tr("Maximize / Restore", "Phóng to / Khôi phục")),
                (0, ""),
                (10, tr("Tile Left Half", "Ghép nửa trái màn hình")),
                (11, tr("Tile Right Half", "Ghép nửa phải màn hình")),
                (12, tr("Center Window", "Căn giữa cửa sổ")),
                (0, ""),
                (3, tr("Close Window", "Đóng cửa sổ")),
            ],
        );
    }

    unsafe fn popup_help_menu(&mut self, x: i32, y: i32) {
        use crate::locale::tr;
        self.run_popup(
            7,
            x,
            y,
            &[
                (1, tr("Lumina Settings & About", "Cài đặt & Giới thiệu Lumina")),
                (2, tr("Open Diagnostic Log", "Mở nhật ký hệ thống")),
                (0, ""),
                (3, tr("Restore Windows Taskbar", "Khôi phục Taskbar Windows")),
            ],
        );
    }

    unsafe fn handle_popup_result(&mut self, ctx: isize, cmd: u32) {
        match ctx {
            1 => match cmd {
                1 => self.push_action(DesktopAction::OpenSettings),
                2 => open_uri("ms-settings:"),
                3 => open_uri("taskmgr.exe"),
                4 => self.push_action(DesktopAction::PeekTaskbar),
                5 => self.push_action(DesktopAction::DisableDesktopMode),
                6 => self.push_action(DesktopAction::QuitApp),
                _ => {}
            },
            2 | 6 => self.apply_window_cmd(cmd),
            3 => {
                let profile = std::env::var("USERPROFILE").unwrap_or_default();
                match cmd {
                    1 => open_uri("explorer.exe"),
                    2 if !profile.is_empty() => open_uri(&format!("{profile}\\Downloads")),
                    3 if !profile.is_empty() => open_uri(&format!("{profile}\\Desktop")),
                    4 if !profile.is_empty() => open_uri(&format!("{profile}\\Documents")),
                    _ => {}
                }
            }
            4 => match cmd {
                1 => copy_text_to_clipboard(&self.time_str),
                2 => {
                    if OpenClipboard(self.hwnd) != 0 {
                        EmptyClipboard();
                        CloseClipboard();
                    }
                }
                3 => open_uri("ms-settings:clipboard"),
                _ => {}
            },
            5 => match cmd {
                1 => self.push_action(DesktopAction::ToggleIsland),
                2 => self.push_action(DesktopAction::ToggleDock),
                3 => self.push_action(DesktopAction::ToggleWidgets),
                4 => self.push_action(DesktopAction::CycleTheme),
                10 => self.push_action(DesktopAction::ToggleLuminaWidget("music".into())),
                11 => self.push_action(DesktopAction::ToggleLuminaWidget("notes".into())),
                12 => self.push_action(DesktopAction::ToggleLuminaWidget("weather".into())),
                13 => self.push_action(DesktopAction::ToggleLuminaWidget("pomodoro".into())),
                _ => {}
            },
            7 => match cmd {
                1 => self.push_action(DesktopAction::OpenSettings),
                2 => crate::logger::open_and_copy_log(self.hwnd, &self.root),
                3 => self.push_action(DesktopAction::RestoreTaskbar),
                _ => {}
            },
            _ => {}
        }
    }

    unsafe fn apply_window_cmd(&mut self, cmd: u32) {
        let mut target = self.active_hwnd;
        if target.is_null() || IsWindow(target) == 0 || is_shell_desktop_hwnd(target) {
            target = find_topmost_user_window();
            self.active_hwnd = target;
        }
        if target.is_null() || IsWindow(target) == 0 {
            return;
        }
        let (mon, dpi) = primary_monitor_rect();
        let mut work: RECT = zeroed();
        let has_work = SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work as *mut _ as _, 0) != 0
            && work.right > work.left
            && work.bottom > work.top;
        let left_x = if has_work { work.left } else { mon.left };
        let top_y = (if has_work { work.top } else { mon.top })
            .max(mon.top + (BAR_HEIGHT_DIP * dpi).round() as i32);
        let right_x = if has_work { work.right } else { mon.right };
        let bot_y = if has_work { work.bottom } else { mon.bottom };
        let w = (right_x - left_x).max(320);
        let h = (bot_y - top_y).max(200);

        match cmd {
            1 => {
                ShowWindowAsync(target, SW_MINIMIZE);
            }
            2 => {
                let sw = if IsZoomed(target) != 0 {
                    SW_RESTORE
                } else {
                    SW_MAXIMIZE
                };
                ShowWindowAsync(target, sw);
                if sw == SW_MAXIMIZE || sw == SW_RESTORE {
                    focus_window_safe(target);
                }
            }
            3 => {
                PostMessageW(target, WM_SYSCOMMAND, SC_CLOSE as usize, 0);
            }
            10 => {
                if IsZoomed(target) != 0 || IsIconic(target) != 0 {
                    ShowWindow(target, SW_RESTORE);
                }
                SetWindowPos(target, null_mut(), left_x, top_y, w / 2, h, SWP_NOZORDER);
                focus_window_safe(target);
            }
            11 => {
                if IsZoomed(target) != 0 || IsIconic(target) != 0 {
                    ShowWindow(target, SW_RESTORE);
                }
                SetWindowPos(
                    target,
                    null_mut(),
                    left_x + w / 2,
                    top_y,
                    w - w / 2,
                    h,
                    SWP_NOZORDER,
                );
                focus_window_safe(target);
            }
            12 => {
                if IsZoomed(target) != 0 || IsIconic(target) != 0 {
                    ShowWindow(target, SW_RESTORE);
                }
                let mut rc: RECT = zeroed();
                if GetWindowRect(target, &mut rc) != 0 {
                    let ww = (rc.right - rc.left).clamp(420, (w * 4 / 5).max(420));
                    let wh = (rc.bottom - rc.top).clamp(320, (h * 4 / 5).max(320));
                    let cx = left_x + (w - ww) / 2;
                    let cy = top_y + (h - wh) / 2;
                    SetWindowPos(target, null_mut(), cx, cy, ww, wh, SWP_NOZORDER);
                    focus_window_safe(target);
                }
            }
            _ => {}
        }
    }

    fn menu_ctx_for_item(item: HitItem) -> Option<isize> {
        match item {
            HitItem::Logo => Some(1),
            HitItem::AppName => Some(2),
            HitItem::File => Some(3),
            HitItem::Edit => Some(4),
            HitItem::View => Some(5),
            HitItem::Window => Some(6),
            HitItem::Help => Some(7),
            _ => None,
        }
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
                if s.poll_system() {
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            0
        }
        WM_MOUSEMOVE => {
            let px = (lparam & 0xffff) as i16 as i32;
            let py = ((lparam >> 16) & 0xffff) as i16 as i32;
            if let Ok(mut s) = cell.try_borrow_mut() {
                // 2-Half Top-Edge Pull-Down Gesture: drag down >= 14 DIP on empty Menu Bar
                if let Some((sx, sy)) = s.pull_start {
                    if (py - sy) >= (14.0 * s.dpi).round() as i32 {
                        s.pull_start = None;
                        windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
                        let mut r: RECT = zeroed();
                        GetClientRect(hwnd, &mut r);
                        if sx < r.right / 2 {
                            s.push_action(DesktopAction::OpenNotificationCenterLeft);
                        } else {
                            s.push_action(DesktopAction::ToggleControlCenter);
                        }
                        return 0;
                    }
                }
                let next = s.hit_test(px, py).map(|(item, _)| item);
                if next != s.hover {
                    s.hover = next;
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            let mut tme: windows_sys::Win32::UI::Input::KeyboardAndMouse::TRACKMOUSEEVENT = zeroed();
            tme.cbSize = size_of::<windows_sys::Win32::UI::Input::KeyboardAndMouse::TRACKMOUSEEVENT>() as u32;
            tme.dwFlags = windows_sys::Win32::UI::Input::KeyboardAndMouse::TME_LEAVE;
            tme.hwndTrack = hwnd;
            windows_sys::Win32::UI::Input::KeyboardAndMouse::TrackMouseEvent(&mut tme);
            0
        }
        m if m == WM_MOUSELEAVE_MSG => {
            if let Ok(mut s) = cell.try_borrow_mut() {
                if s.hover.is_some() {
                    s.hover = None;
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            0
        }
        WM_LBUTTONDOWN => {
            // Instant 0ms macOS-style menu open on mouse-down, or start pull-down gesture on empty bar!
            let px = (lparam & 0xffff) as i16 as i32;
            let py = ((lparam >> 16) & 0xffff) as i16 as i32;
            let hit = cell.try_borrow().ok().and_then(|s| s.hit_test(px, py));
            if let Some((item, rect)) = hit {
                if let Ok(mut s) = cell.try_borrow_mut() {
                    s.handle_click(item, rect);
                }
            } else if let Ok(mut s) = cell.try_borrow_mut() {
                s.pull_start = Some((px, py));
                windows_sys::Win32::UI::Input::KeyboardAndMouse::SetCapture(hwnd);
            }
            0
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED => {
            if let Ok(mut s) = cell.try_borrow_mut() {
                if s.pull_start.take().is_some() {
                    windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
                }
            }
            0
        }
        m if m == POPUP_HOVER_OWNER_MSG => {
            // Glide across Logo / App / File / Edit / View / Window / Help to auto-switch menus!
            let cur_ctx = wparam as isize;
            let sx = (lparam & 0xffff) as i16 as i32;
            let sy = ((lparam >> 16) & 0xffff) as i16 as i32;
            let mut pt = POINT { x: sx, y: sy };
            ScreenToClient(hwnd, &mut pt);
            let switch = cell.try_borrow().ok().and_then(|s| {
                let (item, rect) = s.hit_test(pt.x, pt.y)?;
                let next_ctx = State::menu_ctx_for_item(item)?;
                (next_ctx != cur_ctx).then_some((item, rect))
            });
            if let Some((item, rect)) = switch {
                if let Ok(mut s) = cell.try_borrow_mut() {
                    s.hover = Some(item);
                    InvalidateRect(hwnd, null(), 0);
                    s.handle_click(item, rect);
                }
            }
            0
        }
        m if m == POPUP_RESULT_MSG => {
            if let Ok(mut s) = cell.try_borrow_mut() {
                s.handle_popup_result(lparam, wparam as u32);
            }
            0
        }
        WM_DPICHANGED => {
            if let Ok(mut s) = cell.try_borrow_mut() {
                s.reposition();
                InvalidateRect(hwnd, null(), 0);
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

/// Opens a file, folder, executable, or Windows URI (`ms-settings:`, `shell:...`) on a detached
/// background thread so `ShellExecuteW` / Explorer DDE NEVER blocks the UI message loop (0ms UI latency!).
pub(crate) unsafe fn open_uri(target: &str) {
    let owned = target.trim().to_owned();
    if owned.is_empty() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("lumen-open-uri".into())
        .spawn(move || {
            use std::os::windows::process::CommandExt;
            use windows_sys::Win32::System::Com::{
                CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
            };
            unsafe {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                if owned.eq_ignore_ascii_case("explorer.exe") {
                    let _ = std::process::Command::new("explorer.exe")
                        .creation_flags(0x0800_0000 /* CREATE_NO_WINDOW */)
                        .spawn();
                    return;
                }
                if Path::new(&owned).is_dir() {
                    let _ = std::process::Command::new("explorer.exe")
                        .arg(&owned)
                        .creation_flags(0x0800_0000)
                        .spawn();
                    return;
                }
                let com = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) >= 0;
                let verb = wide("open");
                let file = wide(&owned);
                ShellExecuteW(
                    null_mut(),
                    verb.as_ptr(),
                    file.as_ptr(),
                    null(),
                    null(),
                    SW_SHOWNORMAL,
                );
                if com {
                    CoUninitialize();
                }
            }
        });
}

unsafe fn is_shell_desktop_hwnd(hwnd: HWND) -> bool {
    let mut cls = [0u16; 64];
    let len = GetClassNameW(hwnd, cls.as_mut_ptr(), cls.len() as i32) as usize;
    let cname = String::from_utf16_lossy(&cls[..len]);
    matches!(
        cname.as_str(),
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
    )
}

unsafe fn find_topmost_user_window() -> HWND {
    let mut out: HWND = null_mut();
    extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        unsafe {
            if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
                return 1;
            }
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if (ex & WS_EX_TOOLWINDOW) != 0 && (ex & WS_EX_APPWINDOW) == 0 {
                return 1;
            }
            if GetWindowTextLengthW(hwnd) <= 0 || is_shell_desktop_hwnd(hwnd) {
                return 1;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == 0 || pid == std::process::id() {
                return 1;
            }
            *(lparam as *mut HWND) = hwnd;
            0
        }
    }
    EnumWindows(Some(cb), &mut out as *mut HWND as LPARAM);
    out
}

unsafe fn copy_text_to_clipboard(text: &str) {
    if OpenClipboard(null_mut()) == 0 {
        return;
    }
    EmptyClipboard();
    let utf16 = wide(text);
    let bytes = utf16.len() * 2;
    let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes);
    if !hmem.is_null() {
        let dst = GlobalLock(hmem) as *mut u16;
        if !dst.is_null() {
            std::ptr::copy_nonoverlapping(utf16.as_ptr(), dst, utf16.len());
            GlobalUnlock(hmem);
            SetClipboardData(13 /* CF_UNICODETEXT */, hmem);
        }
    }
    CloseClipboard();
}

unsafe fn process_friendly_name(pid: u32) -> Option<String> {
    let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
    if h.is_null() {
        return None;
    }
    let mut buf = [0u16; 260];
    let mut len = buf.len() as u32;
    let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0;
    windows_sys::Win32::Foundation::CloseHandle(h);
    if !ok || len == 0 {
        return None;
    }
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    let stem = Path::new(&path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("App");
    let mut chars = stem.chars();
    let titled = match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => "App".into(),
    };
    Some(titled)
}

fn truncate_label(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_owned()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn format_menubar_time() -> String {
    let mut st: SYSTEMTIME = unsafe { zeroed() };
    unsafe { GetLocalTime(&mut st) };
    let vi = crate::locale::vietnamese();
    let weekday = if vi {
        match st.wDayOfWeek {
            0 => "CN",
            1 => "T2",
            2 => "T3",
            3 => "T4",
            4 => "T5",
            5 => "T6",
            _ => "T7",
        }
    } else {
        match st.wDayOfWeek {
            0 => "Sun",
            1 => "Mon",
            2 => "Tue",
            3 => "Wed",
            4 => "Thu",
            5 => "Fri",
            _ => "Sat",
        }
    };
    if vi {
        format!(
            "{} {} Th{} {:02}:{:02}",
            weekday, st.wDay, st.wMonth, st.wHour, st.wMinute
        )
    } else {
        let month = match st.wMonth {
            1 => "Jan",
            2 => "Feb",
            3 => "Mar",
            4 => "Apr",
            5 => "May",
            6 => "Jun",
            7 => "Jul",
            8 => "Aug",
            9 => "Sep",
            10 => "Oct",
            11 => "Nov",
            _ => "Dec",
        };
        format!(
            "{} {} {} {:02}:{:02}",
            weekday, month, st.wDay, st.wHour, st.wMinute
        )
    }
}
