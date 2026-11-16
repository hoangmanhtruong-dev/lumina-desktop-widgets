//! App Dock settings, using the same sections and control styling as Lumen.
use super::*;
#[derive(Clone, Copy)]
pub(super) enum Action {
    UpgradePro,
    Tint,
    Strength,
    Blur,
    Opacity,
    Palette,
    Theme(usize),
    Less,
    More,
    Icon,
    Labels,
    Search,
    Desktop,
    Magnification,
    Profile(crate::model::MagnificationProfile),
    AutoHide,
    IntelliHide,
    Edge(crate::model::ScreenEdge),
    Quit,
    Close,
}
#[derive(Clone, Copy)]
pub(super) struct Hit {
    pub rect: [i32; 4],
    pub action: Action,
}
pub(super) struct State {
    pub frame: Option<crate::compositor::Buffer>,
    pub backdrop: Option<crate::compositor::Buffer>,
    pub content_cache: Option<crate::compositor::Buffer>,
    pub content_key: String,
    pub content_hits: Vec<Hit>,
    pub hwnd: HWND,
    pub dpi: f32,
    pub scroll: i32,
    pub smooth_scroll: crate::motion::SmoothScroll,
    pub scroll_clock: Option<crate::motion::FrameClock>,
    pub frame_queued: bool,
    pub expanded: bool,
    pub hits: Vec<Hit>,
    pub dragging: Option<Action>,
    pub scrollbar_drag: Option<f32>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            frame: None,
            backdrop: None,
            content_cache: None,
            content_key: String::new(),
            content_hits: vec![],
            hwnd: null_mut(),
            dpi: 1.0,
            scroll: 0,
            smooth_scroll: Default::default(),
            scroll_clock: None,
            frame_queued: false,
            expanded: true,
            hits: vec![],
            dragging: None,
            scrollbar_drag: None,
        }
    }
}
pub(super) const THEMES: [(&str, &str, u32); 12] = crate::surface::PRESETS;
const PICK_SURFACE_COLOR: u32 = WM_APP + 220;
impl App {
    pub(super) fn selection_color(&self) -> u32 {
        if self.dock.theme == crate::accent::THEME {
            self.accent_color
        } else {
            crate::accent::vivid(self.theme_color())
        }
    }
    pub(super) fn theme_color(&self) -> u32 {
        crate::surface::color(&self.dock.theme, self.accent_color)
    }
    pub(super) unsafe fn set_accent(&mut self, color: u32) {
        if self.accent_color == color {
            return;
        }
        self.accent_color = color;
        if self.dock.theme == crate::accent::THEME {
            self.dock.light = crate::accent::light(color);
            self.background_key.clear();
            self.overlay = None;
            self.rebuild_style(self.hwnd);
        }
        if !self.settings.hwnd.is_null() {
            InvalidateRect(self.settings.hwnd, null(), 0);
        }
    }
    pub(super) unsafe fn open_settings(&mut self, owner: HWND) {
        let accent = self.effective_accent_color();
        self.set_accent(accent);
        if !self.settings.hwnd.is_null() {
            ShowWindow(self.settings.hwnd, SW_SHOW);
            SetForegroundWindow(self.settings.hwnd);
            SetFocus(self.settings.hwnd);
            return;
        }
        let class = wide("LumenNativeDockSettings");
        let instance = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(settings_proc),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..zeroed()
        };
        RegisterClassW(&wc);
        let mut r: RECT = zeroed();
        GetWindowRect(owner, &mut r);
        let scale = GetDpiForWindow(owner) as f32 / 96.;
        let w = (568. * scale) as i32;
        let h = (668. * scale) as i32;
        let mut monitor: MONITORINFO = zeroed();
        monitor.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(
            MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST),
            &mut monitor,
        );
        let x = (r.left + (r.right - r.left - w) / 2).clamp(
            monitor.rcWork.left,
            (monitor.rcWork.right - w).max(monitor.rcWork.left),
        );
        let y = (r.top - 80).clamp(
            monitor.rcWork.top,
            (monitor.rcWork.bottom - h).max(monitor.rcWork.top),
        );
        let pointer = GetWindowLongPtrW(owner, GWLP_USERDATA);
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW,
            class.as_ptr(),
            wide("App Dock settings").as_ptr(),
            WS_POPUP,
            x,
            y,
            w,
            h,
            owner,
            null_mut(),
            instance,
            pointer as _,
        );
        if hwnd.is_null() {
            self.status = "Could not open App Dock settings".into();
            return;
        }
        self.settings.hwnd = hwnd;
        self.settings.dpi = GetDpiForWindow(hwnd) as f32 / 96.;
        round_window(hwnd, self.settings.dpi, 30);
        let none = 0xfffffffeu32;
        DwmSetWindowAttribute(hwnd, 34, &none as *const _ as _, 4);
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        SetFocus(hwnd);
        InvalidateRect(hwnd, null(), 0);
        self.paint_settings(hwnd);
    }
    fn settings_content_height(&self) -> i32 {
        let extra = if self.settings.expanded { 162 } else { 0 };
        455 + extra + 436 + 40 + 76
    }
    pub(super) unsafe fn settings_changed(&mut self, layout: bool, blur: bool) {
        if blur {
            let b = self.dock.blur;
            self.glass.borrow_mut().set_blur(b, self.dpi);
        }
        if layout {
            // Columns/icon size reflow content inside the user's existing
            // bounds. Only an explicit edge drag changes the window size.
            self.layout_edit(self.hwnd);
            let (w, h) = self.dimensions(self.hwnd);
            self.dock.size = Some([w, h]);
        }
        ShowWindow(
            self.edit,
            if self.search_visible() && self.group_selection.is_none() {
                SW_SHOW
            } else {
                SW_HIDE
            },
        );
        self.background_key.clear();
        self.overlay = None;
        self.rebuild_style(self.hwnd);
        InvalidateRect(self.hwnd, null(), 0);
        if !self.settings.hwnd.is_null() {
            InvalidateRect(self.settings.hwnd, null(), 0);
        }
    }
    unsafe fn paint_settings(&mut self, hwnd: HWND) {
        let frame_started = std::time::Instant::now();
        let mut ps: PAINTSTRUCT = zeroed();
        BeginPaint(hwnd, &mut ps);
        let mut rect: RECT = zeroed();
        GetClientRect(hwnd, &mut rect);
        let mut frame = self
            .settings
            .frame
            .take()
            .filter(|f| {
                f.width == rect.right && f.height == rect.bottom && f.dpi == self.settings.dpi
            })
            .or_else(|| {
                crate::compositor::Buffer::new(rect.right, rect.bottom, self.settings.dpi, 30.)
            })
            .expect("settings paint buffer");
        let dc = frame.dc;
        let bg = rgb(30, 32, 36);
        let scale = self.settings.dpi;
        let w = (rect.right as f32 / scale) as i32;
        let h = (rect.bottom as f32 / scale) as i32;
        let max_scroll = (self.settings_content_height() - h + 18).max(0);
        let now = self.now();
        if self.settings.scroll_clock.is_some() {
            self.settings.smooth_scroll.bounds(max_scroll as f32, now);
            self.settings.scroll = self.settings.smooth_scroll.value(now).round() as i32;
            if !self.settings.smooth_scroll.moving(now) {
                KillTimer(hwnd, 1);
                self.settings.scroll_clock = None;
            }
        } else {
            self.settings.scroll = self.settings.scroll.clamp(0, max_scroll);
            self.settings.smooth_scroll.max = max_scroll as f32;
            self.settings
                .smooth_scroll
                .snap(self.settings.scroll as f32);
        }
        let white = rgb(241, 242, 248);
        let dim = rgb(172, 188, 199);
        let backdrop_ok = self.settings.backdrop.as_ref().is_some_and(|b| {
            b.width == rect.right && b.height == rect.bottom && b.dpi == scale
        });
        if !backdrop_ok {
            let b = CreateSolidBrush(bg);
            FillRect(dc, &rect, b);
            DeleteObject(b);
            let c = Canvas::new(dc, scale);
            c.round(
                [0., 0., w as f32, h as f32],
                30.,
                rgb(30, 32, 36),
                255,
                false,
                false,
            );
            c.round(
                [0.5, 0.5, w as f32 - 0.5, h as f32 - 0.5],
                30.,
                0xffffff,
                22,
                true,
                false,
            );
            drop(c);
            let c = Canvas::new(dc, scale);
            c.round([17., 16., 45., 44.], 14., white, 14, false, false);
            c.round([17., 16., 45., 44.], 14., white, 24, true, false);
            c.line(&[(33., 23.), (27., 30.), (33., 37.)], white, 200, 1.3);
            c.text(
                "App Dock settings",
                [54., 14., w as f32 - 58., 46.],
                13.,
                true,
                white,
                0,
            );
            c.line(
                &[(w as f32 - 37., 25.), (w as f32 - 29., 33.)],
                dim,
                210,
                1.2,
            );
            c.line(
                &[(w as f32 - 29., 25.), (w as f32 - 37., 33.)],
                dim,
                210,
                1.2,
            );
            drop(c);
            if let Some(back) = crate::compositor::Buffer::plain(rect.right, rect.bottom, scale) {
                back.copy_from(dc);
                self.settings.backdrop = Some(back);
            }
        } else if let Some(back) = &self.settings.backdrop {
            frame.copy_from(back.dc);
        }
        let clip_top = (58. * scale) as i32;
        let clip_bottom = rect.bottom - (12. * scale) as i32;
        let saved = SaveDC(dc);
        IntersectClipRect(dc, 0, clip_top, rect.right, clip_bottom);
        let content_h = self.settings_content_height();
        let content_h_px = ((content_h - 58).max(1) as f32 * scale).ceil() as i32;
        let content_key = format!(
            "{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}",
            rect.right,
            scale,
            self.settings.expanded,
            self.accent_color,
            content_h_px,
            self.dock.tint,
            self.dock.blur,
            self.dock.frost_strength,
            self.dock.opacity,
            self.dock.columns,
            self.dock.icon_size,
            self.dock.magnification,
            self.dock.magnification_profile as usize,
            self.dock.auto_hide,
            self.dock.intelli_hide,
            self.dock.show_labels,
            self.dock.show_search,
            self.dock.sync_desktop,
            self.dock.screen_edge as usize,
            self.dock.theme,
            crate::license::is_pro(),
        );
        if self.settings.content_cache.is_none() || self.settings.content_key != content_key {
            if let Some(cache_buf) =
                crate::compositor::Buffer::plain(rect.right, content_h_px, scale)
            {
                let cdc = cache_buf.dc;
                let b = CreateSolidBrush(bg);
                let cache_rect = RECT {
                    left: 0,
                    top: 0,
                    right: rect.right,
                    bottom: content_h_px,
                };
                FillRect(cdc, &cache_rect, b);
                DeleteObject(b);
                let c = Canvas::new(cdc, scale);
                let scroll = 58;
                let mut hits = vec![];
                let tx = |text: &str, r: [i32; 4], size: f32, bold: bool, color: u32, align: i32| {
                    c.text(
                        text,
                        [
                            r[0] as f32,
                            (r[1] - scroll) as f32,
                            r[2] as f32,
                            (r[3] - scroll) as f32,
                        ],
                        size,
                        bold,
                        color,
                        align,
                    )
                };
                let round = |r: [i32; 4], radius: f32, alpha: u8, outline: bool| {
                    c.round(
                        [
                            r[0] as f32,
                            (r[1] - scroll) as f32,
                            r[2] as f32,
                            (r[3] - scroll) as f32,
                        ],
                        radius,
                        white,
                        alpha,
                outline,
                false,
            )
        };
        let line = |y: i32| {
            c.line(
                &[
                    (16., (y - scroll) as f32),
                    ((w - 16) as f32, (y - scroll) as f32),
                ],
                white,
                20,
                0.5,
            )
        };
        let mut hit = |r: [i32; 4], action| {
            hits.push(Hit { rect: r, action });
        };
        let toggle = |y: i32, on: bool| {
            let r = [w - 61, y + 10, w - 27, y + 30];
            round(r, 10., if on { 58 } else { 20 }, false);
            round(r, 10., 60, true);
            let x = if on { w - 37 } else { w - 51 };
            c.round(
                [
                    x as f32 - 7.,
                    (y + 13 - scroll) as f32,
                    x as f32 + 7.,
                    (y + 27 - scroll) as f32,
                ],
                7.,
                white,
                255,
                false,
                false,
            );
        };
        // Lumina Pro Status / Upgrade Banner
        let y_off = 76;
        let is_pro = crate::license::is_pro();
        let banner_box = [16, 60, w - 16, 126];
        if is_pro {
            c.round(
                [banner_box[0] as f32, (banner_box[1] - scroll) as f32, banner_box[2] as f32, (banner_box[3] - scroll) as f32],
                14.,
                0xffd700,
                24,
                false,
                false,
            );
            c.round(
                [banner_box[0] as f32, (banner_box[1] - scroll) as f32, banner_box[2] as f32, (banner_box[3] - scroll) as f32],
                14.,
                0xffd700,
                80,
                true,
                false,
            );
            tx(
                "★ Lumina Pro · Active",
                [28, 68, w - 28, 90],
                12.,
                true,
                0xffd700,
                0,
            );
            tx(
                "All features unlocked: Magnification, Auto-Hide, Coverflow & Widgets.",
                [28, 92, w - 28, 118],
                9.5,
                false,
                dim,
                0,
            );
        } else {
            c.round(
                [banner_box[0] as f32, (banner_box[1] - scroll) as f32, banner_box[2] as f32, (banner_box[3] - scroll) as f32],
                14.,
                white,
                14,
                false,
                false,
            );
            c.round(
                [banner_box[0] as f32, (banner_box[1] - scroll) as f32, banner_box[2] as f32, (banner_box[3] - scroll) as f32],
                14.,
                self.accent_color,
                75,
                true,
                false,
            );
            tx(
                "Lumina Free Edition",
                [28, 68, w - 170, 88],
                11.5,
                true,
                white,
                0,
            );
            tx(
                "Unlock Magnification, Auto-Hide, Music Coverflow & Widgets",
                [28, 90, w - 170, 118],
                9.5,
                false,
                dim,
                0,
            );
            let btn_r = [w - 162, 74, w - 26, 114];
            c.round(
                [btn_r[0] as f32, (btn_r[1] - scroll) as f32, btn_r[2] as f32, (btn_r[3] - scroll) as f32],
                10.,
                self.accent_color,
                220,
                false,
                false,
            );
            c.text(
                "Upgrade · $4.99",
                [btn_r[0] as f32, (btn_r[1] - scroll) as f32, btn_r[2] as f32, (btn_r[3] - scroll) as f32],
                10.5,
                true,
                0xffffff,
                1,
            );
            hit(btn_r, Action::UpgradePro);
            hit(banner_box, Action::UpgradePro);
        }

        tx(
            "Changes here apply only to App Dock.",
            [24, 62 + y_off, w - 24, 87 + y_off],
            11.,
            false,
            dim,
            0,
        );
        tx(
            "B A C K G R O U N D",
            [25, 94 + y_off, w - 25, 109 + y_off],
            9.,
            true,
            dim,
            0,
        );
        let extra = if self.settings.expanded { 162 } else { 0 };
        round([16, 112 + y_off, w - 16, 423 + extra + y_off], 16., 10, false);
        round([16, 112 + y_off, w - 16, 423 + extra + y_off], 16., 35, true);
        for (label, value, max, y, action, suffix) in [
            ("Glass tint", self.dock.tint, 100., 115 + y_off, Action::Tint, "%"),
            ("Blur radius", self.dock.blur, 80., 170 + y_off, Action::Blur, "px"),
            (
                "Frost strength",
                self.dock.frost_strength,
                100.,
                225 + y_off,
                Action::Strength,
                "%",
            ),
            (
                "Dock opacity",
                self.dock.opacity,
                100.,
                280 + y_off,
                Action::Opacity,
                "%",
            ),
        ] {
            tx(label, [28, y + 6, w - 80, y + 28], 11.5, false, white, 0);
            tx(
                &format!("{}{suffix}", value.round()),
                [w - 82, y + 6, w - 28, y + 28],
                10.,
                false,
                dim,
                2,
            );
            let end = w - 64;
            let fill = 28. + (end - 28) as f32 * value / max;
            c.round(
                [
                    28.,
                    (y + 35 - scroll) as f32,
                    end as f32,
                    (y + 39 - scroll) as f32,
                ],
                2.,
                dim,
                65,
                false,
                false,
            );
            c.round(
                [
                    28.,
                    (y + 35 - scroll) as f32,
                    fill.max(28.1),
                    (y + 39 - scroll) as f32,
                ],
                2.,
                white,
                190,
                false,
                false,
            );
            c.round(
                [
                    fill - 6.5,
                    y as f32 + 30.5 - scroll as f32,
                    fill + 6.5,
                    (y as f32 + 43.5 - scroll as f32),
                ],
                6.5,
                white,
                255,
                false,
                false,
            );
            tx(
                &format!("{}", value.round()),
                [w - 59, y + 24, w - 26, y + 49],
                12.,
                false,
                white,
                2,
            );
            hit([22, y + 25, w - 60, y + 52], action);
        }
        tx(
            "Dock opacity lets desktop windows show through.",
            [32, 343 + y_off, w - 30, 360 + y_off],
            9.,
            false,
            dim,
            0,
        );
        tx(
            "Search, groups, icons and labels keep their own opacity.",
            [32, 358 + y_off, w - 30, 375 + y_off],
            9.,
            false,
            dim,
            0,
        );
        line(386 + y_off);
        tx(
            if self.settings.expanded {
                "⌄ Surface palette"
            } else {
                "› Surface palette"
            },
            [30, 392 + y_off, w - 30, 419 + y_off],
            12.,
            false,
            dim,
            0,
        );
        hit([20, 386 + y_off, w - 20, 423 + y_off], Action::Palette);
        if self.settings.expanded {
            let cell = (w - 64) / 3;
            for (i, theme) in THEMES.iter().enumerate() {
                let x = 28 + (i % 3) as i32 * cell;
                let width = cell - 8;
                let color = if theme.0 == crate::accent::THEME {
                    self.accent_color
                } else if theme.0 == "custom" {
                    self.theme_color()
                } else {
                    theme.2
                };
                let chip_ink = if crate::contrast::luminance(color) > 0.42 {
                    rgb(24, 30, 39)
                } else {
                    rgb(248, 250, 253)
                };
                let y = 431 + y_off + (i / 3) as i32 * 36;
                let chip = [
                    x as f32,
                    (y - scroll) as f32,
                    (x + width) as f32,
                    (y + 29 - scroll) as f32,
                ];
                if crate::surface::is_gradient(theme.0) {
                    crate::surface::swatch(&c, chip, 9., theme.0, scale);
                } else {
                    c.round(chip, 9., color, 255, false, false);
                }
                if theme.0 == self.dock.theme
                    || theme.0 == "custom"
                        && crate::surface::custom_color(&self.dock.theme).is_some()
                {
                    c.round(
                        [
                            x as f32,
                            (y - scroll) as f32,
                            (x + width) as f32,
                            (y + 29 - scroll) as f32,
                        ],
                        9.,
                        chip_ink,
                        180,
                        true,
                        false,
                    );
                }
                tx(
                    theme.1,
                    [x + 8, y, x + width - 8, y + 29],
                    10.,
                    false,
                    chip_ink,
                    0,
                );
                hit([x, y, x + width, y + 29], Action::Theme(i));
            }
        }
        let start = 455 + extra + y_off;
        tx(
            "A P P  L A Y O U T",
            [25, start - 20, w - 25, start - 4],
            9.,
            true,
            dim,
            0,
        );
        round([16, start, w - 16, start + 420], 16., 10, false);
        round([16, start, w - 16, start + 420], 16., 35, true);
        tx(
            "Columns",
            [28, start + 3, w - 140, start + 26],
            11.5,
            false,
            white,
            0,
        );
        tx(
            "Used by the Lumen grid",
            [28, start + 23, w - 140, start + 38],
            9.5,
            false,
            dim,
            0,
        );
        round([w - 112, start + 8, w - 28, start + 34], 13., 16, false);
        round([w - 112, start + 8, w - 28, start + 34], 13., 25, true);
        tx(
            "−",
            [w - 110, start + 6, w - 84, start + 36],
            15.,
            false,
            dim,
            1,
        );
        tx(
            &self.dock.columns.to_string(),
            [w - 84, start + 6, w - 57, start + 36],
            11.5,
            true,
            white,
            1,
        );
        tx(
            "+",
            [w - 57, start + 6, w - 28, start + 36],
            15.,
            false,
            dim,
            1,
        );
        hit([w - 114, start, w - 84, start + 40], Action::Less);
        hit([w - 58, start, w - 22, start + 40], Action::More);
        line(start + 42);
        tx(
            "Icon size",
            [28, start + 48, w - 80, start + 70],
            11.5,
            false,
            white,
            0,
        );
        tx(
            &format!("{}px", self.dock.icon_size),
            [w - 82, start + 48, w - 28, start + 70],
            10.,
            false,
            dim,
            2,
        );
        let fill = 28. + (w - 92) as f32 * (self.dock.icon_size - 32) as f32 / 32.;
        c.round(
            [
                28.,
                (start + 80 - scroll) as f32,
                (w - 64) as f32,
                (start + 84 - scroll) as f32,
            ],
            2.,
            dim,
            65,
            false,
            false,
        );
        c.round(
            [
                28.,
                (start + 80 - scroll) as f32,
                fill.max(28.1),
                (start + 84 - scroll) as f32,
            ],
            2.,
            white,
            190,
            false,
            false,
        );
        c.round(
            [
                fill - 6.5,
                (start as f32 + 75.5 - scroll as f32),
                fill + 6.5,
                (start as f32 + 88.5 - scroll as f32),
            ],
            6.5,
            white,
            255,
            false,
            false,
        );
        tx(
            &self.dock.icon_size.to_string(),
            [w - 59, start + 69, w - 26, start + 94],
            12.,
            false,
            white,
            2,
        );
        hit([22, start + 68, w - 60, start + 99], Action::Icon);
        line(start + 100);
        tx(
            "Dock magnification",
            [28, start + 100, w - 80, start + 140],
            11.5,
            false,
            white,
            0,
        );
        toggle(start + 100, self.dock.effective_magnification());
        hit([w - 76, start + 100, w - 20, start + 140], Action::Magnification);
        line(start + 140);

        let prof_y = start + 140;
        tx(
            "Magnification curve",
            [28, prof_y, w - 170, prof_y + 40],
            11.5,
            false,
            white,
            0,
        );
        let accent = self.accent_color;
        let profiles = [
            ("Parabolic", crate::model::MagnificationProfile::Parabolic, w - 150, 68),
            ("Gaussian", crate::model::MagnificationProfile::Gaussian, w - 76, 56),
        ];
        for (name, prof_val, bx, bw) in profiles {
            let active = self.dock.magnification_profile == prof_val;
            c.round(
                [
                    bx as f32,
                    (prof_y + 8 - scroll) as f32,
                    (bx + bw) as f32,
                    (prof_y + 32 - scroll) as f32,
                ],
                12.,
                if active { accent } else { 0xffffff },
                if active { 180 } else { 28 },
                false,
                false,
            );
            tx(
                name,
                [bx, prof_y + 10, bx + bw, prof_y + 30],
                10.,
                false,
                if active { 0xffffff } else { white },
                1,
            );
            hit([bx, prof_y + 8, bx + bw, prof_y + 32], Action::Profile(prof_val));
        }
        line(prof_y + 40);

        for (label, on, y, action) in [
            (
                "Auto-hide dock",
                self.dock.effective_auto_hide(),
                start + 180,
                Action::AutoHide,
            ),
            (
                "Intelli-hide dock",
                self.dock.effective_intelli_hide(),
                start + 220,
                Action::IntelliHide,
            ),
            (
                "Show labels",
                self.dock.show_labels,
                start + 260,
                Action::Labels,
            ),
            (
                "Show search",
                self.dock.show_search,
                start + 300,
                Action::Search,
            ),
            (
                "Sync Desktop items",
                self.dock.sync_desktop,
                start + 340,
                Action::Desktop,
            ),
        ] {
            tx(label, [28, y, w - 80, y + 40], 11.5, false, white, 0);
            toggle(y, on);
            hit([w - 76, y, w - 20, y + 40], action);
            line(y + 40);
        }
        let edge_y = start + 380;
        tx("Screen edge", [28, edge_y, w - 240, edge_y + 36], 11.5, false, white, 0);
        let edges = [
            ("Bottom", crate::model::ScreenEdge::Bottom),
            ("Top", crate::model::ScreenEdge::Top),
            ("Left", crate::model::ScreenEdge::Left),
            ("Right", crate::model::ScreenEdge::Right),
        ];
        let btn_w = 48;
        let btn_start = w - 224;
        for (i, (name, edge_val)) in edges.iter().enumerate() {
            let bx = btn_start + i as i32 * 50;
            let active = self.dock.effective_screen_edge() == *edge_val;
            c.round(
                [
                    bx as f32,
                    (edge_y + 6 - scroll) as f32,
                    (bx + btn_w) as f32,
                    (edge_y + 30 - scroll) as f32,
                ],
                12.,
                if active { accent } else { 0xffffff },
                if active { 180 } else { 28 },
                false,
                false,
            );
            tx(name, [bx, edge_y + 8, bx + btn_w, edge_y + 28], 10., false, if active { 0xffffff } else { white }, 1);
            hit([bx, edge_y + 6, bx + btn_w, edge_y + 30], Action::Edge(*edge_val));
        }
        line(edge_y + 36);
        let footer_y = start + 436;
        tx(
            "Lumen · Native dock",
            [27, footer_y, w - 110, footer_y + 27],
            10.,
            false,
            dim,
            0,
        );
        tx(
            "Quit",
            [w - 75, footer_y, w - 27, footer_y + 27],
            11.,
            false,
            white,
            2,
        );
        hit([w - 82, footer_y - 5, w - 22, footer_y + 32], Action::Quit);
                drop(c);
                render::flush(cdc);
                self.settings.content_cache = Some(cache_buf);
                self.settings.content_key = content_key;
                self.settings.content_hits = hits;
            }
        }
        let scroll_f = if self.settings.scroll_clock.is_some() {
            self.settings.smooth_scroll.value(now)
        } else {
            self.settings.scroll as f32
        };
        if let Some(cache) = &self.settings.content_cache {
            frame.copy_scrolled_vertical(cache, clip_top, clip_bottom, scroll_f * scale);
            if let Some(back) = &self.settings.backdrop {
                frame.fade_list_edges(
                    back,
                    58.,
                    (h - 12) as f32,
                    scroll_f > 0.5,
                    scroll_f + 0.5 < max_scroll as f32,
                );
            }
        }
        RestoreDC(dc, saved);
        let scroll_i = scroll_f.round() as i32;
        let mut hits = vec![
            Hit {
                rect: [16, 14, 46, 46],
                action: Action::Close,
            },
            Hit {
                rect: [w - 46, 14, w - 16, 46],
                action: Action::Close,
            },
        ];
        for h_item in &self.settings.content_hits {
            let r = [
                h_item.rect[0],
                h_item.rect[1] - scroll_i,
                h_item.rect[2],
                h_item.rect[3] - scroll_i,
            ];
            if r[3] > 58 && r[1] < h - 12 {
                hits.push(Hit {
                    rect: r,
                    action: h_item.action,
                });
            }
        }
        self.settings.hits = hits;
        let content = content_h;
        if content > h - 14 {
            let track = (h - 90).max(30) as f32;
            let thumb = (track * (h - 60) as f32 / content as f32).max(35.);
            let max = (content - h + 18).max(1) as f32;
            let y = 70. + (track - thumb) * scroll_f / max;
            frame.fill_round([w as f32 - 8., y, w as f32 - 5., y + thumb], 1.5, white, 70);
        }
        frame.present(hwnd);
        self.settings.frame = Some(frame);
        EndPaint(hwnd, &ps);
        if IsWindowVisible(hwnd) != 0 && self.settings.scroll_clock.is_some() {
            crate::motion::pace_vsync(
                hwnd,
                frame_started,
                &mut self.settings.frame_queued,
                crate::motion::VSYNC_FRAME,
            );
        }
    }
    unsafe fn settings_action(&mut self, action: Action, x: i32) {
        self.settings.content_cache = None;
        let w = client_dips(self.settings.hwnd, self.settings.dpi).0;
        let t = ((x - 28) as f32 / (w - 92).max(1) as f32).clamp(0., 1.);
        let mut layout = false;
        match action {
            Action::UpgradePro => {
                crate::license::open_store_purchase();
                return;
            }
            Action::Close => {
                ShowWindow(self.settings.hwnd, SW_HIDE);
                self.settings.frame = None;
                self.settings.backdrop = None;
                self.settings.content_cache = None;
                self.check_auto_hide(self.hwnd);
                return;
            }
            Action::Tint => {
                let new_tint = (t * 100.).round();
                if new_tint > 0.0 && !crate::license::is_tint_allowed(new_tint) {
                    crate::license::open_store_purchase();
                    return;
                }
                self.dock.tint = new_tint;
            }
            Action::Strength => self.dock.frost_strength = (t * 100.).round(),
            Action::Blur => self.dock.blur = (t * 80.).round(),
            Action::Opacity => self.dock.opacity = (t * 100.).round(),
            Action::Palette => self.settings.expanded = !self.settings.expanded,
            Action::Theme(i) => {
                if i > 0 && !crate::license::is_theme_allowed(THEMES[i].0) {
                    crate::license::open_store_purchase();
                    return;
                }
                if THEMES[i].0 == "custom" {
                    PostMessageW(
                        self.settings.hwnd,
                        PICK_SURFACE_COLOR,
                        0,
                        self.theme_color() as isize,
                    );
                    return;
                }
                self.dock.theme = THEMES[i].0.into();
                self.dock.light = crate::accent::light(self.theme_color());
            }
            Action::Less => {
                self.dock.columns = self.dock.columns.saturating_sub(1).max(3);
                layout = true;
            }
            Action::More => {
                self.dock.columns = (self.dock.columns + 1).min(12);
                layout = true;
            }
            Action::Icon => {
                self.dock.icon_size = 32 + (t * 32.).round() as i32;
                layout = true;
            }
            Action::Labels => self.dock.show_labels = !self.dock.show_labels,
            Action::Search => self.dock.show_search = !self.dock.show_search,
            Action::Desktop => {
                self.dock.sync_desktop = !self.dock.sync_desktop;
                self.sync_desktop_items(self.hwnd);
            }
            Action::Magnification => {
                if !crate::license::is_magnification_allowed() {
                    crate::license::open_store_purchase();
                    return;
                }
                self.dock.magnification = !self.dock.magnification;
                if !self.dock.magnification {
                    self.motion.magnification_cursor = None;
                    self.motion.retarget(self.now());
                }
                layout = true;
            }
            Action::Profile(profile) => {
                if !crate::license::is_magnification_allowed() {
                    crate::license::open_store_purchase();
                    return;
                }
                self.dock.magnification_profile = profile;
                self.motion.magnification_profile = profile;
                layout = true;
            }
            Action::AutoHide => {
                if !crate::license::is_auto_hide_allowed() {
                    crate::license::open_store_purchase();
                    return;
                }
                self.dock.auto_hide = !self.dock.auto_hide;
                if self.dock.auto_hide || self.dock.intelli_hide {
                    self.align_to_edge(self.hwnd);
                    SetTimer(self.hwnd, AUTO_HIDE_TIMER, 100, None);
                } else {
                    KillTimer(self.hwnd, AUTO_HIDE_TIMER);
                    self.motion.hide_offset.snap(0.);
                    self.align_to_edge(self.hwnd);
                }
            }
            Action::IntelliHide => {
                if !crate::license::is_auto_hide_allowed() {
                    crate::license::open_store_purchase();
                    return;
                }
                self.dock.intelli_hide = !self.dock.intelli_hide;
                if self.dock.auto_hide || self.dock.intelli_hide {
                    self.align_to_edge(self.hwnd);
                    SetTimer(self.hwnd, AUTO_HIDE_TIMER, 100, None);
                } else {
                    KillTimer(self.hwnd, AUTO_HIDE_TIMER);
                    self.motion.hide_offset.snap(0.);
                    self.align_to_edge(self.hwnd);
                }
            }
            Action::Edge(edge) => {
                if !crate::license::is_edge_allowed(edge) {
                    crate::license::open_store_purchase();
                    return;
                }
                self.dock.screen_edge = edge;
                layout = true;
                self.align_to_edge(self.hwnd);
            }
            Action::Quit => {
                PostMessageW(self.hwnd, WM_CLOSE, 0, 0);
                return;
            }
        }
        self.settings_changed(layout, matches!(action, Action::Blur));
    }
}
unsafe fn client_dips(hwnd: HWND, scale: f32) -> (i32, i32) {
    let mut r: RECT = zeroed();
    GetClientRect(hwnd, &mut r);
    (
        (r.right as f32 / scale) as i32,
        (r.bottom as f32 / scale) as i32,
    )
}
unsafe extern "system" fn settings_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE {
        let cs = &*(lparam as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
    }
    if message == WM_NCCALCSIZE || message == WM_NCPAINT {
        return 0;
    }
    if message == WM_NCACTIVATE || message == WM_ERASEBKGND {
        return 1;
    }
    let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<App>;
    if pointer.is_null() {
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    if message == PICK_SURFACE_COLOR {
        if let Some(color) = crate::color_picker::choose(hwnd, lparam as u32) {
            if IsWindow(hwnd) == 0 || GetWindowLongPtrW(hwnd, GWLP_USERDATA) != pointer as isize {
                return 0;
            }
            if let Ok(mut app) = (*pointer).try_borrow_mut() {
                app.dock.theme = crate::surface::custom_key(color);
                app.dock.light = crate::accent::light(color);
                app.background_key.clear();
                app.overlay = None;
                app.settings.content_cache = None;
                let root = app.hwnd;
                app.rebuild_style(root);
                app.save();
                InvalidateRect(root, null(), 0);
                InvalidateRect(hwnd, null(), 0);
            }
        }
        return 0;
    }
    let Ok(mut app) = (*pointer).try_borrow_mut() else {
        return DefWindowProcW(hwnd, message, wparam, lparam);
    };
    match message {
        WM_PAINT => {
            app.paint_settings(hwnd);
            0
        }
        WM_NCHITTEST => {
            let (x, y) = xy(lparam);
            let mut r: RECT = zeroed();
            GetWindowRect(hwnd, &mut r);
            let scale = app.settings.dpi;
            let edge = crate::geometry::edge(
                x - r.left,
                y - r.top,
                r.right - r.left,
                r.bottom - r.top,
                (10. * scale) as i32,
                (40. * scale) as i32,
            );
            if edge != HTCLIENT {
                return edge as isize;
            }
            if y - r.top < (14. * scale) as i32
                || (y - r.top < (52. * scale) as i32
                    && x - r.left > (48. * scale) as i32
                    && x < r.right - (50. * scale) as i32)
            {
                HTCAPTION as isize
            } else {
                HTCLIENT as isize
            }
        }
        WM_NCLBUTTONDOWN if (HTLEFT..=HTBOTTOMRIGHT).contains(&(wparam as u32)) => {
            app.start_resize(hwnd, wparam as u32, lparam);
            0
        }
        WM_SIZE => {
            round_window(hwnd, app.settings.dpi, 30);
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_MOVE => {
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_DPICHANGED => {
            app.settings.dpi = (wparam as u16) as f32 / 96.;
            let r = &*(lparam as *const RECT);
            SetWindowPos(
                hwnd,
                null_mut(),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            round_window(hwnd, app.settings.dpi, 30);
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_LBUTTONDOWN => {
            SetFocus(hwnd);
            let (x, y) = xy(lparam);
            let x = (x as f32 / app.settings.dpi) as i32;
            let y = (y as f32 / app.settings.dpi) as i32;
            let (w, h) = client_dips(hwnd, app.settings.dpi);
            let content = app.settings_content_height();
            if content > h - 14 && x >= w - 16 && y >= 70 && y <= h - 20 {
                let track = (h - 90).max(30) as f32;
                let thumb = (track * (h - 60) as f32 / content as f32).max(35.);
                let max = (content - h + 18).max(1) as f32;
                let bar_y = 70. + (track - thumb) * app.settings.scroll as f32 / max;
                let grab = if (y as f32) >= bar_y && (y as f32) <= bar_y + thumb {
                    y as f32 - bar_y
                } else {
                    thumb * 0.5
                };
                app.settings.scrollbar_drag = Some(grab);
                let scroll = (((y as f32 - grab - 70.) / (track - thumb).max(1.)).clamp(0., 1.) * max)
                    .round() as i32;
                app.settings.scroll = scroll;
                app.settings.smooth_scroll.max = max;
                app.settings.smooth_scroll.snap(scroll as f32);
                app.settings.scroll_clock = None;
                KillTimer(hwnd, 1);
                SetCapture(hwnd);
                InvalidateRect(hwnd, null(), 0);
                return 0;
            }
            let action = app
                .settings
                .hits
                .iter()
                .find(|hit| {
                    x >= hit.rect[0] && x < hit.rect[2] && y >= hit.rect[1] && y < hit.rect[3]
                })
                .map(|h| h.action);
            if let Some(a) = action {
                if matches!(a, Action::Tint) && !crate::license::is_tint_allowed(1.0) {
                    crate::license::open_store_purchase();
                    return 0;
                }
                if matches!(
                    a,
                    Action::Tint | Action::Strength | Action::Blur | Action::Opacity | Action::Icon
                ) {
                    app.settings.dragging = Some(a);
                    SetCapture(hwnd);
                }
                app.settings_action(a, x);
                if app.settings.dragging.is_none() {
                    app.save();
                }
            }
            0
        }
        WM_MOUSEMOVE => {
            if app.resize_drag.is_some() {
                app.move_resize(hwnd, lparam);
                return 0;
            }
            if let Some(grab) = app.settings.scrollbar_drag {
                let (_, y) = xy(lparam);
                let y = y as f32 / app.settings.dpi;
                let (_, h) = client_dips(hwnd, app.settings.dpi);
                let content = app.settings_content_height();
                if content > h - 14 {
                    let track = (h - 90).max(30) as f32;
                    let thumb = (track * (h - 60) as f32 / content as f32).max(35.);
                    let max = (content - h + 18).max(1) as f32;
                    let scroll = (((y - grab - 70.) / (track - thumb).max(1.)).clamp(0., 1.) * max)
                        .round() as i32;
                    if scroll != app.settings.scroll {
                        app.settings.scroll = scroll;
                        app.settings.smooth_scroll.max = max;
                        app.settings.smooth_scroll.snap(scroll as f32);
                        InvalidateRect(hwnd, null(), 0);
                    }
                }
                return 0;
            }
            if let Some(action) = app.settings.dragging {
                let (x, _) = xy(lparam);
                let x = (x as f32 / app.settings.dpi) as i32;
                app.settings_action(action, x);
            }
            0
        }
        WM_LBUTTONUP => {
            if app.resize_drag.is_some() {
                app.finish_resize(hwnd);
            }
            if app.settings.scrollbar_drag.take().is_some() {
                ReleaseCapture();
            }
            if let Some(action) = app.settings.dragging.take() {
                ReleaseCapture();
                let layout = matches!(action, Action::Icon);
                let blur = matches!(action, Action::Blur);
                app.settings_changed(layout, blur);
                app.save();
            }
            0
        }
        WM_CAPTURECHANGED => {
            app.resize_drag = None;
            app.settings.scrollbar_drag = None;
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam >> 16) as u16 as i16) as f32 / 120.;
            let (_, h) = client_dips(hwnd, app.settings.dpi);
            let content = app.settings_content_height();
            let max = (content - h + 18).max(0) as f32;
            let now = app.now();
            app.settings.smooth_scroll.bounds(max, now);
            if app.settings.scroll_clock.is_none() {
                let cur = app.settings.scroll as f32;
                app.settings.smooth_scroll.snap(cur);
                app.settings.scroll_clock = Some(crate::motion::FrameClock::start());
            }
            app.settings.smooth_scroll.by(-delta * 72., now);
            app.settings.scroll = app.settings.smooth_scroll.value(now).round() as i32;
            SetTimer(hwnd, 1, crate::motion::frame_interval_ms().min(16), None);
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_TIMER if wparam == 1 => {
            let now = app.now();
            app.settings.scroll = app.settings.smooth_scroll.value(now).round() as i32;
            if !app.settings.frame_queued {
                InvalidateRect(hwnd, null(), 0);
            }
            if !app.settings.smooth_scroll.moving(now) {
                KillTimer(hwnd, 1);
                app.settings.scroll_clock = None;
            }
            0
        }
        m if m == crate::motion::VSYNC_FRAME => {
            app.settings.frame_queued = false;
            let now = app.now();
            app.settings.scroll = app.settings.smooth_scroll.value(now).round() as i32;
            if app.settings.smooth_scroll.moving(now) {
                InvalidateRect(hwnd, null(), 0);
            } else {
                KillTimer(hwnd, 1);
                app.settings.scroll_clock = None;
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_KEYDOWN if wparam == 0x1b => {
            ShowWindow(hwnd, SW_HIDE);
            app.settings.frame = None;
            app.settings.backdrop = None;
            app.settings.content_cache = None;
            let root = app.hwnd;
            app.check_auto_hide(root);
            0
        }
        WM_CLOSE => {
            ShowWindow(hwnd, SW_HIDE);
            app.settings.frame = None;
            app.settings.backdrop = None;
            app.settings.content_cache = None;
            let root = app.hwnd;
            app.check_auto_hide(root);
            0
        }
        WM_DESTROY => {
            app.settings.hwnd = null_mut();
            0
        }
        _ => {
            drop(app);
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
    }
}
