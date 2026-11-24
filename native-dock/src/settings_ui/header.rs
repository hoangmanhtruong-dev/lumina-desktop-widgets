//! Shared widget title bar: geometry, settings/hide buttons and their cached icons.
use crate::{compositor::Buffer, render::Canvas};
use std::{cell::RefCell, mem::zeroed};
use windows_sys::Win32::{Foundation::{HWND, RECT}, Graphics::Gdi::HDC, UI::WindowsAndMessaging::GetClientRect};

pub const WIDGET_HEADER_TOP: f32 = 8.;
pub const WIDGET_HEADER_HEIGHT: f32 = 40.;
pub const WIDGET_TITLE_SIZE: f32 = 12.;
pub fn widget_title_visible(w: f32, h: f32) -> bool {
    w >= 420. && h >= 360.
}
pub fn widget_content_top(w: f32, h: f32) -> f32 {
    if widget_title_visible(w, h) {
        54.
    } else {
        14.
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderAction {
    Settings,
    Hide,
}
pub fn widget_header_hits(w: f32) -> [(HeaderAction, [f32; 4]); 2] {
    [
        (HeaderAction::Settings, [w - 84., 12., w - 52., 44.]),
        (HeaderAction::Hide, [w - 48., 12., w - 16., 44.]),
    ]
}
pub(super) const SETTINGS_SVG: &str = include_str!("../../assets/toolbar/5.svg");
const CLOSE_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"><path d="m6 6 12 12M18 6 6 18"/></svg>"##;
const PIN_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 17v5"/><path d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z"/></svg>"##;
const PIN_FILLED_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 17v5"/><path fill="currentColor" d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z"/></svg>"##;
thread_local! {
    static HEADER_IMAGES: RefCell<Vec<(usize, u32, u32, crate::render::Image)>> =
        const { RefCell::new(Vec::new()) };
}
pub fn clear_cache() {
    HEADER_IMAGES.with(|cache| cache.borrow_mut().clear());
}
pub(super) fn with_header_icon(kind: usize, dpi: f32, ink: u32, f: impl Fn(&crate::render::Image)) {
    let px = (16. * dpi * 2.).ceil().max(1.) as u32;
    let hit = HEADER_IMAGES.with(|cache| {
        let cache = cache.borrow();
        if let Some((_, _, _, img)) = cache.iter().find(|e| e.0 == kind && e.1 == px && e.2 == ink)
        {
            f(img);
            true
        } else {
            false
        }
    });
    if hit {
        return;
    }
    if let Some(image) = header_icon(kind, dpi, ink) {
        f(&image);
        HEADER_IMAGES.with(|cache| {
            let mut cache = cache.borrow_mut();
            if cache.len() >= 16 {
                cache.remove(0);
            }
            cache.push((kind, px, ink, image));
        });
    }
}
pub(super) fn header_icon(kind: usize, dpi: f32, ink: u32) -> Option<crate::render::Image> {
    let px = (16. * dpi * 2.).ceil().max(1.) as u32;
    thread_local! {static PIXELS:RefCell<Vec<(usize,u32,u32,Vec<u8>)>>=const {RefCell::new(Vec::new())};}
    if let Some(pixels) = PIXELS.with(|cache| {
        cache
            .borrow()
            .iter()
            .find(|e| e.0 == kind && e.1 == px && e.2 == ink)
            .map(|e| e.3.clone())
    }) {
        return crate::render::Image::from_rgba(px, px, pixels);
    }
    let color = format!(
        "#{:02x}{:02x}{:02x}",
        ink & 255,
        (ink >> 8) & 255,
        (ink >> 16) & 255
    );
    let svg = match kind {
        0 => SETTINGS_SVG,
        1 => CLOSE_SVG,
        2 => PIN_SVG,
        _ => PIN_FILLED_SVG,
    }
    .replace("currentColor", &color);
    let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(px, px)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(px as f32 / 24., px as f32 / 24.),
        &mut pixmap.as_mut(),
    );
    let pixels = pixmap.data().to_vec();
    PIXELS.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= 16 {
            cache.remove(0);
        }
        cache.push((kind, px, ink, pixels.clone()));
    });
    crate::render::Image::from_rgba(px, px, pixels)
}
pub unsafe fn draw_widget_header(
    dc: HDC,
    hwnd: HWND,
    dpi: f32,
    w: f32,
    title: &str,
    ink: u32,
    _hover: Option<HeaderAction>,
    pressed: Option<HeaderAction>,
) {
    let c = Canvas::new(dc, dpi);
    let mut r: RECT = zeroed();
    GetClientRect(hwnd, &mut r);
    if widget_title_visible(
        w,
        if hwnd.is_null() {
            f32::INFINITY
        } else {
            r.bottom as f32 / dpi
        },
    ) {
        c.text(title, [20., 8., w - 100., 48.], 12., true, ink, 0);
    }
    let motion = crate::widget_header::visual(hwnd);
    for (i, (action, r)) in widget_header_hits(w).into_iter().enumerate() {
        if motion.alpha < 0.001 {
            continue;
        }
        let amount = motion.hover[i];
        let light = crate::contrast::luminance(ink) < 0.5;
        c.round(
            [r[0] + 1., r[1] + 1., r[2] - 1., r[3] - 1.],
            15.,
            0xffffff,
            (motion.alpha * amount * if light { 140. } else { 42. }).round() as u8,
            false,
            false,
        );
        if amount > 0.01 {
            c.round(
                [r[0] + 1., r[1] + 1., r[2] - 1., r[3] - 1.],
                15.,
                0xffffff,
                (motion.alpha * amount * if light { 64. } else { 48. }).round() as u8,
                true,
                false,
            );
        }
        if pressed == Some(action) {
            c.round(
                r,
                16.,
                ink,
                (if light { 54. } else { 64. } * motion.alpha).round() as u8,
                false,
                false,
            );
        }
        with_header_icon(i, dpi, ink, |image| {
            let icon = Canvas::new(dc, dpi);
            icon.transform_about([r[0] + 16., r[1] + 16.], 1., motion.rotation[i]);
            icon.image_alpha(
                image,
                [r[0] + 8., r[1] + 8., r[0] + 24., r[1] + 24.],
                motion.alpha * (0.62 + amount * 0.28),
            );
        });
    }
}
pub unsafe fn retain_header_backing(frame: &mut Buffer, backing: &Buffer, hwnd: HWND, w: f32) {
    let motion = crate::widget_header::visual(hwnd);
    for (i, (_, r)) in widget_header_hits(w).into_iter().enumerate() {
        frame.retain_control_backing(
            backing,
            [r[0] + 1., r[1] + 1., r[2] - 1., r[3] - 1.],
            15.,
            motion.alpha * motion.hover[i],
        );
    }
}
