//! Left navigation of a paged settings window (macOS Sequoia System Settings style):
//! Translucent tinted sidebar pane + colorful 24x24 Squircle icon tiles + rounded selection pill.
use super::{
    layout,
    model::{Hit, Page, PageIcon, Target},
    theme::{alpha, metrics, text, Palette},
};
use crate::render::{Canvas, Image};
use std::cell::RefCell;

pub(super) fn width(w: f32) -> f32 {
    if wide(w) {
        metrics::NAV_WIDE
    } else {
        metrics::NAV_RAIL
    }
}

pub(super) fn wide(w: f32) -> bool {
    w >= metrics::NAV_WIDE_MIN
}

pub(super) fn item_rect(index: usize, w: f32) -> [f32; 4] {
    let y = metrics::HEADER + 8. + index as f32 * (metrics::NAV_ITEM_HEIGHT + metrics::NAV_ITEM_GAP);
    [10., y, width(w) - 10., y + metrics::NAV_ITEM_HEIGHT]
}

pub(super) fn hits(count: usize, w: f32) -> Vec<Hit> {
    (0..count)
        .map(|i| Hit {
            rect: item_rect(i, w),
            target: Target::Page(i),
        })
        .collect()
}

/// Signature macOS System Settings squircle tile color (Win32 COLORREF `0x00BBGGRR`).
fn icon_tile_color(icon: PageIcon) -> u32 {
    match icon {
        PageIcon::Widgets => 0xff840a,     // Apple Blue #0A84FF
        PageIcon::Appearance => 0xf25abf,  // Vivid Purple #BF5AF2
        PageIcon::Layouts => 0xe6ad32,     // Ocean Cyan #32ADE6
        PageIcon::DesktopMode => 0xe65c5e, // Indigo Violet #5E5CE6
        PageIcon::System => 0x706c68,      // Space Slate #686C70
        PageIcon::Pro => 0x0a9fff,         // Warm Amber Gold #FF9F0A
        PageIcon::Updates => 0x58d130,     // Emerald Green #30D158
        PageIcon::About => 0xffb838,       // Sky Blue #38B8FF
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    c: &Canvas,
    pages: &[Page],
    active: usize,
    hover: Option<Target>,
    pressed: Option<Target>,
    w: f32,
    h: f32,
    dpi: f32,
    pal: Palette,
) {
    let sw = width(w);
    // Frosted sidebar pane separation
    c.round([1., 1., sw, h - 1.], 0., pal.sidebar, if pal.light { 165 } else { 150 }, false, false);
    c.line(
        &[(sw - 0.5, 10.), (sw - 0.5, h - 10.)],
        pal.stroke,
        pal.stroke_alpha.saturating_add(6),
        1.,
    );

    let show_labels = wide(w);
    for (i, page) in pages.iter().enumerate() {
        let r = item_rect(i, w);
        let cy = (r[1] + r[3]) * 0.5;
        let target = Target::Page(i);
        let is_active = i == active;

        if is_active {
            c.round(r, 10., pal.accent, if pal.light { 235 } else { 225 }, false, false);
        } else if pressed == Some(target) {
            c.round(r, 10., pal.ink, alpha::PRESSED, false, false);
        } else if hover == Some(target) {
            c.round(r, 10., pal.ink, alpha::HOVER, false, false);
        }

        // Colorful 24x24 macOS Squircle Icon Tile
        let tile_sz = 24.;
        let tx = if show_labels {
            r[0] + 9.
        } else {
            (r[0] + r[2] - tile_sz) * 0.5
        };
        let tile = [tx, cy - tile_sz * 0.5, tx + tile_sz, cy + tile_sz * 0.5];
        if is_active {
            c.round(tile, 6.5, 0xffffff, 48, false, false);
        } else {
            c.round(tile, 6.5, icon_tile_color(page.icon), 240, false, false);
        }
        with_icon(page.icon, dpi, 0xffffff, |image| {
            c.image(image, [tx + 4.5, cy - 7.5, tx + tile_sz - 4.5, cy + 7.5]);
        });

        if !show_labels {
            continue;
        }
        let mut label_right = r[2] - 10.;
        if let Some(badge) = &page.badge {
            let bw = layout::text_width(badge, text::BADGE) + 14.;
            let b = [r[2] - 8. - bw, cy - 9., r[2] - 8., cy + 9.];
            if is_active {
                c.round(b, 9., 0xffffff, 52, false, false);
                c.text_weighted(badge, b, text::BADGE, text::SEMIBOLD, 0xffffff, 1);
            } else {
                c.round(b, 9., pal.ink, 24, false, false);
                c.text_weighted(badge, b, text::BADGE, text::SEMIBOLD, pal.dim, 1);
            }
            label_right = b[0] - 6.;
        }
        c.text_weighted(
            &page.label,
            [tx + tile_sz + 10., cy - 11., label_right, cy + 11.],
            text::LABEL,
            if is_active { text::SEMIBOLD } else { text::REGULAR },
            if is_active { 0xffffff } else { pal.ink },
            0,
        );
    }
}

fn path(icon: PageIcon) -> &'static str {
    match icon {
        PageIcon::Widgets => "M3 3h7v7H3zM14 3h7v7h-7zM14 14h7v7h-7zM3 14h7v7H3z",
        PageIcon::Appearance => "M12 2.7 6.3 8.4a8 8 0 1 0 11.4 0z",
        PageIcon::Layouts => "M3 4h18v16H3zM9 4v16M9 12h12",
        PageIcon::DesktopMode => "M3 5h18v12H3zM7 20h10M7 14h10",
        PageIcon::System => "M4 5h16v11H4zM8 20h8M12 16v4",
        PageIcon::Pro => "m12 3 2.7 5.6 6.1.9-4.4 4.3 1 6.1L12 17l-5.4 2.9 1-6.1L3.2 9.5l6.1-.9z",
        PageIcon::Updates => "M20 11a8 8 0 0 0-14.8-4M4 3v4h4M4 13a8 8 0 0 0 14.8 4M20 21v-4h-4",
        PageIcon::About => "M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM12 16v-5M12 8h.01",
    }
}

thread_local! {
    static ICONS: RefCell<Vec<(PageIcon, u32, u32, Image)>> = const { RefCell::new(Vec::new()) };
}

fn with_icon(icon: PageIcon, dpi: f32, ink: u32, f: impl Fn(&Image)) {
    let px = (15. * dpi * 2.).ceil().max(1.) as u32;
    let found = ICONS.with(|cache| {
        let cache = cache.borrow();
        cache
            .iter()
            .find(|e| e.0 == icon && e.1 == px && e.2 == ink)
            .map(|e| f(&e.3))
            .is_some()
    });
    if found {
        return;
    }
    let Some(image) = render(icon, px, ink) else {
        return;
    };
    f(&image);
    ICONS.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= 32 {
            cache.remove(0);
        }
        cache.push((icon, px, ink, image));
    });
}

fn render(icon: PageIcon, px: u32, ink: u32) -> Option<Image> {
    let color = format!(
        "#{:02x}{:02x}{:02x}",
        ink & 255,
        (ink >> 8) & 255,
        (ink >> 16) & 255
    );
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{color}" stroke-width="2.0" stroke-linecap="round" stroke-linejoin="round"><path d="{}"/></svg>"#,
        path(icon)
    );
    let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(px, px)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(px as f32 / 24., px as f32 / 24.),
        &mut pixmap.as_mut(),
    );
    Image::from_rgba(px, px, pixmap.data().to_vec())
}

pub(super) fn clear_cache() {
    ICONS.with(|cache| cache.borrow_mut().clear());
}
