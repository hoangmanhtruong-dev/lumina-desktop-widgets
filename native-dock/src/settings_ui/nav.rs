//! Left navigation of a paged settings window. It is painted into the static
//! backdrop and restored over the scrolled content each frame, so scrolling
//! never re-renders it.
use super::{
    layout,
    model::{Hit, Page, PageIcon, Target},
    theme::{alpha, metrics, text, Palette},
};
use crate::render::{Canvas, Image};
use std::cell::RefCell;

/// Navigation column width for a window `w` DIPs wide.
pub(super) fn width(w: f32) -> f32 {
    if wide(w) {
        metrics::NAV_WIDE
    } else {
        metrics::NAV_RAIL
    }
}
/// Whether the navigation shows labels (otherwise an icon rail).
pub(super) fn wide(w: f32) -> bool {
    w >= metrics::NAV_WIDE_MIN
}
pub(super) fn item_rect(index: usize, w: f32) -> [f32; 4] {
    let y = metrics::HEADER + 8. + index as f32 * (metrics::NAV_ITEM_HEIGHT + metrics::NAV_ITEM_GAP);
    [8., y, width(w) - 8., y + metrics::NAV_ITEM_HEIGHT]
}
pub(super) fn hits(count: usize, w: f32) -> Vec<Hit> {
    (0..count)
        .map(|i| Hit {
            rect: item_rect(i, w),
            target: Target::Page(i),
        })
        .collect()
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
    c.line(
        &[(sw - 0.5, metrics::HEADER), (sw - 0.5, h - 16.)],
        pal.stroke,
        pal.stroke_alpha,
        1.,
    );
    let show_labels = wide(w);
    for (i, page) in pages.iter().enumerate() {
        let r = item_rect(i, w);
        let cy = (r[1] + r[3]) * 0.5;
        let target = Target::Page(i);
        let wash = if pressed == Some(target) {
            alpha::PRESSED
        } else if i == active {
            alpha::HOVER + 4
        } else if hover == Some(target) {
            alpha::HOVER - 4
        } else {
            0
        };
        if wash > 0 {
            c.round(r, 6., pal.ink, wash, false, false);
        }
        if i == active {
            c.round([r[0], cy - 8., r[0] + 3., cy + 8.], 1.5, pal.accent, 255, false, false);
        }
        let icon_x = if show_labels { r[0] + 12. } else { (r[0] + r[2]) * 0.5 - 9. };
        with_icon(page.icon, dpi, pal.ink, |image| {
            c.image(image, [icon_x, cy - 9., icon_x + 18., cy + 9.]);
        });
        if !show_labels {
            continue;
        }
        let mut label_right = r[2] - 8.;
        if let Some(badge) = &page.badge {
            let bw = layout::text_width(badge, text::BADGE) + 12.;
            let b = [r[2] - 8. - bw, cy - 9., r[2] - 8., cy + 9.];
            c.stroke(b, 4., pal.strong, 170, 1.);
            c.text_weighted(badge, b, text::BADGE, text::SEMIBOLD, pal.dim, 1);
            label_right = b[0] - 6.;
        }
        c.text_weighted(
            &page.label,
            [r[0] + 42., cy - 11., label_right, cy + 11.],
            text::LABEL,
            if i == active { text::SEMIBOLD } else { text::REGULAR },
            pal.ink,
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
/// Runs `f` with the icon rendered for `dpi` and `ink`, cached per thread.
fn with_icon(icon: PageIcon, dpi: f32, ink: u32, f: impl Fn(&Image)) {
    let px = (18. * dpi * 2.).ceil().max(1.) as u32;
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
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{color}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="{}"/></svg>"#,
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
/// Drops cached icons (renderer sessions end in tests).
pub(super) fn clear_cache() {
    ICONS.with(|cache| cache.borrow_mut().clear());
}
