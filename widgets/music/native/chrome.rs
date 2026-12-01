//! Dock material primitives, cached rounded cover art, and consistent media controls.
use super::*;

impl State {
    pub(super) unsafe fn chrome(&mut self, bg: &mut Buffer, size: [f32; 2]) {
        let [w, h] = size;
        let color = self.surface_color();
        let light = crate::accent::light(color);
        let tint = if crate::glass::frosted_glass() {
            self.config.tint
        } else {
            100.
        };
        let fused = crate::fusion::fused(self.hwnd);
        let pane = if fused {
            [0., 0., w, h]
        } else {
            [4., 4., w - 4., h - 4.]
        };
        let radius = if fused { 0. } else { 34. };
        let c = Canvas::new(bg.dc, self.dpi);
        if !crate::surface::managed(&self.config.palette) {
            c.round(
                pane,
                radius,
                color,
                (tint * 2.55).round() as u8,
                false,
                false,
            );
        }
        crate::surface::paint(&c, pane, &self.config.palette, tint / 100.);
        c.coating(pane, radius);
        c.draw_pane_overlay(
            [bg.width as u32, bg.height as u32],
            self.dpi,
            tint / 100.,
            light,
            [0., 0., w, h],
        );
        c.widget_corner_reflection_for(self.hwnd, pane, radius, light);
    }

    /// Draws the cover image cropped into a smooth anti-aliased rounded rectangle,
    /// cached per `(url, identity, size, radius, dpi)` so it is only rasterized once.
    pub(super) unsafe fn rounded_cover(&self, c: &Canvas, url: &str, r: [f32; 4], radius: f32) {
        let (w, h) = (r[2] - r[0], r[3] - r[1]);
        if w <= 1. || h <= 1. {
            return;
        }
        let (pw, ph) = (
            (w * self.dpi).round().max(1.) as i32,
            (h * self.dpi).round().max(1.) as i32,
        );
        let identity = self.cover_image(url).map_or(0, Image::identity);
        let key = format!("{url}:{identity}:{pw}:{ph}:{:.1}:{:.2}", radius, self.dpi);
        if !self.rounded_art.borrow().contains_key(&key) {
            if let Some(buffer) = Buffer::plain(pw, ph, self.dpi) {
                let batch = render::AlphaBatch::new(buffer.dc, self.dpi);
                let canvas = Canvas::new(buffer.dc, self.dpi);
                self.draw_cover_raw(&canvas, url, [0., 0., w, h]);
                drop(canvas);
                drop(batch);
                let mut pixels = buffer.snapshot();
                for y in 0..ph {
                    for x in 0..pw {
                        let i = ((y * pw + x) * 4) as usize;
                        let alpha = (0.5
                            - crate::compositor::distance(
                                x as f32 + 0.5,
                                y as f32 + 0.5,
                                pw as f32,
                                ph as f32,
                                radius * self.dpi,
                                0.,
                            ))
                        .clamp(0., 1.);
                        for ch in 0..4 {
                            pixels[i + ch] = (pixels[i + ch] as f32 * alpha).round() as u8;
                        }
                        pixels.swap(i, i + 2);
                    }
                }
                if let Some(image) = Image::from_rgba(pw as u32, ph as u32, pixels) {
                    let mut cache = self.rounded_art.borrow_mut();
                    if cache.len() >= 16 {
                        cache.clear();
                    }
                    cache.insert(key.clone(), image);
                }
            }
        }
        if let Some(image) = self.rounded_art.borrow().get(&key) {
            c.image(image, r);
        }
    }

    pub(super) unsafe fn draw_cover_raw(&self, c: &Canvas, url: &str, r: [f32; 4]) {
        if let Some(img) = self.cover_image(url) {
            c.image(img, r);
        } else {
            // Sleek dark vinyl/music placeholder when no track art is loaded yet.
            let accent = self.art_accent.unwrap_or(0x4c362e);
            c.round(r, 0., 0x1c1e26, 235, false, false);
            c.round(r, 0., accent, 52, false, false);
            let cx = (r[0] + r[2]) * 0.5;
            let cy = (r[1] + r[3]) * 0.5;
            let d = (r[2] - r[0]).min(r[3] - r[1]);
            c.round(
                [cx - d * 0.28, cy - d * 0.28, cx + d * 0.28, cy + d * 0.28],
                d * 0.28,
                0xffffff,
                26,
                true,
                false,
            );
            c.text(
                "♫",
                [r[0], r[1], r[2], r[3]],
                (d * 0.36).clamp(14., 32.),
                false,
                0xffffff,
                1,
            );
        }
    }

    /// Draws an interactive glass media button (Play/Pause primary or secondary).
    pub(super) unsafe fn media_button(
        &mut self,
        c: &Canvas,
        r: [f32; 4],
        action: Action,
        enabled: bool,
        active: bool,
    ) {
        let (x, y) = ((r[0] + r[2]) / 2., (r[1] + r[3]) / 2.);
        let hover = self.hover.as_ref() == Some(&action);
        let down = hover && self.pressed.as_ref() == Some(&action);
        let play = action == Action::Toggle;
        let radius = (r[3] - r[1]).min(r[2] - r[0]) / 2.;
        let circle = [x - radius, y - radius, x + radius, y + radius];

        if play {
            self.control_plates.push((circle, radius));
            let fill = if self.light { 0x1e222b } else { 0xffffff };
            let alpha = if !enabled {
                90
            } else if down {
                205
            } else if hover {
                255
            } else {
                238
            };
            c.soft_shadow(circle, radius, if down { 16. } else { 28. }, 8., 3.);
            c.round(circle, radius, fill, alpha, false, false);
            let icon_color = if self.light { 0xffffff } else { 0x14171f };
            let kind = if self.playback.playing {
                icons::Kind::Pause
            } else {
                icons::Kind::Play
            };
            self.media_icons.draw(
                c,
                self.dpi,
                kind,
                [if self.playback.playing { x } else { x + 1.0 }, y],
                (radius * 0.92).clamp(12., 19.),
                icon_color,
                if enabled { 250 } else { 110 },
            );
        } else {
            if hover || down || active {
                let bg = if active {
                    self.accent_color()
                } else {
                    self.ink
                };
                let alpha = if active {
                    if hover { 72 } else { 52 }
                } else if down {
                    42
                } else {
                    26
                };
                c.round(circle, radius, bg, alpha, false, false);
            }
            let kind = match action {
                Action::Browse => icons::Kind::Open,
                Action::Search => icons::Kind::Search,
                Action::Previous => icons::Kind::Previous,
                Action::Next => icons::Kind::Next,
                Action::Shuffle => icons::Kind::Shuffle,
                Action::Repeat => match self.repeat_mode {
                    smtc::RepeatMode::Track => icons::Kind::RepeatOne,
                    _ => icons::Kind::Repeat,
                },
                Action::Mute => {
                    if self.volume_muted || self.volume_pct <= 0.5 {
                        icons::Kind::VolumeMute
                    } else if self.volume_pct < 50. {
                        icons::Kind::VolumeLow
                    } else {
                        icons::Kind::VolumeHigh
                    }
                }
                _ => return,
            };
            let color = if active {
                self.accent_color()
            } else {
                self.ink
            };
            let icon_alpha = if !enabled {
                72
            } else if active || hover {
                250
            } else {
                215
            };
            self.media_icons.draw(
                c,
                self.dpi,
                kind,
                [x, y],
                (radius * 1.02).clamp(11.5, 17.),
                color,
                icon_alpha,
            );
        }
        if enabled {
            self.buttons.push(Button { rect: r, action });
        }
    }
}
