use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

pub const DESIGNS: [&str; 6] = [
    "standard",
    "compact",
    "chrono-ring",
    "flip-studio",
    "minimal-zen",
    "bento-stats",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum TimerMode {
    Focus,
    ShortBreak,
    LongBreak,
}

impl TimerMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Focus => crate::locale::tr("Focus", "Tập trung"),
            Self::ShortBreak => crate::locale::tr("Short Break", "Nghỉ ngắn"),
            Self::LongBreak => crate::locale::tr("Long Break", "Nghỉ dài"),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub version: u32,
    pub open: bool,
    pub floating: bool,
    pub position: Option<[i32; 2]>,
    pub size: [i32; 2],
    pub opacity: f32,
    pub template: crate::settings_ui::WidgetTemplate,
    pub design: String,
    pub tint: f32,
    pub frost_strength: f32,
    pub blur: f32,
    pub palette: String,
    pub focus_duration_mins: u32,
    pub short_break_mins: u32,
    pub long_break_mins: u32,
    pub completed_sessions: u32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: 1,
            open: true,
            floating: false,
            position: None,
            size: [280, 224],
            opacity: 100.,
            template: Default::default(),
            design: "standard".into(),
            tint: 40.,
            frost_strength: 100.,
            blur: 4.,
            palette: "gradient:sunset".into(),
            focus_duration_mins: 25,
            short_break_mins: 5,
            long_break_mins: 15,
            completed_sessions: 3,
        }
    }
}

impl Config {
    pub fn load(root: &Path) -> Result<Self, String> {
        let own = root.join("config/native-pomodoro.json");
        if own.exists() {
            let data = fs::read(&own).map_err(|e| e.to_string())?;
            let mut cfg: Self = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
            if !DESIGNS.contains(&cfg.design.as_str()) {
                cfg.design = match cfg.template {
                    crate::settings_ui::WidgetTemplate::Compact => "compact".into(),
                    crate::settings_ui::WidgetTemplate::Dashboard => "flip-studio".into(),
                    crate::settings_ui::WidgetTemplate::Studio => "chrono-ring".into(),
                    crate::settings_ui::WidgetTemplate::Standard => "standard".into(),
                };
            }
            Ok(cfg)
        } else {
            Ok(Self::default())
        }
    }

    pub fn save(&self, root: &Path) -> Result<(), String> {
        let own = root.join("config/native-pomodoro.json");
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        crate::model::write_config_async(own, bytes);
        Ok(())
    }
}
