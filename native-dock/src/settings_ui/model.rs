//! Data model of a settings window: rows supplied by the owner and the changes
//! the window posts back. Values belong to callers.

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    Number(f32),
    Choice(String),
    Action,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub id: u32,
    pub value: Value,
}
#[derive(Clone, Debug)]
pub struct Choice {
    pub key: String,
    pub label: String,
    pub color: Option<u32>,
    pub(super) preview: Option<crate::widget_templates::Preview>,
}
impl Choice {
    pub fn new(key: impl Into<String>, label: impl Into<String>, color: Option<u32>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            color,
            preview: None,
        }
    }
}
#[derive(Clone, Debug)]
pub enum Row {
    Section(String),
    Widget {
        id: u32,
        settings_id: u32,
        pin_id: u32,
        label: String,
        hint: String,
        value: bool,
        pinned: bool,
    },
    Toggle {
        id: u32,
        label: String,
        hint: String,
        value: bool,
    },
    Slider {
        id: u32,
        label: String,
        value: f32,
        min: f32,
        max: f32,
        suffix: String,
    },
    Choices {
        id: u32,
        label: String,
        selected: String,
        options: Vec<Choice>,
    },
    Button {
        id: u32,
        label: String,
        color: Option<u32>,
    },
    Note(String),
    HighlightNote {
        text: String,
        color: u32,
    },
}
impl Row {
    pub fn section(label: impl Into<String>) -> Self {
        Self::Section(label.into())
    }
    pub fn toggle(id: u32, label: impl Into<String>, hint: impl Into<String>, value: bool) -> Self {
        Self::Toggle {
            id,
            label: label.into(),
            hint: hint.into(),
            value,
        }
    }
    pub fn slider(
        id: u32,
        label: impl Into<String>,
        value: f32,
        min: f32,
        max: f32,
        suffix: impl Into<String>,
    ) -> Self {
        Self::Slider {
            id,
            label: label.into(),
            value,
            min,
            max,
            suffix: suffix.into(),
        }
    }
    pub fn choices(
        id: u32,
        label: impl Into<String>,
        selected: impl Into<String>,
        options: Vec<Choice>,
    ) -> Self {
        Self::Choices {
            id,
            label: label.into(),
            selected: selected.into(),
            options,
        }
    }
    pub(crate) fn templates(
        id: u32,
        label: &str,
        selected: &str,
        mut options: Vec<Choice>,
        preview: crate::widget_templates::Preview,
    ) -> Self {
        for option in &mut options {
            option.preview = Some(preview);
        }
        Self::choices(id, label, selected, options)
    }

    pub fn button(id: u32, label: impl Into<String>) -> Self {
        Self::Button {
            id,
            label: label.into(),
            color: None,
        }
    }
    pub fn accent_button(id: u32, label: impl Into<String>, color: u32) -> Self {
        Self::Button {
            id,
            label: label.into(),
            color: Some(color),
        }
    }
    pub fn note(text: impl Into<String>) -> Self {
        Self::Note(text.into())
    }
    pub fn highlight_note(text: impl Into<String>, color: u32) -> Self {
        Self::HighlightNote {
            text: text.into(),
            color,
        }
    }
}

/// Drops group headings that have no rows under them (a heading followed by
/// another heading, or at the end), which owners leave when a group's rows
/// are conditional.
pub(super) fn prune_empty_sections(rows: &mut Vec<Row>) {
    let mut i = 0;
    while i < rows.len() {
        let empty = matches!(rows[i], Row::Section(_))
            && rows.get(i + 1).is_none_or(|next| matches!(next, Row::Section(_)));
        if empty {
            rows.remove(i);
        } else {
            i += 1;
        }
    }
}

/// Icon of a navigation page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageIcon {
    Widgets,
    Appearance,
    Layouts,
    DesktopMode,
    System,
    Pro,
    Updates,
    About,
}
/// One page of a paged settings window (left navigation).
#[derive(Clone, Debug)]
pub struct Page {
    /// Stable identity; the active page survives `set_pages` by key.
    pub key: String,
    pub label: String,
    /// Line under the page title.
    pub description: String,
    pub icon: PageIcon,
    /// Short tag shown beside the label, e.g. "PRO".
    pub badge: Option<String>,
    pub rows: Vec<Row>,
}

/// What a pointer or keyboard focus can land on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Target {
    Close,
    Page(usize),
    Scroll,
    Toggle(u32),
    Slider(u32),
    Choice(u32, usize),
    Button(u32),
}
/// A hit region in DIPs. Content hits are stored in content coordinates and
/// translated by the scroll offset each frame.
#[derive(Clone, Copy)]
pub(super) struct Hit {
    pub rect: [f32; 4],
    pub target: Target,
}
