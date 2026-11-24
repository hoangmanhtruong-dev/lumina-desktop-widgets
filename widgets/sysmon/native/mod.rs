pub(crate) mod model;
pub(crate) mod package;

use crate::{
    compositor::{Buffer, WindowShadow},
    glass::Glass,
    model::wide,
    render::{self, Canvas},
};
use model::{Config, Metrics};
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
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        HiDpi::*,
        Input::KeyboardAndMouse::{ReleaseCapture, SetCapture},
        WindowsAndMessaging::*,
    },
};

const TIMER_METRICS: usize = 1;
const WALLPAPER_READY: u32 = WM_APP + 65;
const CONTENT_WIDTH: f32 = 250.;
const CONTENT_BOTTOM: f32 = 190.;
const TIMER_SAVE_SETTINGS: usize = 99;
const SETTINGS_CHANGED: u32 = WM_APP + 69;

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
    glass: Rc<RefCell<Glass>>,
    dpi: f32,
    inspect: bool,
    smoke: bool,
    moving: bool,
    resizing: bool,
    frame: Option<Buffer>,
    background: Option<Buffer>,
    key: String,
    shadow: Option<WindowShadow>,
    ink: u32,
    muted: u32,
    metrics: Metrics,
    settings: Option<crate::settings_ui::Host>,
    pressed_header: Option<crate::settings_ui::HeaderAction>,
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
        let class = wide("LumenNativeSysmonWindow");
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
        let size = std::array::from_fn::<_, 2, _>(|i| {
            (config.size[i].max(crate::geometry::WIDGET_MIN[i]) as f32 * dpi).round() as i32
        });
        let mut work: RECT = zeroed();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work as *mut _ as _, 0);
        let pos = config.position.unwrap_or([work.right - size[0] - 32, work.top + 72]);

        let bounds = RECT {
            left: pos[0],
            top: pos[1],
            right: pos[0] + size[0],
            bottom: pos[1] + size[1],
        };
        let monitor = MonitorFromRect(&bounds, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(monitor, &mut info);
        let x = bounds.left.clamp(info.rcWork.left, (info.rcWork.right - size[0]).max(info.rcWork.left));
        let y = bounds.top.clamp(info.rcWork.top, (info.rcWork.bottom - size[1]).max(info.rcWork.top));

        let mut state = Box::new(RefCell::new(State {
            hwnd: null_mut(),
            root: root.to_path_buf(),
            config,
            glass: glass.clone(),
            dpi,
            inspect,
            smoke,
            moving: false,
            resizing: false,
            frame: None,
            background: None,
            key: String::new(),
            shadow: None,
            ink: 0xffffff,
            muted: 0xa0a0a0,
            metrics: Metrics::default(),
            settings: None,
            pressed_header: None,
        }));

        let ex_style = crate::gpu::window_ex_style()
            | if inspect {
                WS_EX_APPWINDOW
            } else {
                WS_EX_TOOLWINDOW
            };

        let hwnd = CreateWindowExW(
            ex_style,
            class.as_ptr(),
            wide("Lumina Desktop Widgets · System Monitor").as_ptr(),
            WS_POPUP,
            x,
            y,
            size[0],
            size[1],
            null_mut(),
            null_mut(),
            instance,
            &mut *state as *mut _ as _,
        );

        if hwnd.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }

        SetWindowTextW(hwnd, wide("Lumina Desktop Widgets · System Monitor").as_ptr());
        {
            let mut s = state.borrow_mut();
            s.hwnd = hwnd;
            s.dpi = GetDpiForWindow(hwnd) as f32 / 96.;
            if !smoke {
                s.glass.borrow_mut().refresh_async(hwnd, WALLPAPER_READY);
            }
        }

        let hwnd = state.borrow().hwnd;
        Ok(Self { state, hwnd })
    }

    pub unsafe fn show(&mut self) {
        let hwnd = self.hwnd;
        {
            let mut s = self.state.borrow_mut();
            s.config.open = true;
            if s.shadow.is_none() {
                s.shadow = WindowShadow::new(hwnd);
            }
            s.save();
        }
        SetTimer(hwnd, TIMER_METRICS, 1000, None);
        ShowWindow(
            hwnd,
            if self.state.borrow().inspect {
                SW_SHOW
            } else {
                SW_SHOWNOACTIVATE
            },
        );
        InvalidateRect(hwnd, null(), 0);
    }

    pub unsafe fn hide(&mut self) {
        let hwnd = self.hwnd;
        KillTimer(hwnd, TIMER_METRICS);
        ShowWindow(hwnd, SW_HIDE);
        let mut s = self.state.borrow_mut();
        s.config.open = false;
        s.shadow = None;
        s.save();
    }

    pub unsafe fn is_visible(&self) -> bool {
        IsWindowVisible(self.hwnd) != 0
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub unsafe fn apply_common(&mut self, opacity: Option<f32>, floating: Option<bool>) {
        let mut s = self.state.borrow_mut();
        if let Some(op) = opacity {
            s.config.opacity = op;
        }
        if let Some(fl) = floating {
            s.config.floating = fl;
        }
        s.save();
        InvalidateRect(s.hwnd, null(), 0);
    }

    pub unsafe fn refresh(&mut self) {
        let mut s = self.state.borrow_mut();
        s.glass.borrow_mut().refresh();
        s.key.clear();
        if IsWindowVisible(s.hwnd) != 0 {
            InvalidateRect(s.hwnd, null(), 0);
        }
    }

    pub unsafe fn show_settings(&mut self) {
        self.state.borrow_mut().open_settings();
    }
}

impl State {
    unsafe fn open_settings(&mut self) {
        let rows = crate::settings_ui::appearance_rows(
            self.config.opacity,
            &self.config.palette,
            self.config.template,
            crate::widget_templates::Preview::Monitor,
            crate::locale::tr("Meters", "Đồng hồ đo"),
        );
        if let Some(settings) = &mut self.settings {
            settings.set_rows(rows);
            settings.show();
            return;
        }
        match crate::settings_ui::Host::create(
            self.hwnd,
            crate::locale::tr("System Monitor settings", "Cài đặt Giám sát hệ thống"),
            crate::locale::tr("Appearance", "Giao diện"),
            self.glass.clone(),
            rows,
            SETTINGS_CHANGED,
        ) {
            Ok(mut settings) => {
                settings.show();
                self.settings = Some(settings);
            }
            Err(error) => crate::logger::error("sysmon", error),
        }
    }

    unsafe fn apply_settings(&mut self) {
        let Some(settings) = &mut self.settings else {
            return;
        };
        let changes = settings.take_changes();
        if changes.is_empty() {
            return;
        }
        let mut backdrop_changed = false;
        for change in changes {
            backdrop_changed |= crate::settings_ui::apply_appearance(
                change,
                &mut self.config.opacity,
                &mut self.config.palette,
                &mut self.config.template,
            );
        }
        if backdrop_changed {
            self.key.clear();
        }
        SetTimer(self.hwnd, TIMER_SAVE_SETTINGS, 180, None);
        InvalidateRect(self.hwnd, null(), 0);
    }

    fn dimensions(&self) -> (f32, f32) {
        unsafe {
            let mut r = zeroed();
            GetClientRect(self.hwnd, &mut r);
            (r.right as f32 / self.dpi, r.bottom as f32 / self.dpi)
        }
    }

    fn surface_color(&self) -> u32 {
        crate::surface::color(&self.config.palette, self.glass.borrow().wallpaper_accent())
    }

    unsafe fn draw_frost(&self, dc: HDC, width: i32, height: i32) {
        self.glass.borrow().draw_blended(
            dc,
            self.hwnd,
            width,
            height,
            (self.config.frost_strength * 2.55).round() as u8,
        );
    }

    fn background_key(&self) -> String {
        let (w, h) = self.dimensions();
        format!(
            "{}:{}:{}:{}:{:.1}:{:.1}",
            self.config.palette,
            w as i32,
            h as i32,
            crate::glass::frosted_glass(),
            self.config.blur,
            self.config.tint
        )
    }

    unsafe fn paint(&mut self) {
        let mut r = zeroed();
        GetClientRect(self.hwnd, &mut r);
        if r.right <= 0 || r.bottom <= 0 {
            return;
        }
        crate::fusion::prepare(self.hwnd, 28.);
        let Some(mut frame) = self
            .frame
            .take()
            .filter(|b| b.matches_geometry(r.right, r.bottom, self.dpi, 28.))
            .or_else(|| Buffer::new(r.right, r.bottom, self.dpi, 28.))
        else {
            return;
        };

        let (w, h) = self.dimensions();
        let fused = crate::fusion::fused(self.hwnd);
        let pane = if fused { [0., 0., w, h] } else { [4., 4., w - 4., h - 4.] };
        let radius = if fused { 0. } else { 28. };
        let key = self.background_key();
        let reusable = self
            .background
            .as_ref()
            .is_some_and(|b| b.width == r.right && b.height == r.bottom && b.dpi == self.dpi);

        if !reusable || key != self.key {
            let brush = CreateSolidBrush(self.surface_color());
            FillRect(frame.dc, &r, brush);
            DeleteObject(brush);

            if crate::glass::frosted_glass() && self.glass.borrow().available() {
                self.draw_frost(frame.dc, r.right, r.bottom);
            }

            let light = crate::accent::light(self.surface_color());
            let tint = self.config.tint;
            {
                let c = Canvas::new(frame.dc, self.dpi);
                if !crate::surface::managed(&self.config.palette) {
                    c.round(
                        pane,
                        radius,
                        self.surface_color(),
                        (tint * 2.55).round() as u8,
                        false,
                        false,
                    );
                }
                crate::surface::paint(&c, pane, &self.config.palette, tint / 100.);
                c.coating(pane, radius);
                c.draw_pane_overlay(
                    [r.right as u32, r.bottom as u32],
                    self.dpi,
                    tint / 100.,
                    light,
                    [0., 0., w, h],
                );
                c.widget_corner_reflection_for(self.hwnd, pane, radius, light);
            }
            frame.bevel_for(self.hwnd);
            let l = crate::contrast::sample(frame.dc, self.dpi, [20., 20., w - 20., h - 20.]);
            (self.ink, self.muted) = crate::contrast::inks(l, None);

            let Some(bg) = self
                .background
                .take()
                .filter(|b| b.width == r.right && b.height == r.bottom && b.dpi == self.dpi)
                .or_else(|| Buffer::plain(r.right, r.bottom, self.dpi))
            else {
                return;
            };
            bg.copy_from(frame.dc);
            self.background = Some(bg);
            self.key = key;
        } else {
            frame.copy_from(self.background.as_ref().unwrap().dc);
        }

        let _batch = render::AlphaBatch::new(frame.dc, self.dpi);
        frame.background_alpha_for(self.hwnd, (self.config.opacity * 2.55).round() as u8);

        // Draw Content
        {
            let scale = self.content_scale(w, h);
            let c = Canvas::new(frame.dc, self.dpi);
            if scale < 1. {
                c.transform_about([0., crate::geometry::WIDGET_CONTENT_TOP], scale, 0.);
            }
            self.paint_content(&c, w / scale);
        }
        {
            crate::settings_ui::draw_widget_header(
                frame.dc,
                self.hwnd,
                self.dpi,
                w,
                "System Monitor",
                self.ink,
                None,
                self.pressed_header,
            );
        }

        frame.present(self.hwnd);
        self.frame = Some(frame);
    }

    fn content_scale(&self, w: f32, h: f32) -> f32 {
        self.config
            .template
            .scale(crate::geometry::widget_content_scale(w, h, CONTENT_WIDTH, CONTENT_BOTTOM))
    }

    fn paint_content(&self, c: &Canvas, w: f32) {
        let left = 18.;
        let right = w - 18.;
        let mut y = crate::geometry::WIDGET_CONTENT_TOP;

        // Title and Status
        c.text("System Monitor", [left, y, right, y + 16.], 13., true, self.ink, 0);
        c.round([right - 8., y + 4., right, y + 12.], 4., 0x22c55e, 220, false, false);
        y += 24.;

        if self.config.template == crate::settings_ui::WidgetTemplate::Dashboard {
            let width = (right - left - 12.) / 3.;
            let values = [
                ("CPU", self.metrics.cpu_percent, format!("{:.0}%", self.metrics.cpu_percent), 0x06b6d4),
                ("RAM", self.metrics.ram_percent, format!("{:.1}/{:.1} GB", self.metrics.ram_used_gb, self.metrics.ram_total_gb), 0xb082ff),
                ("Disk C:", self.metrics.disk_percent, format!("{:.0} GB free", self.metrics.disk_free_gb), 0x10b981),
            ];
            for (i, (label, value, detail, color)) in values.into_iter().enumerate() {
                let x = left + i as f32 * (width + 6.);
                c.round([x, y, x + width, y + 90.], 10., 0x121827, 150, false, false);
                c.text(label, [x, y + 3., x + width, y + 23.], 11., true, self.ink, 1);
                let cx = x + width * 0.5;
                c.round([cx - 8., y + 27., cx + 8., y + 66.], 7., 0xffffff, 35, false, false);
                let fill = (value / 100.).clamp(0., 1.) * 39.;
                if fill > 1. {
                    c.round([cx - 8., y + 66. - fill, cx + 8., y + 66.], 6., color, 230, false, false);
                }
                c.text(&detail, [x + 1., y + 69., x + width - 1., y + 89.], 9., false, self.ink, 1);
            }
            let history = &self.metrics.cpu_history;
            let points: Vec<_> = history.iter().enumerate().map(|(i, value)| (
                left + (right - left) * i as f32 / history.len().saturating_sub(1).max(1) as f32,
                y + 116. - value.clamp(0., 100.) * 0.18,
            )).collect();
            c.line(&points, 0x06b6d4, 220, 1.5);
            return;
        }

        // 1. CPU Section
        let cpu_card = [left, y, right, y + 36.];
        c.round(cpu_card, 10., 0x000000, 35, false, false);
        c.text("CPU", [left + 10., y + 4., left + 80., y + 18.], 11., true, self.ink, 0);
        let cpu_str = format!("{:.0}%", self.metrics.cpu_percent);
        c.text(&cpu_str, [right - 70., y + 4., right - 10., y + 18.], 12., true, 0x06b6d4, 2);

        // CPU Sparkline
        if self.metrics.cpu_history.len() > 1 {
            let spark_x = left + 75.;
            let spark_w = (right - 80. - spark_x).max(20.);
            let spark_h = 14.;
            let spark_base_y = y + 18.;
            let step = spark_w / (self.metrics.cpu_history.len() - 1) as f32;
            let mut points = Vec::with_capacity(self.metrics.cpu_history.len());
            for (idx, &val) in self.metrics.cpu_history.iter().enumerate() {
                let px = spark_x + idx as f32 * step;
                let py = spark_base_y - (val / 100. * spark_h).clamp(0., spark_h);
                points.push((px, py));
            }
            c.line(&points, 0x06b6d4, 160, 1.4);
        }

        // CPU progress bar
        let bar_r = [left + 10., y + 23., right - 10., y + 28.];
        c.round(bar_r, 2.5, 0xffffff, 30, false, false);
        let fill_w = (bar_r[2] - bar_r[0]) * (self.metrics.cpu_percent / 100.).clamp(0., 1.);
        if fill_w > 2. {
            c.round([bar_r[0], bar_r[1], bar_r[0] + fill_w, bar_r[3]], 2.5, 0x06b6d4, 230, false, false);
        }
        y += 42.;

        // 2. RAM Section
        let ram_card = [left, y, right, y + 36.];
        c.round(ram_card, 10., 0x000000, 35, false, false);
        c.text("RAM", [left + 10., y + 4., left + 80., y + 18.], 11., true, self.ink, 0);
        let ram_str = format!("{:.1} / {:.1} GB", self.metrics.ram_used_gb, self.metrics.ram_total_gb);
        c.text(&ram_str, [right - 140., y + 4., right - 10., y + 18.], 11., false, self.muted, 2);

        let ram_bar = [left + 10., y + 23., right - 10., y + 28.];
        c.round(ram_bar, 2.5, 0xffffff, 30, false, false);
        let ram_fill = (ram_bar[2] - ram_bar[0]) * (self.metrics.ram_percent / 100.).clamp(0., 1.);
        if ram_fill > 2. {
            c.round([ram_bar[0], ram_bar[1], ram_bar[0] + ram_fill, ram_bar[3]], 2.5, 0x8b5cf6, 230, false, false);
        }
        y += 42.;

        // 3. Storage Section
        let disk_card = [left, y, right, y + 36.];
        c.round(disk_card, 10., 0x000000, 35, false, false);
        c.text("Disk C:", [left + 10., y + 4., left + 80., y + 18.], 11., true, self.ink, 0);
        let disk_str = format!("{:.0} GB free", self.metrics.disk_free_gb);
        c.text(&disk_str, [right - 140., y + 4., right - 10., y + 18.], 11., false, self.muted, 2);

        let disk_bar = [left + 10., y + 23., right - 10., y + 28.];
        c.round(disk_bar, 2.5, 0xffffff, 30, false, false);
        let disk_fill = (disk_bar[2] - disk_bar[0]) * (self.metrics.disk_percent / 100.).clamp(0., 1.);
        if disk_fill > 2. {
            c.round([disk_bar[0], disk_bar[1], disk_bar[0] + disk_fill, disk_bar[3]], 2.5, 0x10b981, 230, false, false);
        }
    }

    fn save(&self) {
        self.config.save(&self.root).ok();
    }

    fn hit_header(&self, x: f32, y: f32) -> Option<crate::settings_ui::HeaderAction> {
        let (w, _) = self.dimensions();
        for (action, r) in crate::settings_ui::widget_header_hits(w) {
            if x >= r[0] && x <= r[2] && y >= r[1] && y <= r[3] {
                return Some(action);
            }
        }
        None
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = &*(lp as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return 1;
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut RefCell<State>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let Ok(mut s_guard) = (*ptr).try_borrow_mut() else {
        return DefWindowProcW(hwnd, msg, wp, lp);
    };
    let s = &mut *s_guard;

    match msg {
        WM_NCDESTROY => {
            drop(s_guard);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_PAINT => {
            let mut ps = zeroed();
            BeginPaint(hwnd, &mut ps);
            if IsWindowVisible(hwnd) != 0 {
                s.paint();
            }
            EndPaint(hwnd, &ps);
            0
        }
        WM_ERASEBKGND => 1,
        WM_TIMER if wp == TIMER_SAVE_SETTINGS => {
            KillTimer(hwnd, TIMER_SAVE_SETTINGS);
            s.save();
            0
        }
        SETTINGS_CHANGED => {
            s.apply_settings();
            0
        }
        WM_TIMER if wp == TIMER_METRICS && IsWindowVisible(hwnd) != 0 => {
            s.metrics.sample();
            InvalidateRect(hwnd, null(), 0);
            0
        }
        m if m == WALLPAPER_READY => {
            if s.glass.borrow_mut().finish_async() {
                s.key.clear();
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
            s.key.clear();
            s.glass.borrow_mut().refresh();
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_NCHITTEST => {
            let p = POINT {
                x: (lp as i32) & 0xffff,
                y: ((lp as i32) >> 16) & 0xffff,
            };
            let mut client_pt = p;
            ScreenToClient(hwnd, &mut client_pt);
            let (w, h) = s.dimensions();
            let cx = client_pt.x as f32 / s.dpi;
            let cy = client_pt.y as f32 / s.dpi;

            if crate::compositor::distance(cx, cy, w, h, 28., 4.) > 0. {
                return HTTRANSPARENT as isize;
            }
            if s.hit_header(cx, cy).is_some() {
                return HTCLIENT as isize;
            }
            let edge = crate::geometry::widget_edge(cx, cy, w, h);
            if edge != HTCLIENT {
                edge as isize
            } else {
                HTCAPTION as isize
            }
        }
        WM_LBUTTONDOWN => {
            let x = ((lp as i32) & 0xffff) as f32 / s.dpi;
            let y = (((lp as i32) >> 16) & 0xffff) as f32 / s.dpi;
            if let Some(action) = s.hit_header(x, y) {
                s.pressed_header = Some(action);
                SetCapture(hwnd);
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_LBUTTONUP => {
            if let Some(action) = s.pressed_header.take() {
                ReleaseCapture();
                InvalidateRect(hwnd, null(), 0);
                let x = ((lp as i32) & 0xffff) as f32 / s.dpi;
                let y = (((lp as i32) >> 16) & 0xffff) as f32 / s.dpi;
                if s.hit_header(x, y) == Some(action) {
                    match action {
                        crate::settings_ui::HeaderAction::Settings => s.open_settings(),
                        crate::settings_ui::HeaderAction::Hide => {
                            KillTimer(hwnd, TIMER_METRICS);
                            ShowWindow(hwnd, SW_HIDE);
                            s.config.open = false;
                            s.shadow = None;
                            s.save();
                        }
                    }
                }
            }
            0
        }
        WM_GETMINMAXINFO => {
            let limits = &mut *(lp as *mut MINMAXINFO);
            limits.ptMinTrackSize = POINT {
                x: (crate::geometry::WIDGET_MIN[0] as f32 * s.dpi).ceil() as i32,
                y: (crate::geometry::WIDGET_MIN[1] as f32 * s.dpi).ceil() as i32,
            };
            0
        }
        WM_SIZE => {
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_ENTERSIZEMOVE => {
            crate::widget_interaction::enter_size_move(&mut s.moving);
            0
        }
        WM_EXITSIZEMOVE | crate::layouts::SAVE_POSITION => {
            if msg == WM_EXITSIZEMOVE {
                crate::widget_interaction::exit_size_move(hwnd, &mut s.moving, &mut s.resizing);
            }
            let mut r = zeroed();
            GetWindowRect(hwnd, &mut r);
            s.config.position = Some([r.left, r.top]);
            let (w, h) = s.dimensions();
            s.config.size = [w.round() as i32, h.round() as i32];
            s.save();
            s.key.clear();
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_WINDOWPOSCHANGED => {
            crate::widget_interaction::on_window_pos_changed(
                &*(lp as *const WINDOWPOS),
                s.resizing,
                &mut s.shadow,
                GetDpiForWindow(hwnd) as f32 / 96.,
            );
            drop(s_guard);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_DPICHANGED => {
            s.dpi = GetDpiForWindow(hwnd) as f32 / 96.;
            s.key.clear();
            InvalidateRect(hwnd, null(), 0);
            0
        }
        _ => {
            // Default caption handling runs a nested move/resize message loop.
            drop(s_guard);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
    }
}
