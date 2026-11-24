//! Per-widget appearance rows (opacity, palette, template) shared by widget settings.
use super::model::{Change, Choice, Row, Value};

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum WidgetTemplate {
    #[default]
    Standard,
    Compact,
    Dashboard,
}

impl WidgetTemplate {
    pub(crate) fn scale(self, fit: f32) -> f32 {
        match self {
            Self::Standard => fit,
            Self::Compact => fit.min(0.82),
            Self::Dashboard => fit,
        }
    }
}

pub(crate) fn appearance_rows(
    opacity: f32,
    palette: &str,
    template: WidgetTemplate,
    preview: crate::widget_templates::Preview,
    dashboard_label: &str,
) -> Vec<Row> {
    vec![
        Row::slider(1, crate::locale::tr("Opacity", "Độ đậm nền"), opacity, 0., 100., "%"),
        Row::choices(2, crate::locale::tr("Palette", "Bảng màu"), palette, palette_choices()),
        Row::templates(
            3,
            crate::locale::tr("Widget template", "Mẫu widget"),
            match template {
                WidgetTemplate::Standard => "standard",
                WidgetTemplate::Compact => "compact",
                WidgetTemplate::Dashboard => "dashboard",
            },
            vec![
                Choice::new("standard", crate::locale::tr("Standard", "Tiêu chuẩn"), None),
                Choice::new("compact", crate::locale::tr("Compact", "Thu gọn"), None),
                Choice::new("dashboard", dashboard_label, None),
            ],
            preview,
        ),
    ]
}

pub(crate) fn apply_appearance(
    change: Change,
    opacity: &mut f32,
    palette: &mut String,
    template: &mut WidgetTemplate,
) -> bool {
    match (change.id, change.value) {
        (1, Value::Number(value)) => {
            *opacity = value.clamp(0., 100.);
            false
        }
        (2, Value::Choice(value)) => {
            *palette = value;
            true
        }
        (3, Value::Choice(value)) => {
            *template = match value.as_str() {
                "compact" => WidgetTemplate::Compact,
                "dashboard" => WidgetTemplate::Dashboard,
                _ => WidgetTemplate::Standard,
            };
            false
        }
        _ => false,
    }
}

pub fn palette_choices() -> Vec<Choice> {
    crate::surface::PRESETS
        .iter()
        .map(|(k, l, c)| Choice::new(*k, palette_label(k, l), Some(*c)))
        .collect()
}
/// Display name of a surface preset. Gradient names are proper names and stay
/// as they are; the two functional entries are translated.
pub fn palette_label(key: &str, label: &'static str) -> &'static str {
    use crate::locale::tr;
    match key {
        crate::accent::THEME => tr("Wallpaper · Auto", "Theo hình nền"),
        "custom" => tr("Custom color…", "Màu tuỳ chọn…"),
        _ => label,
    }
}
