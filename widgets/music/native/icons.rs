//! Vendored & inline Lucide vectors; native images are owned by the widget, never TLS.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Kind {
    Open,
    Queue,
    Play,
    Pause,
    Previous,
    Next,
    Library,
    Home,
    Search,
    VolumeHigh,
    VolumeLow,
    VolumeMute,
    Shuffle,
    Repeat,
    RepeatOne,
    ChevronDown,
}

#[derive(Default)]
pub(super) struct Icons(RefCell<HashMap<(Kind, u32, u32), Image>>);

impl Icons {
    pub fn clear(&self) {
        self.0.borrow_mut().clear();
    }
    pub unsafe fn draw(
        &self,
        c: &Canvas,
        dpi: f32,
        kind: Kind,
        center: [f32; 2],
        size: f32,
        color: u32,
        alpha: u8,
    ) {
        let px = (size * dpi * 2.).ceil().max(1.) as u32;
        let key = (kind, color, px);
        let mut cache = self.0.borrow_mut();
        if !cache.contains_key(&key) {
            if let Some(pixels) = raster(kind, color, px) {
                if let Some(image) = Image::from_rgba(px, px, pixels) {
                    if cache.len() >= 48 {
                        cache.clear();
                    }
                    cache.insert(key, image);
                }
            }
        }
        if let Some(image) = cache.get(&key) {
            c.image_alpha(
                image,
                [
                    center[0] - size / 2.,
                    center[1] - size / 2.,
                    center[0] + size / 2.,
                    center[1] + size / 2.,
                ],
                alpha as f32 / 255.,
            );
        }
    }
}

fn raster(kind: Kind, color: u32, px: u32) -> Option<Vec<u8>> {
    let svg = match kind {
        Kind::Open => include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/assets/music/external-link.svg"
        )),
        Kind::Queue => include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/assets/music/list-music.svg"
        )),
        Kind::Play => include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/assets/music/play.svg"
        )),
        Kind::Pause => include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/assets/music/pause.svg"
        )),
        Kind::Previous => include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/assets/music/skip-back.svg"
        )),
        Kind::Next => include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/assets/music/skip-forward.svg"
        )),
        Kind::Library => include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/assets/music/library.svg"
        )),
        Kind::Home => include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/assets/music/house.svg"
        )),
        Kind::Search => r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5"/></svg>"#,
        Kind::VolumeHigh => r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M11 5 6 9H3v6h3l5 4V5Z"/><path d="M15.5 8.5a5 5 0 0 1 0 7"/><path d="M18.8 5.8a9 9 0 0 1 0 12.4"/></svg>"#,
        Kind::VolumeLow => r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M11 5 6 9H3v6h3l5 4V5Z"/><path d="M15.5 8.5a5 5 0 0 1 0 7"/></svg>"#,
        Kind::VolumeMute => r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M11 5 6 9H3v6h3l5 4V5Z"/><path d="m22 9-6 6"/><path d="m16 9 6 6"/></svg>"#,
        Kind::Shuffle => r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m18 14 4 4-4 4"/><path d="m18 2 4 4-4 4"/><path d="M2 18h1.973a4 4 0 0 0 3.3-1.7l5.454-8.6a4 4 0 0 1 3.3-1.7H22"/><path d="M2 6h1.972a4 4 0 0 1 3.6 2.2"/><path d="M22 18h-6.041a4 4 0 0 1-3.3-1.8l-.359-.45"/></svg>"#,
        Kind::Repeat => r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m17 2 4 4-4 4"/><path d="M3 11v-1a4 4 0 0 1 4-4h14"/><path d="m7 22-4-4 4-4"/><path d="M21 13v1a4 4 0 0 1-4 4H3"/></svg>"#,
        Kind::RepeatOne => r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m17 2 4 4-4 4"/><path d="M3 11v-1a4 4 0 0 1 4-4h14"/><path d="m7 22-4-4 4-4"/><path d="M21 13v1a4 4 0 0 1-4 4H3"/><path d="M11 10h1v4"/></svg>"#,
        Kind::ChevronDown => r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="m6 9 6 6 6-6"/></svg>"#,
    };
    let svg = svg.replace(
        "currentColor",
        &format!(
            "#{:02x}{:02x}{:02x}",
            color & 255,
            (color >> 8) & 255,
            (color >> 16) & 255
        ),
    );
    let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).ok()?;
    let mut pixels = resvg::tiny_skia::Pixmap::new(px, px)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(px as f32 / 24., px as f32 / 24.),
        &mut pixels.as_mut(),
    );
    Some(pixels.data().to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lucide_media_icons_have_antialiased_strokes_and_clear_corners() {
        for kind in [
            Kind::Open,
            Kind::Queue,
            Kind::Play,
            Kind::Pause,
            Kind::Previous,
            Kind::Next,
            Kind::Library,
            Kind::Home,
            Kind::Search,
            Kind::VolumeHigh,
            Kind::VolumeLow,
            Kind::VolumeMute,
            Kind::Shuffle,
            Kind::Repeat,
            Kind::RepeatOne,
            Kind::ChevronDown,
        ] {
            let p = raster(kind, 0xffffff, 64).unwrap();
            assert_eq!(p[3], 0);
            assert!(p.chunks_exact(4).any(|p| p[3] > 0 && p[3] < 255));
            assert!(p.chunks_exact(4).any(|p| p[3] > 200));
        }
    }
}
