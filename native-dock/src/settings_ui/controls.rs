//! Drawing of every row kind into the scrolling content cache. Each function
//! paints one control and records its hit regions; geometry comes from
//! `layout`, colours and sizes from `theme`.
use super::{
    header::with_header_icon,
    layout::{self, ChoiceStyle},
    model::{Choice, Hit, Row, Target},
    theme::{alpha, metrics, radius, text, Palette},
};
use crate::{locale::tr, render::Canvas};
use windows_sys::Win32::Graphics::Gdi::HDC;

/// Horizontal slop added around a slider rail for its hit region.
pub(super) const SLIDER_HIT_PAD: f32 = 10.;

/// Content-cache coordinates: the cache starts at the bottom of the title bar.
pub(super) fn shift(r: [f32; 4]) -> [f32; 4] {
    [r[0], r[1] - metrics::HEADER, r[2], r[3] - metrics::HEADER]
}
fn inflate(r: [f32; 4], d: f32) -> [f32; 4] {
    [r[0] - d, r[1] - d, r[2] + d, r[3] + d]
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Interaction {
    Rest,
    Hover,
    Pressed,
}

/// A toggle whose knob is animating: left out of the cache and drawn on top
/// of the frame every tick instead (rect in content-cache coordinates).
#[derive(Clone, Copy, Debug)]
pub(super) struct SwitchOverlay {
    pub id: u32,
    pub rect: [f32; 4],
    pub hover: bool,
}

pub(super) struct Painter<'a> {
    pub c: &'a Canvas,
    /// Device context of the content cache, for nested canvases (previews).
    pub dc: HDC,
    pub dpi: f32,
    /// Scrolling content column.
    pub area: layout::Area,
    pub pal: Palette,
    pub pressed: Option<Target>,
    pub hover: Option<Target>,
    /// Toggle ids currently animating (drawn as overlays).
    pub animating: &'a [u32],
    pub hits: Vec<Hit>,
    pub overlays: Vec<SwitchOverlay>,
}

/// Switch track + knob. `on` is the animation progress (0 = off, 1 = on).
pub(super) fn draw_switch(c: &Canvas, r: [f32; 4], on: f32, hover: bool, pal: Palette) {
    let on = on.clamp(0., 1.);
    let off = 1. - on;
    let a = |v: f32| (v * 255.).round() as u8;
    if off > 0. {
        if hover {
            c.round(r, radius::TOGGLE, pal.ink, (alpha::HOVER as f32 * off) as u8, false, false);
        }
        c.stroke(inflate(r, -0.5), radius::TOGGLE - 0.5, pal.strong, a(off), 1.);
    }
    if on > 0. {
        c.round(r, radius::TOGGLE, pal.accent, a(on), false, false);
    }
    let knob = if hover { 14. } else { 12. };
    let cy = (r[1] + r[3]) * 0.5;
    let x0 = r[0] + 4. + knob * 0.5;
    let x1 = r[2] - 4. - knob * 0.5;
    let cx = x0 + (x1 - x0) * on;
    let k = [cx - knob * 0.5, cy - knob * 0.5, cx + knob * 0.5, cy + knob * 0.5];
    if off > 0. {
        c.round(k, knob * 0.5, pal.dim, a(off), false, false);
    }
    if on > 0. {
        c.round(k, knob * 0.5, pal.on_accent, a(on), false, false);
    }
}

impl Painter<'_> {
    fn hit(&mut self, rect: [f32; 4], target: Target) {
        self.hits.push(Hit { rect, target });
    }
    fn state(&self, target: Target) -> Interaction {
        if self.pressed == Some(target) {
            Interaction::Pressed
        } else if self.hover == Some(target) {
            Interaction::Hover
        } else {
            Interaction::Rest
        }
    }
    /// Card background for a row; `state` washes the whole card.
    fn card(&self, r: [f32; 4], corner: f32, state: Interaction) {
        let fill = match state {
            Interaction::Rest => self.pal.card,
            Interaction::Hover => self.pal.card_hover,
            Interaction::Pressed => self.pal.card_pressed,
        };
        self.c.round(r, corner, fill, 255, false, false);
        self.c
            .stroke(inflate(r, -0.5), corner - 0.5, self.pal.stroke, self.pal.stroke_alpha, 1.);
    }
    /// A toggle switch, or a placeholder overlay while it animates.
    fn switch(&mut self, id: u32, r: [f32; 4], value: bool, hover: bool) {
        if self.animating.contains(&id) {
            self.overlays.push(SwitchOverlay { id, rect: r, hover });
        } else {
            draw_switch(self.c, r, if value { 1. } else { 0. }, hover, self.pal);
        }
    }

    pub fn subtitle(&self, subtitle: &str) {
        let x0 = self.area.x0 + metrics::ROW_INSET;
        let x1 = self.area.x1 - metrics::ROW_INSET;
        self.c.text(subtitle, shift([x0, 48., x1, 70.]), text::SUBTITLE, false, self.pal.dim, 0);
    }
    /// Title and description at the top of a navigation page.
    pub fn page_title(&self, title: &str, description: &str) {
        let x0 = self.area.x0 + metrics::ROW_INSET;
        let x1 = self.area.x1 - metrics::ROW_INSET;
        self.c.text_weighted(
            title,
            shift([x0, 52., x1, 86.]),
            text::PAGE_TITLE,
            text::SEMIBOLD,
            self.pal.ink,
            0,
        );
        self.c.text(description, shift([x0, 86., x1, 106.]), text::SUBTITLE, false, self.pal.dim, 0);
    }

    pub fn row(&mut self, row: &Row, bounds: [f32; 4]) {
        let r = shift(bounds);
        match row {
            Row::Section(label) => self.c.text_weighted(
                label,
                [r[0] + 2., r[1] + 10., r[2], r[1] + 34.],
                text::GROUP,
                text::SEMIBOLD,
                self.pal.ink,
                0,
            ),
            Row::Widget {
                id,
                settings_id,
                pin_id,
                label,
                hint,
                value,
                pinned,
            } => self.widget_card(r, *id, *settings_id, *pin_id, label, hint, *value, *pinned),
            Row::Toggle {
                id,
                label,
                hint,
                value,
            } => self.toggle(r, *id, label, hint, *value),
            Row::Slider {
                id,
                label,
                value,
                min,
                max,
                suffix,
            } => self.slider(r, *id, label, *value, *min, *max, suffix),
            Row::Choices {
                id,
                label,
                selected,
                options,
            } => self.choices(r, *id, label, selected, options),
            Row::Button { id, label, color } => self.button(r, *id, label, *color),
            Row::Note(note) => self.c.text_wrap(
                note,
                [r[0] + 4., r[1] + 4., r[2] - 4., r[3]],
                text::NOTE,
                text::REGULAR,
                self.pal.dim,
            ),
            Row::HighlightNote { text: note, color } => self.info(r, note, *color),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn widget_card(
        &mut self,
        r: [f32; 4],
        id: u32,
        settings_id: u32,
        pin_id: u32,
        label: &str,
        hint: &str,
        value: bool,
        pinned: bool,
    ) {
        let c = self.c;
        let pal = self.pal;
        let [x0, y, x1, _] = r;
        self.card(r, radius::WIDGET_CARD, Interaction::Rest);
        let tile = [x0 + 14., y + 14., x0 + 70., y + 58.];
        // SAFETY: `dc` is the live content-cache DC for the duration of the paint.
        let mini = unsafe { Canvas::new(self.dc, self.dpi) };
        mini.transform_about([tile[0], tile[1]], 0.5, 0.);
        super::preview::widget_preview(
            &mini,
            [tile[0], tile[1], tile[0] + 112., tile[1] + 88.],
            label,
            self.dpi * 0.5,
            0xffffff,
        );
        drop(mini);
        let sw = [x1 - 16. - metrics::TOGGLE_WIDTH, y + 16., x1 - 16., y + 16. + metrics::TOGGLE_HEIGHT];
        c.text_weighted(label, [x0 + 82., y + 13., sw[0] - 8., y + 35.], text::LABEL, text::SEMIBOLD, pal.ink, 0);
        c.text(hint, [x0 + 82., y + 36., x1 - 16., y + 56.], text::HINT, false, pal.dim, 0);
        let toggle = Target::Toggle(id);
        let hovered = self.state(toggle) != Interaction::Rest;
        self.switch(id, sw, value, hovered);
        self.hit(inflate(sw, 8.), toggle);

        if settings_id != 0 {
            let caption = tr("Settings", "Cài đặt");
            let width = (layout::text_width(caption, text::CONTROL) + 28.).max(72.);
            let b = [x0 + 14., y + 72., x0 + 14. + width, y + 100.];
            let target = Target::Button(settings_id);
            let fill = match self.state(target) {
                Interaction::Rest => pal.control,
                Interaction::Hover => pal.control_hover,
                Interaction::Pressed => pal.card_pressed,
            };
            c.round(b, radius::CONTROL, fill, 255, false, false);
            c.stroke(inflate(b, -0.5), radius::CONTROL - 0.5, pal.stroke, pal.stroke_alpha, 1.);
            c.text(caption, b, text::CONTROL, false, pal.ink, 1);
            self.hit(b, target);
        }
        if pin_id != 0 {
            let b = [x1 - 44., y + 71., x1 - 14., y + 101.];
            let target = Target::Toggle(pin_id);
            let wash = match (self.state(target), pinned) {
                (Interaction::Pressed, _) => alpha::PRESSED,
                (Interaction::Hover, _) => alpha::HOVER + 6,
                (Interaction::Rest, true) => alpha::PINNED,
                (Interaction::Rest, false) => 0,
            };
            if wash > 0 {
                c.round(b, radius::CONTROL, pal.ink, wash, false, false);
            }
            with_header_icon(
                if pinned { 3 } else { 2 },
                self.dpi,
                if pinned { pal.accent } else { pal.dim },
                |icon| c.image(icon, [b[0] + 7., b[1] + 7., b[2] - 7., b[3] - 7.]),
            );
            self.hit(b, target);
        }
    }

    fn toggle(&mut self, r: [f32; 4], id: u32, label: &str, hint: &str, value: bool) {
        let target = Target::Toggle(id);
        let state = self.state(target);
        self.card(r, radius::CARD, state);
        let pal = self.pal;
        let cy = (r[1] + r[3]) * 0.5;
        let sw = [
            r[2] - metrics::CARD_PAD - metrics::TOGGLE_WIDTH,
            cy - metrics::TOGGLE_HEIGHT * 0.5,
            r[2] - metrics::CARD_PAD,
            cy + metrics::TOGGLE_HEIGHT * 0.5,
        ];
        let status = if value { tr("On", "Bật") } else { tr("Off", "Tắt") };
        self.c.text(status, [sw[0] - 60., cy - 11., sw[0] - 10., cy + 11.], text::VALUE, false, pal.dim, 2);
        let text_right = sw[0] - 70.;
        let x = r[0] + metrics::CARD_PAD;
        if hint.is_empty() {
            self.c.text(label, [x, cy - 11., text_right, cy + 11.], text::LABEL, false, pal.ink, 0);
        } else {
            self.c.text(label, [x, r[1] + 11., text_right, r[1] + 32.], text::LABEL, false, pal.ink, 0);
            self.c.text(hint, [x, r[1] + 33., text_right, r[1] + 52.], text::HINT, false, pal.dim, 0);
        }
        self.switch(id, sw, value, state != Interaction::Rest);
        self.hit(r, target);
    }

    #[allow(clippy::too_many_arguments)]
    fn slider(&mut self, r: [f32; 4], id: u32, label: &str, value: f32, min: f32, max: f32, suffix: &str) {
        let target = Target::Slider(id);
        let state = self.state(target);
        self.card(r, radius::CARD, Interaction::Rest);
        let (c, pal) = (self.c, self.pal);
        let cy = (r[1] + r[3]) * 0.5;
        let value_right = r[2] - metrics::CARD_PAD;
        let value_left = value_right - metrics::SLIDER_VALUE_WIDTH;
        let rail_right = value_left - 12.;
        let rail_width = metrics::SLIDER_MAX_WIDTH.min((r[2] - r[0]) * 0.45);
        let rail_left = rail_right - rail_width;
        c.text(label, [r[0] + metrics::CARD_PAD, cy - 11., rail_left - 16., cy + 11.], text::LABEL, false, pal.ink, 0);
        c.text(&format!("{}{suffix}", value.round()), [value_left, cy - 11., value_right, cy + 11.], text::VALUE, false, pal.ink, 2);
        let ratio = if max > min {
            ((value - min) / (max - min)).clamp(0., 1.)
        } else {
            0.
        };
        let fx = rail_left + rail_width * ratio;
        c.round([rail_left, cy - 2., rail_right, cy + 2.], 2., pal.strong, alpha::RAIL, false, false);
        if fx > rail_left + 0.5 {
            c.round([rail_left, cy - 2., fx, cy + 2.], 2., pal.accent, 255, false, false);
        }
        let thumb = [fx - 10., cy - 10., fx + 10., cy + 10.];
        c.round(thumb, 10., pal.control, 255, false, false);
        c.stroke(inflate(thumb, -0.5), 9.5, pal.stroke, pal.stroke_alpha.saturating_mul(2), 1.);
        let inner = match state {
            Interaction::Rest => 6.,
            Interaction::Hover => 7.,
            Interaction::Pressed => 5.,
        };
        c.round([fx - inner, cy - inner, fx + inner, cy + inner], inner, pal.accent, 255, false, false);
        self.hit(
            [rail_left - SLIDER_HIT_PAD, cy - 14., rail_right + SLIDER_HIT_PAD, cy + 14.],
            target,
        );
    }

    fn choices(&mut self, r: [f32; 4], id: u32, label: &str, selected: &str, options: &[Choice]) {
        self.card(r, radius::CARD, Interaction::Rest);
        let (c, pal) = (self.c, self.pal);
        let style = layout::choice_style(label, options, r[2] - r[0]);
        let x = r[0] + metrics::CARD_PAD;
        if style == ChoiceStyle::Segmented {
            let cy = (r[1] + r[3]) * 0.5;
            let widths = layout::segment_widths(options);
            let total = widths.iter().sum::<f32>() + 6.;
            let half = metrics::SEGMENT_HEIGHT * 0.5;
            let well = [r[2] - metrics::CARD_PAD - total, cy - half, r[2] - metrics::CARD_PAD, cy + half];
            c.text(label, [x, cy - 11., well[0] - 12., cy + 11.], text::LABEL, false, pal.ink, 0);
            c.round(well, radius::SEGMENTS, pal.well, 255, false, false);
            c.stroke(inflate(well, -0.5), radius::SEGMENTS - 0.5, pal.stroke, pal.stroke_alpha, 1.);
            let mut sx = well[0] + 3.;
            for (i, (option, width)) in options.iter().zip(widths).enumerate() {
                let seg = [sx, cy - 13., sx + width, cy + 13.];
                let target = Target::Choice(id, i);
                if option.key == selected {
                    c.round(seg, radius::CONTROL, pal.accent, 255, false, false);
                    c.text_weighted(&option.label, seg, text::CONTROL, text::SEMIBOLD, pal.on_accent, 1);
                } else {
                    match self.state(target) {
                        Interaction::Rest => {}
                        Interaction::Hover => c.round(seg, radius::CONTROL, pal.ink, alpha::HOVER, false, false),
                        Interaction::Pressed => c.round(seg, radius::CONTROL, pal.ink, alpha::PRESSED, false, false),
                    }
                    c.text(&option.label, seg, text::CONTROL, false, pal.ink, 1);
                }
                self.hit(seg, target);
                sx += width;
            }
            return;
        }
        c.text(label, [x, r[1] + 12., r[2] - metrics::CARD_PAD, r[1] + 32.], text::LABEL, false, pal.ink, 0);
        let cols = layout::choice_columns(self.area.width());
        let (cell_h, gap) = layout::grid_cell(style);
        let inner = r[2] - r[0] - metrics::CARD_PAD * 2.;
        let cell_w = (inner - gap * (cols - 1) as f32) / cols as f32;
        for (i, option) in options.iter().enumerate() {
            let cx = x + (i % cols) as f32 * (cell_w + gap);
            let cy = r[1] + layout::GRID_TOP + (i / cols) as f32 * (cell_h + gap);
            let cell = [cx, cy, cx + cell_w, cy + cell_h];
            let target = Target::Choice(id, i);
            let state = self.state(target);
            let is_selected = option.key == selected;
            match style {
                ChoiceStyle::Templates => self.template(cell, option, is_selected, state),
                ChoiceStyle::Swatches => self.swatch(cell, option, selected, state),
                _ => self.chip(cell, &option.label, is_selected, state),
            }
            self.hit(cell, target);
        }
    }

    fn chip(&self, r: [f32; 4], label: &str, selected: bool, state: Interaction) {
        let (c, pal) = (self.c, self.pal);
        if selected {
            c.round(r, radius::CONTROL, pal.accent, 255, false, false);
            c.text_weighted(label, r, text::CONTROL, text::SEMIBOLD, pal.on_accent, 1);
            return;
        }
        let fill = match state {
            Interaction::Rest => pal.control,
            Interaction::Hover => pal.control_hover,
            Interaction::Pressed => pal.card_pressed,
        };
        c.round(r, radius::CONTROL, fill, 255, false, false);
        c.stroke(inflate(r, -0.5), radius::CONTROL - 0.5, pal.stroke, pal.stroke_alpha, 1.);
        c.text(label, r, text::CONTROL, false, pal.ink, 1);
    }

    fn swatch(&self, r: [f32; 4], option: &Choice, selected: &str, state: Interaction) {
        let (c, pal) = (self.c, self.pal);
        let color = option.color.unwrap_or(pal.control);
        let ink = if crate::contrast::luminance(color) > 0.42 { 0x1b1b1b } else { 0xffffff };
        c.round(r, radius::CONTROL, color, 255, false, false);
        crate::surface::swatch(c, r, radius::CONTROL, &option.key, self.dpi);
        let chosen = option.key == selected
            || (option.key == "custom" && crate::surface::custom_color(selected).is_some());
        if chosen {
            c.stroke(inflate(r, 2.5), radius::CONTROL + 2.5, pal.accent, 255, 2.);
        } else if state != Interaction::Rest {
            c.stroke(inflate(r, 1.5), radius::CONTROL + 1.5, pal.ink, 90, 1.);
        }
        c.text(&option.label, r, text::CONTROL, chosen, ink, 1);
    }

    fn template(&self, r: [f32; 4], option: &Choice, selected: bool, state: Interaction) {
        let (c, pal) = (self.c, self.pal);
        c.round(r, radius::CARD, pal.well, 255, false, false);
        if let Some(kind) = option.preview {
            crate::widget_templates::preview(c, [r[0] + 7., r[1] + 7., r[2] - 7., r[3] - 26.], kind, &option.key);
        }
        let caption = [r[0] + 6., r[3] - 24., r[2] - 6., r[3] - 4.];
        c.text_weighted(
            &option.label,
            caption,
            text::TILE,
            if selected { text::SEMIBOLD } else { text::REGULAR },
            pal.ink,
            1,
        );
        if selected {
            c.stroke(inflate(r, -1.), radius::CARD - 1., pal.accent, 255, 2.);
        } else if state != Interaction::Rest {
            c.stroke(inflate(r, -0.5), radius::CARD - 0.5, pal.strong, 160, 1.);
        } else {
            c.stroke(inflate(r, -0.5), radius::CARD - 0.5, pal.stroke, pal.stroke_alpha, 1.);
        }
    }

    fn button(&mut self, r: [f32; 4], id: u32, label: &str, color: Option<u32>) {
        let target = Target::Button(id);
        let state = self.state(target);
        let (c, pal) = (self.c, self.pal);
        if let Some(color) = color {
            let b = [r[0], r[1] + 4., r[2], r[3] - 4.];
            c.round(b, radius::CONTROL, color, 255, false, false);
            match state {
                Interaction::Rest => {}
                Interaction::Hover => c.round(b, radius::CONTROL, 0xffffff, 30, false, false),
                Interaction::Pressed => c.round(b, radius::CONTROL, 0x000000, 40, false, false),
            }
            let ink = if crate::contrast::luminance(color) > 0.35 { 0x1b1b1b } else { 0xffffff };
            c.text_weighted(label, b, text::LABEL, text::SEMIBOLD, ink, 1);
            self.hit(b, target);
            return;
        }
        self.card(r, radius::CARD, state);
        let cy = (r[1] + r[3]) * 0.5;
        c.text(label, [r[0] + metrics::CARD_PAD, cy - 11., r[2] - 44., cy + 11.], text::LABEL, false, pal.ink, 0);
        let gx = r[2] - metrics::CARD_PAD - 6.;
        c.line(&[(gx - 4., cy - 5.), (gx + 1., cy), (gx - 4., cy + 5.)], pal.dim, 230, 1.3);
        self.hit(r, target);
    }

    fn info(&self, r: [f32; 4], note: &str, color: u32) {
        let (c, pal) = (self.c, self.pal);
        c.round(r, radius::CARD, color, alpha::INFO_FILL, false, false);
        c.stroke(inflate(r, -0.5), radius::CARD - 0.5, color, alpha::INFO_STROKE, 1.);
        let dot = [r[0] + metrics::CARD_PAD, r[1] + 19., r[0] + metrics::CARD_PAD + 10., r[1] + 29.];
        c.round(dot, 5., color, 255, false, false);
        c.text_wrap(
            note,
            [r[0] + metrics::CARD_PAD + 20., r[1] + 14., r[2] - metrics::CARD_PAD, r[3] - 6.],
            text::HINT + 1.,
            text::REGULAR,
            pal.ink,
        );
    }
}

/// Fixed window chrome: surface, edge, title and close glyph.
pub(super) fn chrome(c: &Canvas, w: f32, h: f32, title: &str, pal: Palette) {
    c.round([0., 0., w, h], radius::WINDOW, pal.surface, 255, false, false);
    c.stroke([0.5, 0.5, w - 0.5, h - 0.5], radius::WINDOW - 0.5, pal.stroke, pal.stroke_alpha + 8, 1.);
    c.text_weighted(title, [20., 8., w - 60., 40.], text::TITLE, text::SEMIBOLD, pal.ink, 0);
    close_glyph(c, w, pal.dim);
}
pub(super) fn close_rect(w: f32) -> [f32; 4] {
    [w - 44., 8., w - 8., 40.]
}
fn close_glyph(c: &Canvas, w: f32, color: u32) {
    let (cx, cy) = (w - 26., 24.);
    c.line(&[(cx - 5., cy - 5.), (cx + 5., cy + 5.)], color, 230, 1.2);
    c.line(&[(cx + 5., cy - 5.), (cx - 5., cy + 5.)], color, 230, 1.2);
}
/// Hover / press wash of the close button, drawn on the frame.
pub(super) fn close_highlight(c: &Canvas, w: f32, pal: Palette, pressed: bool) {
    c.round(
        close_rect(w),
        radius::CONTROL,
        pal.ink,
        if pressed { alpha::PRESSED } else { alpha::HOVER },
        false,
        false,
    );
    close_glyph(c, w, pal.ink);
}
/// Title-bar regions that close the window.
pub(super) fn chrome_hits(w: f32) -> [Hit; 1] {
    [Hit {
        rect: close_rect(w),
        target: Target::Close,
    }]
}
