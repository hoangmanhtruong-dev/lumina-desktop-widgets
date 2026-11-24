//! Row geometry shared by painting, scrolling and hit-testing. Rects are in
//! content coordinates (window DIPs before scrolling).
use super::{
    model::{Choice, Row},
    theme::{metrics, text},
};

/// The scrolling content column: window DIPs `x0..x1`, first row at `top`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Area {
    pub x0: f32,
    pub x1: f32,
    pub top: f32,
}
impl Area {
    /// Whole window width (no navigation).
    pub fn full(w: f32) -> Self {
        Self {
            x0: 0.,
            x1: w,
            top: metrics::CONTENT_START,
        }
    }
    pub fn width(&self) -> f32 {
        self.x1 - self.x0
    }
    /// Width of a full-width card.
    pub fn card_width(&self) -> f32 {
        self.width() - metrics::ROW_INSET * 2.
    }
}

/// How a `Row::Choices` is presented.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ChoiceStyle {
    /// A few short text options: one segmented control beside the label.
    Segmented,
    /// Text options in a grid of chips below the label.
    Chips,
    /// Colour / gradient swatches in a grid.
    Swatches,
    /// Large preview cards (widget templates, desktop layouts).
    Templates,
}

/// Rough single-line width of `s` at `size`; layout must not depend on a DC.
pub(super) fn text_width(s: &str, size: f32) -> f32 {
    s.chars()
        .map(|c| if c.is_ascii_uppercase() || !c.is_ascii() { 0.62 } else { 0.52 })
        .sum::<f32>()
        * size
}
/// Lines `s` needs when wrapped into `width`.
pub(super) fn text_lines(s: &str, size: f32, width: f32) -> usize {
    ((text_width(s, size) / width.max(1.)).ceil() as usize).max(1)
}
pub(super) fn segment_widths(options: &[Choice]) -> Vec<f32> {
    options
        .iter()
        .map(|o| text_width(&o.label, text::CONTROL) + 28.)
        .collect()
}
pub(super) fn choice_style(label: &str, options: &[Choice], card_w: f32) -> ChoiceStyle {
    if options.first().is_some_and(|o| o.preview.is_some()) {
        return ChoiceStyle::Templates;
    }
    if options.iter().any(|o| o.color.is_some()) {
        return ChoiceStyle::Swatches;
    }
    let segments: f32 = segment_widths(options).iter().sum::<f32>() + 6.;
    let fits = card_w - metrics::CARD_PAD * 3. - text_width(label, text::LABEL);
    if (2..=4).contains(&options.len()) && segments <= fits {
        ChoiceStyle::Segmented
    } else {
        ChoiceStyle::Chips
    }
}
/// Columns of a chip / swatch / template grid in a content column `cw` wide.
pub(super) fn choice_columns(cw: f32) -> usize {
    if cw < metrics::CHOICES_TWO_COLUMNS {
        2
    } else {
        3
    }
}
/// Columns of the widget-card grid in a content column `cw` wide.
pub(super) fn card_columns(cw: f32) -> usize {
    if cw >= metrics::CARD_TWO_COLUMNS {
        2
    } else {
        1
    }
}
/// Grid cell pitch (cell height, gap) for a choice style.
pub(super) fn grid_cell(style: ChoiceStyle) -> (f32, f32) {
    match style {
        ChoiceStyle::Templates => (metrics::TEMPLATE_HEIGHT, metrics::TEMPLATE_GAP),
        _ => (metrics::CHIP_HEIGHT, metrics::CHIP_GAP),
    }
}
/// Top of a choice grid relative to its card.
pub(super) const GRID_TOP: f32 = 44.;
pub(super) const GRID_BOTTOM_PAD: f32 = 14.;

/// Height of `row` in a content column `cw` wide.
pub(super) fn height(row: &Row, cw: f32) -> f32 {
    let card_w = cw - metrics::ROW_INSET * 2.;
    match row {
        Row::Section(_) => metrics::SECTION_HEIGHT,
        Row::Toggle { hint, .. } => {
            if hint.is_empty() {
                52.
            } else {
                64.
            }
        }
        Row::Widget { .. } => metrics::WIDGET_CARD_HEIGHT,
        Row::Slider { .. } => 64.,
        Row::Choices { label, options, .. } => {
            let style = choice_style(label, options, card_w);
            if style == ChoiceStyle::Segmented {
                return 60.;
            }
            let rows = options.len().div_ceil(choice_columns(cw)).max(1) as f32;
            let (cell, gap) = grid_cell(style);
            GRID_TOP + rows * cell + (rows - 1.) * gap + GRID_BOTTOM_PAD
        }
        Row::Button { color: None, .. } => 52.,
        Row::Button { color: Some(_), .. } => 44.,
        Row::Note(note) => 8. + text_lines(note, text::NOTE, card_w - 8.) as f32 * 18.,
        Row::HighlightNote { text: note, .. } => {
            let lines = text_lines(note, text::HINT + 1., card_w - metrics::CARD_PAD * 2. - 20.);
            (26. + lines as f32 * 19.).max(48.)
        }
    }
}

pub(super) fn row_layout(rows: &[Row], area: Area) -> Vec<[f32; 4]> {
    let mut result = Vec::with_capacity(rows.len());
    let cw = area.width();
    let mut y = area.top;
    let left = area.x0 + metrics::ROW_INSET;
    let right = area.x1 - metrics::ROW_INSET;
    let mut i = 0;
    while i < rows.len() {
        if matches!(rows[i], Row::Widget { .. }) {
            let count = rows[i..]
                .iter()
                .take_while(|r| matches!(r, Row::Widget { .. }))
                .count();
            let columns = card_columns(cw);
            let gap = metrics::WIDGET_CARD_GAP;
            let cell = (area.card_width() - gap * (columns - 1) as f32) / columns as f32;
            let step = metrics::WIDGET_CARD_HEIGHT + gap;
            for n in 0..count {
                let x = left + (n % columns) as f32 * (cell + gap);
                let top = y + (n / columns) as f32 * step;
                result.push([x, top, x + cell, top + metrics::WIDGET_CARD_HEIGHT]);
            }
            y += count.div_ceil(columns) as f32 * step - gap + metrics::ROW_GAP;
            i += count;
            continue;
        }
        let section = matches!(rows[i], Row::Section(_));
        if section && i > 0 {
            y += metrics::SECTION_GAP;
        }
        let h = height(&rows[i], cw);
        result.push([left, y, right, y + h]);
        y += h + if section { 0. } else { metrics::ROW_GAP };
        i += 1;
    }
    result
}
/// Total scrollable height including the end padding.
pub(super) fn content_height(rows: &[Row], area: Area) -> f32 {
    row_layout(rows, area)
        .last()
        .map_or(area.top + 20., |r| r[3] + metrics::END_PADDING)
}
