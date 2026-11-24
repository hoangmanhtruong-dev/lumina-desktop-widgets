//! Templates with their own composition instead of the month grid:
//! Poster (one big date), Timeline (the week as a list), Year (twelve
//! mini months) and Ring (the month's days around a dial). They use the
//! plain glass surface; below the tiny breakpoint they fall back to the
//! shared compact grid.
use super::{
    layout::Rect,
    model::{Date, MONTHS},
    Action, State,
};
use crate::render::Canvas;
use windows_sys::Win32::Graphics::Gdi::HDC;

pub const DESIGNS: [&str; 4] = ["poster", "timeline", "year", "ring"];

pub fn is_design(theme: &str) -> bool {
    DESIGNS.contains(&theme)
}

fn weekday_short(i: usize) -> &'static str {
    let en = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let vi = ["CN", "T2", "T3", "T4", "T5", "T6", "T7"];
    crate::locale::tr(en[i], vi[i])
}
fn weekday_long(i: usize) -> &'static str {
    let en = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    let vi = ["Chủ Nhật", "Thứ Hai", "Thứ Ba", "Thứ Tư", "Thứ Năm", "Thứ Sáu", "Thứ Bảy"];
    crate::locale::tr(en[i], vi[i])
}
fn month_name(m: i32) -> &'static str {
    let vi = [
        "Tháng 1", "Tháng 2", "Tháng 3", "Tháng 4", "Tháng 5", "Tháng 6", "Tháng 7", "Tháng 8",
        "Tháng 9", "Tháng 10", "Tháng 11", "Tháng 12",
    ];
    crate::locale::tr(MONTHS[m as usize - 1], vi[m as usize - 1])
}
fn month_short(m: i32) -> String {
    let en = MONTHS[m as usize - 1];
    crate::locale::tr(&en[..3], &format!("Th{m}")).to_string()
}
fn day_of_year(d: Date) -> i32 {
    (1..d.month).map(|m| Date { month: m, day: 1, ..d }.days_in_month()).sum::<i32>() + d.day
}
fn days_in_year(year: i32) -> i32 {
    if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) {
        366
    } else {
        365
    }
}
/// Whole days from `a` to `b`.
fn days_between(a: Date, b: Date) -> i32 {
    let ordinal = |d: Date| {
        let y = d.year - 1;
        y * 365 + y / 4 - y / 100 + y / 400 + day_of_year(d)
    };
    ordinal(b) - ordinal(a)
}

/// Below this the designs give way to the shared compact month grid.
pub fn fits(w: f32, h: f32) -> bool {
    w >= 200. && h >= 190.
}
/// The design draws itself at this size (rather than the compact grid).
pub fn active(theme: &str, w: f32, h: f32) -> bool {
    is_design(theme) && fits(w, h)
}

/// Header row shared by every design: title on the left, ‹ › Today on the right.
pub struct Nav {
    pub title: Rect,
    pub previous: Rect,
    pub next: Rect,
    pub today: Rect,
    pub body: Rect,
}
impl Nav {
    pub fn new(w: f32, h: f32) -> Self {
        let top = crate::settings_ui::widget_content_top(w, h);
        let small = w < 300. || h < 260.;
        let (pad, bh, arrow, today_w) = if small { (14., 28., 28., 52.) } else { (18., 32., 32., 58.) };
        let y = [top, top + bh];
        let today = [w - pad - today_w, y[0], w - pad, y[1]];
        let next = [today[0] - 6. - arrow, y[0], today[0] - 6., y[1]];
        let previous = [next[0] - 4. - arrow, y[0], next[0] - 4., y[1]];
        Nav {
            title: [pad + 2., y[0], previous[0] - 6., y[1]],
            previous,
            next,
            today,
            body: [pad, y[1] + if small { 8. } else { 10. }, w - pad, h - pad],
        }
    }
}

/// Clickable targets of a design, besides the window header.
pub fn targets(theme: &str, w: f32, h: f32, cursor: Date, selected: Date, monday: bool) -> Vec<(Rect, Action)> {
    let nav = Nav::new(w, h);
    let mut t = vec![
        (nav.previous, Action::Previous),
        (nav.next, Action::Next),
        (nav.today, Action::Today),
    ];
    match theme {
        "poster" => {
            let g = poster(nav.body);
            for (i, d) in selected.week(monday).into_iter().enumerate() {
                t.push((g.week[i], Action::Pick(d)));
            }
        }
        "timeline" => {
            let week = selected.week(monday);
            for (i, r) in timeline_rows(nav.body, selected_index(&week, selected)) {
                t.push((r, Action::Pick(week[i])));
            }
        }
        "year" => {
            for m in 1..=12 {
                t.push((year_cell(nav.body, m), Action::Month(m)));
            }
        }
        "ring" => {
            let dial = ring(nav.body, cursor.days_in_month());
            // Square hit boxes from the dot spacing: 0.35 keeps diagonal
            // neighbours (at 45°) apart.
            let spacing = std::f32::consts::TAU * dial.radius / dial.days as f32;
            for day in 1..=cursor.days_in_month() {
                let (c, _) = dial.dot(day);
                let r = (spacing * 0.35).min(12.);
                t.push(([c[0] - r, c[1] - r, c[0] + r, c[1] + r], Action::Pick(Date { day, ..cursor })));
            }
        }
        _ => {}
    }
    t
}
fn selected_index(week: &[Date; 7], selected: Date) -> usize {
    week.iter().position(|d| *d == selected).unwrap_or(0)
}

struct Poster {
    weekday: Rect,
    number: Rect,
    number_size: f32,
    number_align: i32,
    month: Rect,
    /// Day-of-year line and bar, when there is room.
    progress: Option<(Rect, Rect)>,
    week: [Rect; 7],
    chip_text: [f32; 2],
}
fn poster(b: Rect) -> Poster {
    let (w, h) = (b[2] - b[0], b[3] - b[1]);
    let compact = h < 230.;
    let chip_h = if compact { (h * 0.3).clamp(32., 42.) } else { (h * 0.2).clamp(44., 62.) };
    let week_top = b[3] - chip_h;
    let gap = if w < 260. { 3. } else { 6. };
    let chip_w = (w - gap * 6.) / 7.;
    let week = std::array::from_fn(|i| {
        let x = b[0] + i as f32 * (chip_w + gap);
        [x, week_top, x + chip_w, b[3]]
    });
    let chip_text = if chip_h < 44. { [9.5, 13.] } else { [11., 15.] };
    if compact {
        // Number on the left, weekday and month stacked beside it.
        let free = week_top - 8. - b[1];
        let number_size = (free * 0.9).clamp(22., 96.);
        let number = [b[0] - 2., b[1], b[0] + number_size * 1.5, b[1] + free];
        let mid = b[1] + free / 2.;
        let x = number[2] + 6.;
        return Poster {
            weekday: [x, mid - 21., b[2], mid - 1.],
            number,
            number_size,
            number_align: 0,
            month: [x, mid, b[2], mid + 18.],
            progress: None,
            week,
            chip_text,
        };
    }
    let free = week_top - 14. - b[1];
    let number_size = (free * 0.58).min(w * 0.5).clamp(40., 150.);
    let number_h = number_size * 1.15;
    let y = b[1] + 4.;
    let number = [b[0] - 2., y + 22., b[2], y + 22. + number_h];
    let month = [b[0] + 2., number[3] - 4., b[2], number[3] + 20.];
    let label = [b[0] + 2., week_top - 34., b[2], week_top - 18.];
    let bar = [b[0] + 2., week_top - 14., b[2] - 2., week_top - 10.];
    Poster {
        weekday: [b[0] + 2., y, b[2], y + 24.],
        number,
        number_size,
        number_align: 0,
        month,
        progress: (label[1] > month[3] + 2.).then_some((label, bar)),
        week,
        chip_text,
    }
}
/// Visible Timeline rows: all seven when they fit, otherwise a window of
/// days around the selected one. Returns (index in the week, row).
fn timeline_rows(b: Rect, selected: usize) -> Vec<(usize, Rect)> {
    let gap = 4.;
    let min_row = 26.;
    let n = (((b[3] - b[1]) + gap) / (min_row + gap)).floor().clamp(1., 7.) as usize;
    let start = selected.saturating_sub(n / 2).min(7 - n);
    let h = ((b[3] - b[1]) - gap * (n - 1) as f32) / n as f32;
    (0..n)
        .map(|k| {
            let y = b[1] + k as f32 * (h + gap);
            (start + k, [b[0], y, b[2], y + h])
        })
        .collect()
}
fn year_columns(b: Rect) -> usize {
    let (w, h) = (b[2] - b[0], b[3] - b[1]);
    if w >= h * 2.4 {
        6
    } else if w >= h * 1.25 {
        4
    } else if w * 1.6 < h {
        2
    } else {
        3
    }
}
fn year_footer(b: Rect) -> f32 {
    if b[3] - b[1] >= 160. { 22. } else { 0. }
}
fn year_cell(b: Rect, m: i32) -> Rect {
    let cols = year_columns(b);
    let rows = 12 / cols;
    let footer = year_footer(b);
    let gap = if b[3] - b[1] < 160. { 5. } else { 8. };
    let cw = ((b[2] - b[0]) - gap * (cols - 1) as f32) / cols as f32;
    let ch = ((b[3] - b[1] - footer) - gap * (rows - 1) as f32) / rows as f32;
    let i = (m - 1) as usize;
    let (c, r) = (i % cols, i / cols);
    let x = b[0] + c as f32 * (cw + gap);
    let y = b[1] + r as f32 * (ch + gap);
    [x, y, x + cw, y + ch]
}
struct Dial {
    center: [f32; 2],
    radius: f32,
    dot: f32,
    days: i32,
}
impl Dial {
    fn dot(&self, day: i32) -> ([f32; 2], f32) {
        let a = -std::f32::consts::FRAC_PI_2 + (day - 1) as f32 * std::f32::consts::TAU / self.days as f32;
        ([self.center[0] + self.radius * a.cos(), self.center[1] + self.radius * a.sin()], self.dot)
    }
}
fn ring(b: Rect, days: i32) -> Dial {
    let size = (b[2] - b[0]).min(b[3] - b[1]);
    let center = [(b[0] + b[2]) / 2., (b[1] + b[3]) / 2.];
    // Dots as large as the circumference allows, leaving a small gap.
    let outer = size / 2.;
    let dot = (std::f32::consts::PI * outer / days as f32 * 0.5).clamp(2.5, 16.);
    Dial { center, radius: outer - dot - 2., dot, days }
}

impl State {
    pub(super) unsafe fn paint_design(&mut self, dc: HDC, w: f32, h: f32, ink: u32, accent: u32) {
        let c = Canvas::new(dc, self.dpi);
        let nav = Nav::new(w, h);
        let theme = self.config.theme.clone();
        let monday = self.config.week_starts_on == 1;
        let (today, selected, cursor) = (self.today, self.selected, self.cursor);
        // Short forms when the title has little room.
        let narrow = nav.title[2] - nav.title[0] < 150.;
        let title = match theme.as_str() {
            "timeline" if narrow => {
                let week = selected.week(monday);
                format!("{}–{}", week[0].day, week[6].day)
            }
            "poster" | "ring" if narrow => {
                let d = if theme == "poster" { selected } else { cursor };
                format!("{} {:02}", month_short(d.month), d.year % 100)
            }
            "timeline" => {
                let week = selected.week(monday);
                let (a, b) = (week[0], week[6]);
                if a.month == b.month {
                    format!("{} – {} {}", a.day, b.day, month_name(a.month))
                } else {
                    format!("{} {} – {} {}", a.day, month_short(a.month), b.day, month_short(b.month))
                }
            }
            "year" => cursor.year.to_string(),
            "poster" => format!("{} {}", month_name(selected.month), selected.year),
            _ => format!("{} {}", month_name(cursor.month), cursor.year),
        };
        c.text_weighted(&title, nav.title, if nav.title[2] - nav.title[0] < 70. { 12.5 } else { 15. }, 650, ink, 0);
        self.paint_nav(&c, &nav, ink);
        match theme.as_str() {
            "poster" => self.paint_poster(&c, nav.body, ink, accent, monday),
            "timeline" => self.paint_timeline(&c, nav.body, ink, accent, monday),
            "year" => self.paint_year(&c, nav.body, ink, accent, monday),
            _ => self.paint_ring(&c, nav.body, ink, accent),
        }
        let _ = (today, cursor);
    }
    /// Hover/press wash shared by every target.
    fn wash(&self, c: &Canvas, r: Rect, radius: f32, action: Action, ink: u32) {
        let alpha = if self.pressed == Some(action) {
            46.
        } else if self.hover == Some(action) {
            26. * self.hover_alpha
        } else {
            0.
        };
        if alpha > 0.5 {
            c.round(r, radius, ink, alpha as u8, false, false);
        }
    }
    fn paint_nav(&self, c: &Canvas, nav: &Nav, ink: u32) {
        for (r, action, left) in [(nav.previous, Action::Previous, true), (nav.next, Action::Next, false)] {
            self.wash(c, r, 9., action, ink);
            let (cx, cy) = ((r[0] + r[2]) / 2., (r[1] + r[3]) / 2.);
            let d = if left { 3. } else { -3. };
            c.line(&[(cx + d, cy - 6.), (cx - d, cy), (cx + d, cy + 6.)], ink, 230, 2.);
        }
        c.round(nav.today, 11., ink, 30, true, false);
        self.wash(c, nav.today, 11., Action::Today, ink);
        c.text_weighted(crate::locale::tr("Today", "Hôm nay"), nav.today, 12., 600, ink, 1);
    }
    fn paint_poster(&self, c: &Canvas, b: Rect, ink: u32, accent: u32, monday: bool) {
        let g = poster(b);
        let d = self.selected;
        let small = g.progress.is_none();
        c.text_weighted(weekday_long(d.weekday()), g.weekday, if small { 14. } else { 16. }, 650, accent, 0);
        c.text_weighted(&d.day.to_string(), g.number, g.number_size, 300, ink, g.number_align);
        let month = if g.month[2] - g.month[0] < 80. {
            month_short(d.month)
        } else if g.month[2] - g.month[0] < 120. {
            format!("{} {}", month_short(d.month), d.year)
        } else {
            format!("{} {}", month_name(d.month), d.year)
        };
        c.text_alpha(&month, g.month, if small { 13. } else { 15. }, false, ink, 0, 215);
        let (n, total) = (day_of_year(d), days_in_year(d.year));
        let away = days_between(self.today, d);
        let relative = match away {
            0 => crate::locale::tr("Today", "Hôm nay").to_string(),
            1 => crate::locale::tr("Tomorrow", "Ngày mai").to_string(),
            -1 => crate::locale::tr("Yesterday", "Hôm qua").to_string(),
            n if n > 0 => format!("{} {}", n, crate::locale::tr("days from today", "ngày nữa")),
            n => format!("{} {}", -n, crate::locale::tr("days ago", "ngày trước")),
        };
        let label = format!(
            "{} · {} {n}/{total}",
            relative,
            crate::locale::tr("day", "ngày"),
        );
        if let Some((line, bar)) = g.progress {
            c.text_alpha(&label, line, 12., false, ink, 0, 190);
            c.round(bar, 2., ink, 38, false, false);
            let done = n as f32 / total as f32;
            c.round([bar[0], bar[1], bar[0] + (bar[2] - bar[0]) * done, bar[3]], 2., accent, 235, false, false);
        }
        for (i, day) in d.week(monday).into_iter().enumerate() {
            let r = g.week[i];
            let radius = ((r[2] - r[0]) / 2.).min(14.);
            let chosen = day == d;
            if chosen {
                c.round(r, radius, accent, 235, false, false);
            } else {
                c.round(r, radius, ink, 18, false, false);
            }
            self.wash(c, r, radius, Action::Pick(day), ink);
            if day == self.today && !chosen {
                c.round(r, radius, accent, 255, true, false);
            }
            let fg = if chosen { on_accent(accent) } else { ink };
            let mid = (r[1] + r[3]) / 2.;
            c.text_alpha(weekday_short(day.weekday()), [r[0], r[1] + 2., r[2], mid + 1.], g.chip_text[0], false, fg, 1, 200);
            c.text_weighted(&day.day.to_string(), [r[0], mid - 2., r[2], r[3] - 2.], g.chip_text[1], 650, fg, 1);
        }
    }
    fn paint_timeline(&self, c: &Canvas, b: Rect, ink: u32, accent: u32, monday: bool) {
        let week = self.selected.week(monday);
        for (i, r) in timeline_rows(b, selected_index(&week, self.selected)) {
            let day = week[i];
            let chosen = day == self.selected;
            let is_today = day == self.today;
            let radius = ((r[3] - r[1]) / 2.).min(14.);
            if chosen {
                c.round(r, radius, accent, 70, false, false);
            } else {
                c.round(r, radius, ink, 12, false, false);
            }
            self.wash(c, r, radius, Action::Pick(day), ink);
            // Accent rail marks today.
            if is_today {
                c.round([r[0] + 6., r[1] + 7., r[0] + 10., r[3] - 7.], 2., accent, 255, false, false);
            }
            let tall = r[3] - r[1] >= 40.;
            let num_w = if tall { 46. } else { 34. };
            let x = r[0] + 18.;
            c.text_weighted(&day.day.to_string(), [x, r[1], x + num_w, r[3]], if tall { 22. } else { 16. }, 650, ink, 0);
            let tx = x + num_w + 4.;
            let slim = r[2] - r[0] < 260.;
            let tag_w = if slim { 70. } else { 90. };
            let name = if slim { weekday_short(day.weekday()) } else { weekday_long(day.weekday()) };
            if tall {
                let mid = (r[1] + r[3]) / 2.;
                c.text_weighted(name, [tx, r[1] + 4., r[2] - tag_w, mid + 2.], 13., 600, ink, 0);
                c.text_alpha(&format!("{} {}", month_name(day.month), day.year), [tx, mid - 1., r[2] - tag_w, r[3] - 4.], 11., false, ink, 0, 170);
            } else {
                c.text_weighted(name, [tx, r[1], r[2] - tag_w, r[3]], 13., 600, ink, 0);
            }
            let away = days_between(self.today, day);
            let tag = match away {
                0 => crate::locale::tr("Today", "Hôm nay").to_string(),
                1 => crate::locale::tr("Tomorrow", "Ngày mai").to_string(),
                -1 => crate::locale::tr("Yesterday", "Hôm qua").to_string(),
                n if n > 0 => format!("+{n}"),
                n => format!("{n}"),
            };
            let tag_r = [r[2] - tag_w - 2., r[1], r[2] - 12., r[3]];
            if away == 0 {
                let ph = ((r[3] - r[1]) / 2. - 3.).min(11.);
                let pill = [r[2] - tag_w + 6., (r[1] + r[3]) / 2. - ph, r[2] - 10., (r[1] + r[3]) / 2. + ph];
                c.round(pill, 11., accent, 235, false, false);
                c.text_weighted(&tag, pill, 11., 650, on_accent(accent), 1);
            } else {
                c.text_alpha(&tag, tag_r, 12., false, ink, 2, if away < 0 { 120 } else { 190 });
            }
        }
    }
    fn paint_year(&self, c: &Canvas, b: Rect, ink: u32, accent: u32, monday: bool) {
        let year = self.cursor.year;
        for m in 1..=12 {
            let r = year_cell(b, m);
            let current = year == self.today.year && m == self.today.month;
            let chosen = m == self.cursor.month;
            c.round(r, 12., ink, if chosen { 30 } else { 12 }, false, false);
            if current {
                c.round(r, 12., accent, 200, true, false);
            }
            self.wash(c, r, 12., Action::Month(m), ink);
            if r[3] - r[1] < 46. {
                // Too small for day dots: the month name, passed months dimmed.
                let past = year < self.today.year || year == self.today.year && m < self.today.month;
                if current {
                    c.round(r, 10., accent, 235, false, false);
                }
                let fg = if current { on_accent(accent) } else { ink };
                c.text_alpha(&month_short(m), r, 11.5, current || chosen, fg, 1, if past && !current { 155 } else { 245 });
                continue;
            }
            let label = [r[0] + 8., r[1] + 3., r[2] - 6., r[1] + 20.];
            c.text_weighted(&month_short(m), label, 11., 650, if current { accent } else { ink }, 0);
            // 7 × 6 day dots; passed days fade, today in accent.
            let first = Date { year, month: m, day: 1 };
            let grid = [r[0] + 8., r[1] + 22., r[2] - 8., r[3] - 6.];
            let step_x = (grid[2] - grid[0]) / 7.;
            let step_y = ((grid[3] - grid[1]) / 6.).min(step_x);
            let dot = (step_x.min(step_y) * 0.32).clamp(1., 3.2);
            let offset = (first.weekday() + if monday { 6 } else { 0 }) % 7;
            for day in 1..=first.days_in_month() {
                let slot = offset + day as usize - 1;
                let cx = grid[0] + (slot % 7) as f32 * step_x + step_x / 2.;
                let cy = grid[1] + (slot / 7) as f32 * step_y + step_y / 2.;
                let date = Date { day, ..first };
                let past = days_between(date, self.today) > 0;
                let (color, alpha, size) = if date == self.today {
                    (accent, 255, dot * 1.6)
                } else {
                    (ink, if past { 70 } else { 190 }, dot)
                };
                c.round([cx - size, cy - size, cx + size, cy + size], size, color, alpha, false, false);
            }
        }
        // Year progress footer.
        let f = [b[0], b[3] - 16., b[2], b[3]];
        if year == self.today.year && year_footer(b) > 0. {
            let (n, total) = (day_of_year(self.today), days_in_year(year));
            let left = total - n;
            c.text_alpha(
                &format!("{}% · {} {}", n * 100 / total, left, crate::locale::tr("days left this year", "ngày còn lại trong năm")),
                f,
                11.,
                false,
                ink,
                0,
                180,
            );
        }
    }
    fn paint_ring(&self, c: &Canvas, b: Rect, ink: u32, accent: u32) {
        let month = self.cursor;
        let dial = ring(b, month.days_in_month());
        let r = dial.radius;
        // Faint track behind the dots.
        let track: Vec<(f32, f32)> = (0..=96)
            .map(|i| {
                let a = i as f32 / 96. * std::f32::consts::TAU;
                (dial.center[0] + r * a.cos(), dial.center[1] + r * a.sin())
            })
            .collect();
        c.line(&track, ink, 40, 2.);
        for day in 1..=month.days_in_month() {
            let date = Date { day, ..month };
            let (p, s) = dial.dot(day);
            let rect = [p[0] - s, p[1] - s, p[0] + s, p[1] + s];
            let chosen = date == self.selected;
            let is_today = date == self.today;
            let past = days_between(date, self.today) > 0;
            let weekend = matches!(date.weekday(), 0 | 6);
            if is_today {
                c.round(rect, s, accent, 255, false, false);
            } else if past {
                c.round(rect, s, ink, 70, false, false);
            } else {
                c.round(rect, s, ink, if weekend { 44 } else { 30 }, false, false);
                c.round(rect, s, ink, 120, true, false);
            }
            if chosen && !is_today {
                c.round([rect[0] - 2., rect[1] - 2., rect[2] + 2., rect[3] + 2.], s + 2., accent, 255, true, false);
            }
            self.wash(c, rect, s, Action::Pick(date), ink);
            if s >= 7. {
                let fg = if is_today { on_accent(accent) } else { ink };
                c.text_alpha(&day.to_string(), rect, (s * 1.05).min(12.), is_today, fg, 1, if past && !is_today { 170 } else { 245 });
            }
        }
        // Centre: the selected day.
        let d = self.selected;
        let inner = r - dial.dot - 6.;
        if inner > 30. {
            let cx = dial.center[0];
            let cy = dial.center[1];
            let size = (inner * 0.62).clamp(24., 96.);
            c.text_weighted(weekday_long(d.weekday()), [cx - inner, cy - size * 0.55 - 22., cx + inner, cy - size * 0.55], 13., 650, accent, 1);
            c.text_weighted(&d.day.to_string(), [cx - inner, cy - size * 0.6, cx + inner, cy + size * 0.6], size, 300, ink, 1);
            let left = d.days_in_month() - d.day;
            let sub = if d.year == self.today.year && d.month == self.today.month {
                format!("{} {}", left, crate::locale::tr("days left", "ngày còn lại"))
            } else {
                format!("{} {}", month_name(d.month), d.year)
            };
            c.text_alpha(&sub, [cx - inner, cy + size * 0.55, cx + inner, cy + size * 0.55 + 20.], 11., false, ink, 1, 190);
        }
    }
}
/// Readable text colour on an accent fill.
fn on_accent(accent: u32) -> u32 {
    if crate::contrast::luminance(accent) > 0.55 {
        0x1c1814
    } else {
        0xffffff
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn inside(r: Rect, outer: Rect) -> bool {
        r[0] >= outer[0] - 0.01 && r[1] >= outer[1] - 0.01 && r[2] <= outer[2] + 0.01 && r[3] <= outer[3] + 0.01
    }
    fn overlap(a: Rect, b: Rect) -> bool {
        a[0] < b[2] - 0.01 && b[0] < a[2] - 0.01 && a[1] < b[3] - 0.01 && b[1] < a[3] - 0.01
    }
    #[test]
    fn design_targets_stay_inside_the_widget_and_never_overlap() {
        let cursor = Date { year: 2026, month: 11, day: 1 };
        let selected = Date { year: 2026, month: 11, day: 24 };
        for theme in DESIGNS {
            for (w, h) in [(200., 190.), (280., 200.), (240., 280.), (345., 446.), (420., 460.), (640., 420.), (300., 640.), (520., 200.)] {
                let t = targets(theme, w, h, cursor, selected, true);
                assert!(t.len() > 3, "{theme}");
                for (i, (a, _)) in t.iter().enumerate() {
                    assert!(inside(*a, [12., 12., w - 12., h - 12.]), "{theme} {w}x{h}: {a:?}");
                    assert!(a[2] - a[0] >= 8. && a[3] - a[1] >= 8., "{theme} {w}x{h}: target too small {a:?}");
                    for (b, _) in &t[i + 1..] {
                        assert!(!overlap(*a, *b), "{theme} {w}x{h}: {a:?} overlaps {b:?}");
                    }
                }
            }
        }
    }
    #[test]
    fn date_math_for_designs() {
        let d = Date { year: 2026, month: 11, day: 24 };
        assert_eq!(day_of_year(d), 328);
        assert_eq!(days_in_year(2028), 366);
        assert_eq!(days_between(d, Date { year: 2026, month: 12, day: 1 }), 7);
        assert_eq!(days_between(Date { year: 2025, month: 12, day: 31 }, Date { year: 2026, month: 1, day: 1 }), 1);
        let dial = ring([0., 0., 300., 300.], 30);
        let (first, _) = dial.dot(1);
        assert!((first[0] - 150.).abs() < 0.01 && first[1] < 150., "day 1 at the top");
    }
}
