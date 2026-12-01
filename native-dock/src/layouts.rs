use windows_sys::Win32::UI::WindowsAndMessaging::WM_APP;

pub const SAVE_POSITION: u32 = WM_APP + 230;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    Focus,
    Work,
    Minimal,
}

#[derive(Clone, Copy)]
pub enum Corner {
    Left,
    Right,
}

impl Layout {
    pub const ALL: [Self; 3] = [Self::Focus, Self::Work, Self::Minimal];

    pub fn key(self) -> &'static str {
        match self {
            Self::Focus => "focus",
            Self::Work => "work",
            Self::Minimal => "minimal",
        }
    }

    pub fn label(self) -> &'static str {
        use crate::locale::tr;
        match self {
            Self::Focus => tr("Focus", "Tập trung"),
            Self::Work => tr("Work", "Công việc"),
            Self::Minimal => tr("Minimal", "Tối giản"),
        }
    }

    pub fn placements(self) -> &'static [(&'static str, Corner)] {
        match self {
            Self::Focus => &[("pomodoro", Corner::Left), ("notes", Corner::Right)],
            Self::Work => &[("calendar", Corner::Left), ("notes", Corner::Right)],
            Self::Minimal => &[("clock", Corner::Left)],
        }
    }

    pub fn dock(self) -> bool {
        self != Self::Focus
    }
}

pub fn position(
    [left, top, right, bottom]: [i32; 4],
    [width, height]: [i32; 2],
    margin: i32,
    corner: Corner,
) -> [i32; 2] {
    let max_x = (right - width).max(left);
    let max_y = (bottom - height).max(top);
    let x = match corner {
        Corner::Left => left + margin,
        Corner::Right => right - width - margin,
    };
    [x.clamp(left, max_x), (top + margin).min(max_y)]
}

/// Returns whether a widget already has an explicit saved `position` on disk,
/// so default Bento placement only applies to widgets that have never been placed yet.
pub fn has_saved_position(root: &std::path::Path, id: &str) -> bool {
    let file = match id {
        "launcher" => "native-dock.json",
        "clock" => "native-clock.json",
        "clock-two" => "native-clock-secondary.json",
        "calendar" => "native-calendar.json",
        "sysmon" => "native-sysmon.json",
        "battery" => "native-battery.json",
        "weather" => "native-weather.json",
        "pomodoro" => "native-pomodoro.json",
        "notes" => "native-notes.json",
        "music" => "native-music.json",
        "controls" => "native-controls.json",
        _ => return false,
    };
    let Ok(bytes) = std::fs::read(root.join("config").join(file)) else {
        return false;
    };
    let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return false;
    };
    val.get("position").is_some_and(|p| !p.is_null())
}

/// Curated non-overlapping Bento Grid default bounds `[x, y, width, height]` (physical px)
/// for all 11 Lumina Widgets so enabling all of them at once produces a balanced desktop.
pub fn default_bento_bounds(
    id: &str,
    work: [i32; 4],
    dpi: f32,
    top_inset_dip: f32,
) -> [i32; 4] {
    let [left, top, right, bottom] = work;
    let px = |dip: f32| (dip * dpi).round() as i32;
    let margin = px(20.0);
    let gap = px(14.0);
    let top_y = top + margin + px(top_inset_dip);

    let col1_x = left + margin;
    let col2_x = col1_x + px(286.0) + gap;
    let right_col_w = px(286.0);
    let col4_x = right - margin - right_col_w;
    let col3_x = col4_x - gap - px(296.0);

    let raw = match id {
        // Left column: Clock -> Weather -> Control Center
        "clock" => [col1_x, top_y, px(236.0), px(236.0)],
        "weather" => [col1_x, top_y + px(236.0) + gap, px(286.0), px(214.0)],
        "controls" => [
            col1_x,
            top_y + px(236.0) + gap + px(214.0) + gap,
            px(256.0),
            px(284.0),
        ],
        // Inner-left column: Secondary Clock -> Sticky Notes
        "clock-two" => [col2_x, top_y, px(224.0), px(224.0)],
        "notes" => [col2_x, top_y + px(224.0) + gap, px(296.0), px(332.0)],
        // Inner-right column: Music -> Pomodoro
        "music" => [col3_x - px(16.0), top_y, px(312.0), px(220.0)],
        "pomodoro" => [col3_x + px(8.0), top_y + px(220.0) + gap, px(280.0), px(214.0)],
        // Far-right column: Calendar -> System Monitor -> Battery
        "calendar" => [col4_x, top_y, right_col_w, px(304.0)],
        "sysmon" => [col4_x, top_y + px(304.0) + gap, right_col_w, px(180.0)],
        "battery" => [
            col4_x,
            top_y + px(304.0) + gap + px(180.0) + gap,
            right_col_w,
            px(168.0),
        ],
        // Bottom-center: App Dock
        _ => {
            let dw = px(680.0);
            let dh = px(336.0);
            [
                left + ((right - left) - dw) / 2,
                bottom - margin - dh,
                dw,
                dh,
            ]
        }
    };
    fit_bounds(work, raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_layouts_round_trip_and_preserve_other_entries() {
        let root =
            std::env::temp_dir().join(format!("lumen-layout-storage-{}", std::process::id()));
        let snapshot = Snapshot {
            visibility: vec![("clock".into(), true), ("notes".into(), false)],
            bounds: vec![("clock".into(), [-600, 50, 300, 200])],
        };
        let first = save_personal(&root, &[], "  Tập trung  ", snapshot.clone()).unwrap();
        let second = save_personal(&root, &first, "Buổi tối", Snapshot::default()).unwrap();
        let replaced = save_personal(&root, &second, "Buổi tối", snapshot.clone()).unwrap();
        let loaded = load_personal(&root).unwrap();
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].name, "Tập trung");
        assert_eq!(loaded[0].desktop, snapshot);
        assert_eq!(loaded[1].desktop, replaced[1].desktop);
        assert!(save_personal(&root, &loaded, " ", Snapshot::default()).is_err());
        std::fs::remove_file(personal_path(&root)).unwrap();
    }

    #[test]
    fn saved_bounds_fit_when_a_monitor_is_disconnected() {
        assert_eq!(
            fit_bounds([0, 0, 1440, 900], [-1900, 70, 320, 240]),
            [0, 70, 320, 240]
        );
        assert_eq!(
            fit_bounds([0, 0, 800, 600], [350, 700, 900, 500]),
            [0, 100, 800, 500]
        );
    }

    #[test]
    fn positions_stay_in_the_work_area_with_negative_origin_and_oversize() {
        let work = [-1920, 100, 0, 1000];
        assert_eq!(position(work, [300, 300], 24, Corner::Left), [-1896, 124]);
        assert_eq!(position(work, [300, 300], 24, Corner::Right), [-324, 124]);
        assert_eq!(
            position(work, [2400, 1200], 24, Corner::Right),
            [-1920, 100]
        );
    }
}

pub const PERSONAL_LIMIT: usize = 32;

#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct Snapshot {
    pub visibility: Vec<(String, bool)>,
    // Screen coordinates and physical dimensions: x, y, width, height.
    pub bounds: Vec<(String, [i32; 4])>,
}

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
pub struct PersonalLayout {
    pub name: String,
    pub desktop: Snapshot,
}

fn personal_path(root: &std::path::Path) -> std::path::PathBuf {
    root.join("config/personal-layouts.json")
}

pub fn load_personal(root: &std::path::Path) -> Result<Vec<PersonalLayout>, String> {
    let data = match std::fs::read(personal_path(root)) {
        Ok(data) => data,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(error) => return Err(error.to_string()),
    };
    let layouts: Vec<PersonalLayout> = serde_json::from_slice(&data)
        .map_err(|error| format!("Cannot read personal layouts: {error}"))?;
    if layouts.len() > PERSONAL_LIMIT {
        return Err("Too many entries in personal layouts file.".into());
    }
    Ok(layouts)
}

pub fn save_personal(
    root: &std::path::Path,
    layouts: &[PersonalLayout],
    name: &str,
    desktop: Snapshot,
) -> Result<Vec<PersonalLayout>, String> {
    use crate::locale::tr;
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 40 || name.chars().any(char::is_control) {
        return Err(tr(
            "Enter a layout name of 1–40 characters.",
            "Nhập tên bố cục từ 1–40 ký tự.",
        )
        .into());
    }
    let mut next = layouts.to_vec();
    if let Some(existing) = next.iter_mut().find(|layout| layout.name == name) {
        existing.desktop = desktop;
    } else {
        if next.len() >= PERSONAL_LIMIT {
            return Err(tr(
                "You can save up to 32 personal layouts.",
                "Bạn có thể lưu tối đa 32 bố cục cá nhân.",
            )
            .into());
        }
        next.push(PersonalLayout {
            name: name.into(),
            desktop,
        });
    }
    let bytes = serde_json::to_vec_pretty(&next).map_err(|error| error.to_string())?;
    crate::model::write_config(&personal_path(root), &bytes).map_err(|error| error.to_string())?;
    Ok(next)
}

pub fn fit_bounds(
    [left, top, right, bottom]: [i32; 4],
    [x, y, width, height]: [i32; 4],
) -> [i32; 4] {
    let width = width.clamp(1, (right - left).max(1));
    let height = height.clamp(1, (bottom - top).max(1));
    [
        x.clamp(left, (right - width).max(left)),
        y.clamp(top, (bottom - height).max(top)),
        width,
        height,
    ]
}
