use serde::{Deserialize, Serialize};
use std::{collections::HashSet, path::Path};
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Display,
    Hdr,
    Source,
    Audio,
    Volume,
    Mute,
    Microphone,
    MicVolume,
    MicMute,
    /// Now Playing: the current Windows media session.
    Media,
    /// Built-in display brightness (laptop panels, through WMI).
    Brightness,
    /// Per-app volume (Core Audio sessions of the default output).
    Apps,
    /// Wi‑Fi, Bluetooth and dark mode switches.
    Toggles,
}
pub const KINDS: [Kind; 13] = [
    Kind::Media,
    Kind::Brightness,
    Kind::Apps,
    Kind::Toggles,
    Kind::Volume,
    Kind::Audio,
    Kind::Mute,
    Kind::Display,
    Kind::Hdr,
    Kind::Source,
    Kind::Microphone,
    Kind::MicVolume,
    Kind::MicMute,
];
impl Kind {
    pub fn group(self, target: &str) -> usize {
        match self {
            Self::Audio if !target.is_empty() => 1,
            Self::Volume | Self::Audio | Self::Mute => 0,
            Self::Microphone if !target.is_empty() => 3,
            Self::Microphone | Self::MicVolume | Self::MicMute => 2,
            Self::Display | Self::Source => 4,
            Self::Hdr => 5,
            Self::Media => 6,
            Self::Brightness => 7,
            Self::Apps => 8,
            Self::Toggles => 9,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Display => "Display",
            Self::Hdr => "HDR",
            Self::Source => "Monitor input",
            Self::Audio => "Audio output",
            Self::Volume => "Volume",
            Self::Mute => "Mute",
            Self::Microphone => "Microphone",
            Self::MicVolume => "Microphone volume",
            Self::MicMute => "Microphone mute",
            Self::Media => "Now playing",
            Self::Brightness => "Brightness",
            Self::Apps => "App volume",
            Self::Toggles => "Quick toggles",
        }
    }
    /// Card title in the app language.
    pub fn display_name(self) -> &'static str {
        crate::locale::tr(self.name(), Self::name_vi(self))
    }
    pub fn name_vi(self) -> &'static str {
        match self {
            Self::Display => "Màn hình",
            Self::Hdr => "HDR",
            Self::Source => "Đầu vào màn hình",
            Self::Audio => "Đầu ra âm thanh",
            Self::Volume => "Âm lượng",
            Self::Mute => "Tắt tiếng",
            Self::Microphone => "Micrô",
            Self::MicVolume => "Âm lượng micrô",
            Self::MicMute => "Tắt micrô",
            Self::Media => "Đang phát",
            Self::Brightness => "Độ sáng",
            Self::Apps => "Âm lượng ứng dụng",
            Self::Toggles => "Công tắc nhanh",
        }
    }
    pub fn is_group(self) -> bool {
        matches!(
            self,
            Self::Audio | Self::Microphone | Self::Display | Self::Source
        )
    }
    /// Slider cards: output and microphone volume, and display brightness.
    pub fn is_volume(self) -> bool {
        matches!(self, Self::Volume | Self::MicVolume | Self::Brightness)
    }
    pub fn is_input(self) -> bool {
        matches!(self, Self::Microphone | Self::MicVolume | Self::MicMute)
    }
    /// Cards no longer offered: output switching lives on the Volume card and the
    /// microphone cards were removed. Old configs still parse; these entries are dropped.
    pub fn retired(self) -> bool {
        matches!(self, Self::Audio | Self::Microphone | Self::MicVolume | Self::MicMute)
    }
}
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Control {
    pub id: String,
    pub kind: Kind,
    pub target: String,
    pub label: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub version: u32,
    pub open: bool,
    pub position: Option<[i32; 2]>,
    pub size: [i32; 2],
    pub design: String,
    pub palette: String,
    pub frosted: bool,
    pub tint: f32,
    pub opacity: f32,
    pub blur: f32,
    pub frost_strength: f32,
    pub floating: bool,
    pub controls: Vec<Control>,
    /// Set once the Displays card was swapped for Now Playing (one-time migration).
    /// Missing in older files, where it must read as `false`.
    #[serde(default)]
    pub now_playing: bool,
    /// Set once the Brightness card was added (one-time; hidden on screens without support).
    #[serde(default)]
    pub brightness_card: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            version: 1,
            open: true,
            position: None,
            size: [160, 446],
            design: "compact".into(),
            palette: "wallpaper-auto".into(),
            frosted: true,
            tint: 0.,
            opacity: 100.,
            blur: 10.,
            frost_strength: 100.,
            floating: false,
            now_playing: true,
            brightness_card: true,
            controls: [Kind::Volume, Kind::Brightness, Kind::Media]
                .into_iter()
                .enumerate()
                .map(|(i, kind)| Control {
                    id: format!("control-{i}"),
                    kind,
                    target: String::new(),
                    label: kind.name().into(),
                })
                .collect(),
        }
    }
}
impl Config {
    pub fn load(root: &Path) -> Result<Self, String> {
        let path = root.join("config/native-controls.json");
        let mut c: Self = if path.is_file() {
            serde_json::from_slice(&std::fs::read(&path).map_err(|e| e.to_string())?).map_err(
                |e| format!("Cannot read Control Center settings: {e}. File left untouched."),
            )?
        } else {
            Self::import(root)
        };
        if c.version != 1
            || ![c.tint, c.opacity, c.blur, c.frost_strength]
                .iter()
                .all(|v| v.is_finite())
        {
            return Err("Unsupported Control Center settings; file left untouched.".into());
        }
        c.size = [c.size[0].clamp(160, 1800), c.size[1].clamp(112, 1100)];
        c.tint = c.tint.clamp(0., 100.);
        c.opacity = c.opacity.clamp(0., 100.);
        c.blur = c.blur.clamp(0., 80.);
        c.frost_strength = c.frost_strength.clamp(0., 100.);
        if !matches!(
            c.design.as_str(),
            "lumen" | "cloud" | "soft-violet" | "liquid-pastel" | "compact"
        ) {
            c.design = "lumen".into();
        }
        c.palette =
            crate::surface::normalize(&c.palette).unwrap_or_else(|| "wallpaper-auto".into());
        let mut seen = HashSet::new();
        c.controls.retain(|v| {
            v.kind != Kind::Source
                && !v.id.is_empty()
                && v.id.len() <= 64
                && v.id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                && seen.insert(v.id.clone())
                && v.target.len() <= 1024
                && v.label.len() <= 256
        });
        c.migrate_now_playing();
        c.migrate_brightness();
        c.normalize_groups();
        for control in &mut c.controls {
            control.label = Self::localized_label(control.kind, std::mem::take(&mut control.label));
        }
        c.controls.truncate(40);
        Ok(c)
    }
    fn import(root: &Path) -> Self {
        let mut c = Self::default();
        if let Ok(raw) = std::fs::read(root.join("config/state.json")) {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&raw) {
                let s = &v["settings"];
                let p = &s["controlCenter"];
                if let Some(value) = p.get("controls") {
                    if let Ok(controls) = serde_json::from_value(value.clone()) {
                        c.controls = controls;
                        c.now_playing = false;
                        c.brightness_card = false;
                    }
                }
                if let (Some(w), Some(h)) =
                    (p["size"]["width"].as_i64(), p["size"]["height"].as_i64())
                {
                    c.size = [w as i32, h as i32];
                }
                if let (Some(x), Some(y)) =
                    (p["position"]["x"].as_i64(), p["position"]["y"].as_i64())
                {
                    c.position = Some([x as i32, y as i32]);
                }
                if let Some(d) = s["widgetDesign"]["controls"].as_str() {
                    c.design = d.into();
                }
                if let Some(t) = s["widgetTheme"]["controls"]
                    .as_str()
                    .or(s["theme"].as_str())
                {
                    c.palette =
                        crate::surface::normalize(t).unwrap_or_else(|| "wallpaper-auto".into());
                }
                if let Some(o) = s["widgetOpacity"]["controls"].as_f64() {
                    c.opacity = o as f32;
                }
                if let Some(open) = p["open"].as_bool() {
                    c.open = open;
                }
            }
        }
        c
    }
    pub fn save(&self, root: &Path) -> Result<(), String> {
        let dir = root.join("config");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let temp = dir.join("native-controls.json.tmp");
        std::fs::write(
            &temp,
            serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        unsafe {
            use windows_sys::Win32::Storage::FileSystem::*;
            if MoveFileExW(
                crate::model::wide(&temp).as_ptr(),
                crate::model::wide(dir.join("native-controls.json")).as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            ) == 0
            {
                return Err(std::io::Error::last_os_error().to_string());
            }
        }
        Ok(())
    }
    /// One-time swap of the Displays card for Now Playing (Displays can be
    /// added back from the manager).
    /// One-time addition of the Brightness card after Volume (it only shows on
    /// built-in panels that support it).
    fn migrate_brightness(&mut self) {
        if self.brightness_card {
            return;
        }
        self.brightness_card = true;
        if self.controls.iter().any(|c| c.kind == Kind::Brightness) {
            return;
        }
        let at = self.controls.iter().position(|c| c.kind == Kind::Volume).map_or(0, |i| i + 1);
        self.controls.insert(
            at,
            Control {
                id: "brightness".into(),
                kind: Kind::Brightness,
                target: String::new(),
                label: Kind::Brightness.name().into(),
            },
        );
    }
    fn migrate_now_playing(&mut self) {
        if self.now_playing {
            return;
        }
        self.now_playing = true;
        if self.controls.iter().any(|c| c.kind == Kind::Media) {
            return;
        }
        let media = Control {
            id: "now-playing".into(),
            kind: Kind::Media,
            target: String::new(),
            label: Kind::Media.name().into(),
        };
        match self.controls.iter().position(|c| c.kind == Kind::Display) {
            Some(i) => self.controls[i] = media,
            None => self.controls.push(media),
        }
    }
    pub fn normalize_groups(&mut self) {
        let mut seen = HashSet::new();
        self.controls.retain_mut(|c| {
            if c.kind.retired() {
                return false;
            }
            if c.kind == Kind::Mute {
                c.kind = Kind::Volume;
                c.label = "Volume".into();
            }
            if c.kind == Kind::MicMute {
                c.kind = Kind::MicVolume;
                c.label = "Microphone volume".into();
            }
            if c.kind.is_volume() || c.kind == Kind::Media {
                return seen.insert(c.kind);
            }
            if c.kind.is_group() && c.kind != Kind::Source {
                c.target.clear();
                c.label = if c.kind == Kind::Display {
                    "Displays"
                } else {
                    c.kind.name()
                }
                .into();
                seen.insert(c.kind)
            } else {
                true
            }
        });
    }
    /// Default titles (English or Vietnamese) follow the app language;
    /// names the user typed are kept.
    pub fn localized_label(kind: Kind, label: String) -> String {
        let defaults = [kind.name(), kind.display_name(), "Displays", "Màn hình", "Now playing", "Đang phát"];
        let is_default = label.is_empty()
            || label == kind.name()
            || label == Kind::name_vi(kind)
            || (kind == Kind::Display && defaults[2..4].contains(&label.as_str()));
        if is_default {
            if kind == Kind::Display {
                crate::locale::tr("Displays", "Màn hình").to_string()
            } else {
                kind.display_name().to_string()
            }
        } else {
            label
        }
    }
    pub fn add(&mut self, kind: Kind, target: String, label: String) {
        if kind.retired() {
            return;
        }
        let label = Self::localized_label(kind, label);
        let kind = match kind {
            Kind::Mute => Kind::Volume,
            Kind::MicMute => Kind::MicVolume,
            _ => kind,
        };
        if (kind.is_volume() || matches!(kind, Kind::Media | Kind::Apps | Kind::Toggles))
            && self.controls.iter().any(|c| c.kind == kind)
        {
            return;
        }
        let target = if kind.is_group() && kind != Kind::Source {
            String::new()
        } else {
            target
        };
        if kind.is_group() && kind != Kind::Source && self.controls.iter().any(|c| c.kind == kind) {
            return;
        }

        if self.controls.len() >= 40 {
            return;
        }
        let id = format!(
            "c-{:x}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        self.controls.push(Control {
            id,
            kind,
            target,
            label,
        });
    }
}
#[derive(Clone, Debug)]
pub struct Tile {
    pub index: usize,
    pub rect: [f32; 4],
}
pub const GROUP_NAMES: [&str; 8] = [
    "Audio controls",
    "Audio outputs",
    "Microphone controls",
    "Microphone inputs",
    "Displays",
    "HDR",
    "Now playing",
    "Brightness",
];
pub fn manager_layout(
    controls: &[Control],
    w: f32,
    h: f32,
    scroll: f32,
) -> (Vec<Tile>, Vec<(&'static str, [f32; 4])>, f32) {
    let cols = (((w - 36.) + 14.) / 260.).floor().max(1.) as usize;
    let cw = (w - 36. - (cols - 1) as f32 * 14.) / cols as f32;
    let (mut tiles, mut headers) = (vec![], vec![]);
    let mut y = 142.;
    for (group, title) in GROUP_NAMES.iter().enumerate() {
        let items: Vec<_> = controls
            .iter()
            .enumerate()
            .filter(|(_, c)| c.kind.group(&c.target) == group)
            .collect();
        if items.is_empty() {
            continue;
        }
        headers.push((*title, [18., y - scroll, w - 18., y + 24. - scroll]));
        y += 28.;
        for (i, (index, _)) in items.iter().enumerate() {
            let x = 18. + (i % cols) as f32 * (cw + 14.);
            let top = y + (i / cols) as f32 * 152. - scroll;
            tiles.push(Tile {
                index: *index,
                rect: [x, top, x + cw, top + 140.],
            });
        }
        y += ((items.len() + cols - 1) / cols) as f32 * 152. + 12.;
    }
    (tiles, headers, (y + 62. - h).max(0.))
}
#[cfg(test)]
pub fn layout(controls: &[Control], w: f32, h: f32, scroll: f32) -> (Vec<Tile>, f32, bool) {
    layout_devices(controls, w, h, scroll, [2, 2, 2, 1, 2])
}
pub fn layout_devices(
    controls: &[Control],
    w: f32,
    h: f32,
    scroll: f32,
    counts: [usize; 5],
) -> (Vec<Tile>, f32, bool) {
    layout_devices_for_design(controls, w, h, scroll, counts, "lumen")
}
/// Heights of the App volume and Quick toggles cards (grid layouts).
pub fn extra_height(kind: Kind, apps: usize, compact_design: bool) -> Option<f32> {
    match kind {
        // Title, then one 36 px row per app (at least the "nothing playing" row).
        Kind::Apps => Some(44. + 36. * apps.clamp(1, super::mixer::MAX_APPS) as f32),
        Kind::Toggles => Some(if compact_design { 86. } else { 76. }),
        _ => None,
    }
}
pub(super) fn compact_device_width(w: f32) -> f32 {
    (w - 60.).clamp(100., 176.)
}

pub fn layout_devices_for_design(
    controls: &[Control],
    w: f32,
    h: f32,
    scroll: f32,
    // Device counts (outputs, inputs, displays), whether media is playing (0/1)
    // and the number of apps with audio.
    counts: [usize; 5],
    design: &str,
) -> (Vec<Tile>, f32, bool) {
    let (top, pad, gap) = (60., 18., 10.);
    let compact = h <= 240.;
    let android_compact = design == "compact";
    let mut tiles = vec![];
    let count = |c: &Control| {
        if c.kind == Kind::Source {
            return 3;
        }
        counts[match c.kind {
            Kind::Audio => 0,
            Kind::Microphone => 1,
            _ => 2,
        }]
        .max(1)
    };
    if compact {
        let mut x = pad;
        let height = if android_compact {
            (h - top - pad).clamp(32., 56.)
        } else {
            (h - top - pad).clamp(32., 72.)
        };
        for (index, c) in controls.iter().enumerate() {
            let width = if matches!(c.kind, Kind::Media | Kind::Apps) {
                (w - 36.).min(260.)
            } else if c.kind == Kind::Toggles {
                (w - 36.).min(204.)
            } else if android_compact {
                if c.kind.is_volume() {
                    160.
                } else {
                    height
                }
            } else if c.kind.is_group() {
                24. + compact_device_width(w) * count(c) as f32
            } else if c.kind.is_volume() {
                (w - 36.).min(184.)
            } else {
                (w - 36.).min(132.)
            };
            tiles.push(Tile {
                index,
                rect: [x - scroll, top, x + width - scroll, top + height],
            });
            x += width + gap;
        }
        return (tiles, (x - gap + pad - w).max(0.), true);
    }
    let cols = if android_compact {
        ((w - 2. * pad + gap) / 88.).floor().max(1.) as usize
    } else {
        ((w - 2. * pad + gap) / 108.).floor().max(1.) as usize
    };
    let mut row: Vec<(usize, usize, f32)> = vec![];
    let mut y = top;
    let flush_row = |row: &mut Vec<(usize, usize, f32)>, y: &mut f32, tiles: &mut Vec<Tile>| {
        if row.is_empty() {
            return;
        }
        let k = row.len();
        let total_span: usize = row.iter().map(|(_, s, _)| *s).sum();
        let avail = (w - 2. * pad - gap * (k - 1) as f32).max(1.);
        let row_height = row.iter().map(|(_, _, rh)| *rh).fold(0f32, f32::max);
        let mut x = pad;
        for (idx, span, _) in row.drain(..) {
            let width = avail * (span as f32 / total_span as f32);
            tiles.push(Tile {
                index: idx,
                rect: [x, *y - scroll, x + width, *y + row_height - scroll],
            });
            x += width + gap;
        }
        *y += row_height + gap;
    };
    let mut col = 0;
    for (index, c) in controls.iter().enumerate() {
        let span = if matches!(c.kind, Kind::Media | Kind::Apps | Kind::Toggles) {
            cols
        } else if android_compact {
            if c.kind.is_volume() { cols } else { 1 }
        } else if c.kind.is_group() || c.kind.is_volume() {
            cols
        } else {
            1
        };
        if col + span > cols {
            flush_row(&mut row, &mut y, &mut tiles);
            col = 0;
        }
        let playing = counts[3] > 0;
        let height = if let Some(h) = extra_height(c.kind, counts[4], android_compact) {
            h
        } else if c.kind == Kind::Media {
            match (playing, android_compact) {
                (false, _) => 56.,
                (true, true) => 112.,
                (true, false) => 132.,
            }
        } else if android_compact {
            if c.kind.is_volume() { 64. } else { 86. }
        } else if c.kind.is_group() {
            36. + 34. * count(c) as f32
        } else {
            72.
        };
        row.push((index, span, height));
        col += span;
        if col == cols {
            flush_row(&mut row, &mut y, &mut tiles);
            col = 0;
        }
    }
    flush_row(&mut row, &mut y, &mut tiles);
    let end = if tiles.is_empty() { top } else { y - gap };
    (tiles, (end + pad - h).max(0.), false)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retired_audio_and_microphone_cards_are_dropped_and_cannot_return() {
        let mut c = Config::default();
        assert_eq!(
            c.controls.iter().map(|c| c.kind).collect::<Vec<_>>(),
            [Kind::Volume, Kind::Brightness, Kind::Media],
            "defaults to Volume, Brightness and Now Playing"
        );
        for (id, kind) in [
            ("pinned", Kind::Audio),
            ("mic", Kind::Microphone),
            ("micvol", Kind::MicVolume),
            ("micmute", Kind::MicMute),
            ("displays", Kind::Display),
        ] {
            c.controls.push(Control {
                id: id.into(),
                kind,
                target: String::new(),
                label: kind.name().into(),
            });
        }
        c.normalize_groups();
        let kinds: Vec<_> = c.controls.iter().map(|c| c.kind).collect();
        assert_eq!(kinds, [Kind::Volume, Kind::Brightness, Kind::Media, Kind::Display]);
        for kind in [Kind::Audio, Kind::Microphone, Kind::MicVolume, Kind::MicMute] {
            c.add(kind, String::new(), kind.name().into());
        }
        assert_eq!(c.controls.len(), 4);
        // Display groups keep their device-count based height; idle Now Playing is a 56 px strip.
        let (tiles, _, _) = layout_devices(&c.controls, 520., 420., 0., [4, 2, 2, 0, 0]);
        assert_eq!(tiles[3].rect[3] - tiles[3].rect[1], 36. + 34. * 2.);
        assert_eq!(tiles[2].rect[3] - tiles[2].rect[1], 56.);
        let (tiles, _, _) = layout_devices(&c.controls, 520., 420., 0., [4, 2, 2, 1, 0]);
        assert_eq!(tiles[2].rect[3] - tiles[2].rect[1], 132.);
    }
    #[test]
    fn layout_keeps_all_controls_inside_padded_scroll_content() {
        let mut c = Config::default();
        for k in KINDS {
            c.add(k, String::new(), k.name().into());
        }
        for w in [160., 180., 220., 320., 420., 760., 1200.] {
            for h in [112., 120., 180., 240., 400., 700.] {
                let (t, _, row) = layout(&c.controls, w, h, 0.);
                for a in &t {
                    assert!(a.rect[0] >= 18.);
                    assert!(a.rect[1] >= 54.);
                    assert!(a.rect[3] <= h - 18. + 0.01 || !row);
                    if !row {
                        assert!(a.rect[2] <= w - 18. + 0.01);
                    }
                }
                for (i, a) in t.iter().enumerate() {
                    for b in &t[i + 1..] {
                        assert!(
                            a.rect[2] <= b.rect[0]
                                || b.rect[2] <= a.rect[0]
                                || a.rect[3] <= b.rect[1]
                                || b.rect[3] <= a.rect[1]
                        );
                    }
                }
            }
        }
    }
    #[test]
    fn imports_legacy_controls_and_round_trips_without_touching_old_data() {
        let root =
            std::env::temp_dir().join(format!("lumen-controls-model-{}", std::process::id()));
        std::fs::create_dir_all(root.join("config")).unwrap();
        let old = r#"{"settings":{"controlCenter":{"open":true,"size":{"width":760,"height":120},"controls":[{"id":"mic","kind":"mic-volume","target":"","label":"Microphone"},{"id":"vol","kind":"volume","target":"","label":"Volume"}]},"widgetDesign":{"controls":"soft-violet"}}}"#;
        std::fs::write(root.join("config/state.json"), old).unwrap();
        let mut c = Config::load(&root).unwrap();
        // The retired microphone card is dropped; volume survives; Brightness and Now Playing are added once.
        assert_eq!(
            c.controls.iter().map(|c| c.kind).collect::<Vec<_>>(),
            [Kind::Volume, Kind::Brightness, Kind::Media]
        );
        assert_eq!(c.size, [760, 120]);
        assert_eq!(c.design, "soft-violet");
        c.palette = "gradient:dawn".into();
        c.save(&root).unwrap();
        assert_eq!(Config::load(&root).unwrap().palette, c.palette);
        assert_eq!(
            std::fs::read_to_string(root.join("config/state.json")).unwrap(),
            old
        );
        std::fs::write(root.join("config/native-controls.json"), "{bad").unwrap();
        assert!(Config::load(&root).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}
