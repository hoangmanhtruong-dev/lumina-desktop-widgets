//! Frame pipeline: cached chrome backdrop + cached full-height content,
//! blitted at the scroll offset every frame (see the 120Hz standard in AGENTS.md).
//! Only animating toggles and the close-button wash are drawn per frame.
use super::{
    controls::{self, Painter, SwitchOverlay},
    layout, nav,
    theme::{alpha, metrics, radius},
    Hit, State, Target, SCROLL_TIMER,
};
use crate::{compositor::Buffer, render::Canvas};
use std::mem::zeroed;
use windows_sys::Win32::{
    Foundation::RECT,
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::{GetClientRect, IsWindowVisible, KillTimer},
};

impl State {
    pub(super) unsafe fn paint(&mut self) {
        let frame_started = std::time::Instant::now();
        let mut ps = zeroed();
        BeginPaint(self.hwnd, &mut ps);
        let mut rect: RECT = zeroed();
        GetClientRect(self.hwnd, &mut rect);
        let [w, h] = self.size();
        let Some(mut frame) = self
            .frame
            .take()
            .filter(|f| f.width == rect.right && f.height == rect.bottom && f.dpi == self.dpi)
            .or_else(|| Buffer::new(rect.right, rect.bottom, self.dpi, radius::WINDOW))
        else {
            EndPaint(self.hwnd, &ps);
            return;
        };
        let dc = frame.dc;
        let pal = self.pal;
        self.paint_backdrop(&mut frame, &rect, w, h);
        let max_scroll = self.max_scroll(w, h);
        self.advance_scroll(max_scroll);
        self.hits = controls::chrome_hits(w).to_vec();
        if !self.pages.is_empty() {
            self.hits.extend(nav::hits(self.pages.len(), w));
        }
        let now = self.now();
        let animating = self.animating(now);

        let clip_top = (metrics::HEADER * self.dpi) as i32;
        let clip_bottom = rect.bottom - (metrics::FOOTER * self.dpi) as i32;
        let saved = SaveDC(dc);
        IntersectClipRect(dc, 0, clip_top, rect.right, clip_bottom);
        let overlays = self.paint_content(&rect, w, &animating);
        if let Some(cache) = &self.content_cache {
            frame.copy_scrolled_vertical(cache, clip_top, clip_bottom, self.scroll * self.dpi);
        }
        if !overlays.is_empty() {
            let c = Canvas::new(dc, self.dpi);
            for o in &overlays {
                let progress = self.toggles.get(&o.id).map_or(1., |t| t.sample(now));
                let dy = metrics::HEADER - self.scroll;
                let r = [o.rect[0], o.rect[1] + dy, o.rect[2], o.rect[3] + dy];
                controls::draw_switch(&c, r, progress, o.hover, pal);
            }
        }
        if let (Some(_), Some(back)) = (&self.content_cache, &self.backdrop) {
            frame.fade_list_edges(
                back,
                metrics::HEADER,
                h - metrics::FOOTER,
                self.scroll > 0.5,
                self.scroll + 0.5 < max_scroll,
            );
        }
        if let (false, Some(back)) = (self.pages.is_empty(), &self.backdrop) {
            // The navigation stays put while content scrolls beneath it.
            let right = (nav::width(w) * self.dpi).ceil() as i32;
            frame.copy_region_from(back, 0, clip_top, right, clip_bottom);
        }
        let focus_rect = self.place_content_hits(h).or_else(|| match self.focus {
            Some(Target::Page(i)) if i < self.pages.len() => Some(nav::item_rect(i, w)),
            _ => None,
        });
        if let Some(r) = focus_rect {
            let c = Canvas::new(dc, self.dpi);
            c.stroke(
                [r[0] - 2., r[1] - 2., r[2] + 2., r[3] + 2.],
                radius::FOCUS,
                pal.ink,
                alpha::FOCUS,
                2.,
            );
        }
        if let Some((yy, thumb, _)) = self.scroll_thumb(w, h) {
            frame.fill_round(
                [w - 9., yy, w - 5., yy + thumb],
                radius::SCROLL_THUMB,
                pal.strong,
                alpha::SCROLL_THUMB,
            );
            if let Some(rect) = self.scrollbar() {
                self.hits.push(Hit {
                    rect,
                    target: Target::Scroll,
                });
            }
        }
        RestoreDC(dc, saved);
        if self.hover == Some(Target::Close) || self.pressed == Some(Target::Close) {
            let c = Canvas::new(dc, self.dpi);
            controls::close_highlight(&c, w, pal, self.pressed == Some(Target::Close));
        }
        frame.present(self.hwnd);
        self.frame = Some(frame);
        if let Some(shadow) = &mut self.shadow {
            shadow.sync_with_radius(self.hwnd, self.dpi, 255, radius::WINDOW + 4.);
        }
        EndPaint(self.hwnd, &ps);
        if animating.is_empty() && self.anim_clock.is_some() {
            self.stop_animation();
        }
        if IsWindowVisible(self.hwnd) != 0
            && (self.scroll_clock.is_some() || self.anim_clock.is_some())
        {
            crate::motion::pace_vsync(
                self.hwnd,
                frame_started,
                &mut self.frame_queued,
                crate::motion::VSYNC_FRAME,
            );
        }
    }

    /// Repaints the window chrome into `frame` when its key changed (kept frozen
    /// while a move/resize drag is in progress), otherwise copies the cached backdrop.
    unsafe fn paint_backdrop(&mut self, frame: &mut Buffer, rect: &RECT, w: f32, h: f32) {
        let dc = frame.dc;
        let is_page = |t: &Target| matches!(t, Target::Page(_));
        let nav_hover = self.hover.filter(is_page);
        let nav_pressed = self.pressed.filter(is_page);
        let nav_key: String = self
            .pages
            .iter()
            .map(|p| format!("{}|{:?}|", p.label, p.badge))
            .collect();
        let key = format!(
            "{}:{}:{}:{:?}:{}:{}:{}:{:?}:{:?}",
            rect.right,
            rect.bottom,
            self.dpi,
            self.pal,
            self.title,
            nav_key,
            self.active_page,
            nav_hover,
            nav_pressed
        );
        let frozen = self.drag.is_some()
            && self.backdrop.as_ref().is_some_and(|b| {
                b.width == rect.right && b.height == rect.bottom && b.dpi == self.dpi
            });
        if self.backdrop.is_none() || self.key != key && !frozen {
            fill(dc, rect, self.pal.surface);
            if !cfg!(test) && crate::glass::frosted_glass() && self.glass.borrow().available() {
                self.glass
                    .borrow()
                    .draw_blended(dc, self.hwnd, rect.right, rect.bottom, 58);
            }
            let c = Canvas::new(dc, self.dpi);
            controls::chrome(&c, w, h, &self.title, self.pal);
            if !self.pages.is_empty() {
                nav::draw(
                    &c,
                    &self.pages,
                    self.active_page,
                    nav_hover,
                    nav_pressed,
                    w,
                    h,
                    self.dpi,
                    self.pal,
                );
            }
            drop(c);
            crate::render::flush(dc);
            if let Some(back) = Buffer::plain(rect.right, rect.bottom, self.dpi) {
                back.copy_from(dc);
                self.backdrop = Some(back);
            }
            self.key = key;
        } else if let Some(back) = &self.backdrop {
            frame.copy_from(back.dc);
        }
    }

    /// Steps the smooth-scroll animation, or clamps a static offset.
    unsafe fn advance_scroll(&mut self, max_scroll: f32) {
        let now = self.now();
        if self.scroll_clock.is_some() {
            self.smooth_scroll.bounds(max_scroll, now);
            self.scroll = self.smooth_scroll.value(now);
            if !self.smooth_scroll.moving(now) {
                KillTimer(self.hwnd, SCROLL_TIMER);
                self.scroll_clock = None;
            }
        } else {
            self.scroll = self.scroll.clamp(0., max_scroll);
            self.smooth_scroll.max = max_scroll;
            self.smooth_scroll.snap(self.scroll);
        }
    }

    /// Re-renders the full-height content cache when rows, size, theme,
    /// hover/press or the set of animating toggles changed. Returns the
    /// switches to draw on top of the frame this tick.
    unsafe fn paint_content(&mut self, rect: &RECT, w: f32, animating: &[u32]) -> Vec<SwitchOverlay> {
        let content_h_px = ((self.content_height(w) - metrics::HEADER + metrics::END_PADDING)
            .max(1.)
            * self.dpi)
            .ceil() as i32;
        let content = |t: &Target| !matches!(t, Target::Close | Target::Scroll | Target::Page(_));
        let hover = self.hover.filter(content);
        let pressed = self.pressed.filter(content);
        let area = self.area(w);
        let page = self.pages.get(self.active_page);
        let content_key = format!(
            "{}:{}:{:?}:{}:{}:{:?}:{:?}:{:?}:{:?}:{:?}",
            rect.right,
            self.dpi,
            self.pal,
            self.subtitle,
            content_h_px,
            hover,
            pressed,
            animating,
            area,
            page.map(|p| (&p.key, &p.description))
        );
        if self.content_cache.is_some() && self.content_key == content_key {
            return self.overlays.clone();
        }
        let Some(cache) = Buffer::plain(rect.right, content_h_px, self.dpi) else {
            return vec![];
        };
        let cdc = cache.dc;
        fill(
            cdc,
            &RECT {
                left: 0,
                top: 0,
                right: rect.right,
                bottom: content_h_px,
            },
            self.pal.surface,
        );
        let c = Canvas::new(cdc, self.dpi);
        let mut painter = Painter {
            c: &c,
            dc: cdc,
            dpi: self.dpi,
            area,
            pal: self.pal,
            pressed,
            hover,
            animating,
            hits: vec![],
            overlays: vec![],
        };
        match self.pages.get(self.active_page) {
            Some(page) => painter.page_title(&page.label, &page.description),
            None => painter.subtitle(&self.subtitle),
        }
        let positions = layout::row_layout(&self.rows, area);
        // Pre-pass: paint unified macOS Sequoia Inset Grouped Glass Containers
        // around contiguous runs of standard setting rows + 1px inset dividers.
        let mut idx = 0;
        while idx < self.rows.len() {
            if layout::is_groupable(&self.rows[idx]) {
                let start = idx;
                let mut dividers = Vec::new();
                while idx + 1 < self.rows.len() && layout::is_groupable(&self.rows[idx + 1]) {
                    dividers.push(positions[idx][3]);
                    idx += 1;
                }
                let group_bounds = [
                    positions[start][0],
                    positions[start][1],
                    positions[start][2],
                    positions[idx][3],
                ];
                painter.group_container(group_bounds, &dividers);
            }
            idx += 1;
        }
        for (row, bounds) in self.rows.iter().zip(&positions) {
            painter.row(row, *bounds);
        }
        let hits = std::mem::take(&mut painter.hits);
        let overlays = std::mem::take(&mut painter.overlays);
        drop(painter);
        drop(c);
        crate::render::flush(cdc);
        self.content_cache = Some(cache);
        self.content_key = content_key;
        self.content_hits = hits;
        self.overlays = overlays.clone();
        overlays
    }

    /// Moves visible content hits into window coordinates (clipped to the
    /// scroll viewport) and returns the focused control's rect, if visible.
    fn place_content_hits(&mut self, h: f32) -> Option<[f32; 4]> {
        let mut focus_rect = None;
        for hit in &self.content_hits {
            let mut r = [
                hit.rect[0],
                hit.rect[1] + metrics::HEADER - self.scroll,
                hit.rect[2],
                hit.rect[3] + metrics::HEADER - self.scroll,
            ];
            r[1] = r[1].max(metrics::HEADER);
            r[3] = r[3].min(h - metrics::FOOTER);
            if r[3] > r[1] {
                if self.focus == Some(hit.target) {
                    focus_rect = Some(r);
                }
                self.hits.push(Hit {
                    rect: r,
                    target: hit.target,
                });
            }
        }
        focus_rect
    }
}

unsafe fn fill(dc: HDC, rect: &RECT, color: u32) {
    let brush = CreateSolidBrush(color);
    FillRect(dc, rect, brush);
    DeleteObject(brush);
}
