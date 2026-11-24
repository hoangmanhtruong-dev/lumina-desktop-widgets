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
