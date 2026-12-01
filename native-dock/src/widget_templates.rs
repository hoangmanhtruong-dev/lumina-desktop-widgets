use crate::render::Canvas;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Preview {
    Clock,
    Timer,
    Weather,
    Monitor,
    Power,
    Calendar,
    Notes,
    Music,
    Controls,
    Dock,
    Layout,
}

pub(crate) fn is_clock_face(key: &str) -> bool {
    matches!(key, "flip-light" | "dot-matrix" | "lcd" | "analog") || crate::store_pro::pro_face(key)
}

pub(crate) fn clock_face(
    c: &Canvas,
    [l, t, r, b]: [f32; 4],
    key: &str,
    hour: u16,
    minute: u16,
    second: Option<u16>,
) {
    let (x, y) = ((l + r) * 0.5, (t + b) * 0.5);
    let height = b - t;
    let width = r - l;
    if matches!(key, "analog" | "studio-analog") {
        let studio = key == "studio-analog";
        let rim = if studio { 0xd7ad71 } else { 0xe3e6ec };
        let radius = height.min(width) * 0.46;
        let dial = [x - radius, y - radius, x + radius, y + radius];
        c.round(dial, radius, if studio { 0x21180e } else { 0x22242a }, 255, false, false);
        c.round(dial, radius, rim, 215, true, false);
        for i in 0..12 {
            let a = i as f32 * std::f32::consts::TAU / 12.;
            let (dx, dy) = (a.sin() * radius, -a.cos() * radius);
            c.line(&[(x + dx * 0.83, y + dy * 0.83), (x + dx * 0.94, y + dy * 0.94)], rim, 220, 1.);
        }
        if studio {
            c.round([x - radius * 0.7, y - radius * 0.7, x + radius * 0.7, y + radius * 0.7], radius * 0.7, rim, 65, true, false);
        }
        let hand = |turn: f32, reach: f32, color, weight| {
            let a = turn * std::f32::consts::TAU;
            c.line(&[(x, y), (x + a.sin() * radius * reach, y - a.cos() * radius * reach)], color, 255, weight);
        };
        hand((hour as f32 + minute as f32 / 60.) / 12., 0.56, 0xffffff, 2.5);
        hand(minute as f32 / 60., 0.78, 0xffffff, 1.8);
        if let Some(second) = second {
            hand(second as f32 / 60., 0.89, 0xefab60, 1.);
        }
        return;
    }

    let mut digits = format!("{hour:02}:{minute:02}");
    if let Some(second) = second {
        digits.push_str(&format!(":{second:02}"));
    }
    if key == "minimal-digital" {
        let size = (width / (digits.len() as f32 * 0.62)).min(height * 0.63);
        c.round([l, t, r, b], (height * 0.1).min(18.), 0x122518, 255, false, false);
        c.text_monospace(&digits, [l, t, r, b], size, false, 0xafefbc, 1);
        return;
    }
    if matches!(key, "flip-light" | "ocean" | "neon-flip") {
        let groups = digits.split(':').count() as f32;
        let cell = (width / groups).min(height * 0.95);
        let dark = key != "flip-light";
        let fill = if key == "neon-flip" { 0x211437 } else if dark { 0x24272e } else { 0xffffff };
        let ink = if key == "neon-flip" { 0xff82cb } else if dark { 0xffffff } else { 0x272a2e };
        for (i, group) in digits.split(':').enumerate() {
            let left = x - cell * groups * 0.5 + i as f32 * cell;
            let rect = [left + cell * 0.05, y - cell * 0.48, left + cell * 0.95, y + cell * 0.48];
            c.round(rect, cell * 0.1, fill, 255, false, false);
            c.text(group, rect, cell * 0.63, true, ink, 1);
            c.line(&[(rect[0], y), (rect[2], y)], 0x777b83, 150, 1.);
        }
        return;
    }

    let step = (width / (digits.len() as f32 * 6. + 2.)).min(height / 10.);
    let left = x - digits.len() as f32 * 3. * step;
    if key == "lcd" {
        c.round([left - step, y - 4.7 * step, r.min(2. * x - left + step), y + 4.7 * step], step * 1.5, 0xa5c0b1, 255, false, false);
    }
    const DOTS: [[u8; 7]; 10] = [
        [14, 17, 19, 21, 25, 17, 14], [4, 12, 4, 4, 4, 4, 14],
        [14, 17, 1, 2, 4, 8, 31], [30, 1, 1, 14, 1, 1, 30],
        [2, 6, 10, 18, 31, 2, 2], [31, 16, 16, 30, 1, 1, 30],
        [14, 16, 16, 30, 17, 17, 14], [31, 1, 2, 4, 8, 8, 8],
        [14, 17, 17, 14, 17, 17, 14], [14, 17, 17, 15, 1, 1, 14],
    ];
    const SEGMENTS: [u8; 10] = [63, 6, 91, 79, 102, 109, 125, 7, 127, 111];
    for (i, digit) in digits.bytes().enumerate() {
        let gx = left + i as f32 * 6. * step;
        let gy = y - 3.5 * step;
        if digit == b':' || key == "dot-matrix" {
            let rows = if digit == b':' { [0, 0, 4, 0, 4, 0, 0] } else { DOTS[(digit - b'0') as usize] };
            for (row, mask) in rows.into_iter().enumerate() {
                for col in 0..5 {
                    if mask & (16 >> col) != 0 {
                        let px = gx + col as f32 * step;
                        let py = gy + row as f32 * step;
                        c.round([px, py, px + step * 0.75, py + step * 0.75], step * 0.38, 0x293c35, 255, false, false);
                    }
                }
            }
        } else {
            let points = [((1., 0.), (4., 0.)), ((4.5, 0.6), (4.5, 2.9)), ((4.5, 4.1), (4.5, 6.4)), ((1., 7.), (4., 7.)), ((0.5, 4.1), (0.5, 6.4)), ((0.5, 0.6), (0.5, 2.9)), ((1., 3.5), (4., 3.5))];
            for (idx, (a, b)) in points.into_iter().enumerate() {
                if SEGMENTS[(digit - b'0') as usize] & (1 << idx) != 0 {
                    c.line(&[(gx + a.0 * step, gy + a.1 * step), (gx + b.0 * step, gy + b.1 * step)], 0x344c41, 255, (step * 0.7).max(1.));
                }
            }
        }
    }
}

pub(crate) fn preview(c: &Canvas, [l, t, r, b]: [f32; 4], kind: Preview, key: &str) {
    let (w, h) = (r - l, b - t);
    let box_at = |a: f32, y: f32, d: f32, z: f32| [l + a * w, t + y * h, l + d * w, t + z * h];
    let panel = |rect, color| c.round(rect, 5., color, 255, false, false);
    let accent = match key {
        "honey" | "sunset" | "turntable" => 0xf9bc72,
        "ocean" | "cloud" | "notebook" => 0x8dc5ed,
        "rose" | "disc" | "soft-violet" => 0xe8a0d4,
        "neon" | "terminal" | "compact" | "grove" => 0x9ddaa6,
        "blocks" => 0xff984f,
        "pop" | "agenda" => 0xfa7873,
        "prism" => 0xd48fe9,
        "mist" => 0x92c6cd,
        "soft" | "liquid-pastel" => 0xf5c4b8,
        "almanac" => 0xead5ac,
        _ => 0xa7b9ef,
    };
    match kind {
        Preview::Layout => {
            use crate::{layouts::{Corner, Layout}, locale::tr};
            let Some(layout) = Layout::ALL.into_iter().find(|layout| layout.key() == key) else {
                return;
            };
            panel([l, t, r, b], 0x161b2a);
            for &(id, corner) in layout.placements() {
                let (label, color) = match id {
                    "pomodoro" => ("25:00", 0x36547b),
                    "calendar" => (tr("Calendar", "Lịch"), 0x36547b),
                    "notes" => (tr("Notes", "Ghi chú"), 0x68583d),
                    _ => ("12:30", 0x36547b),
                };
                let rect = match corner {
                    Corner::Left => box_at(0.06, 0.13, 0.47, 0.56),
                    Corner::Right => box_at(0.53, 0.13, 0.94, 0.63),
                };
                panel(rect, color);
                c.text(label, rect, 9., true, 0xffffff, 1);
            }
            if layout.dock() {
                let rect = box_at(0.24, 0.74, 0.76, 0.94);
                panel(rect, 0x526580);
                c.text("Dock", rect, 8., true, 0xffffff, 1);
            }
        }
        Preview::Clock if is_clock_face(key) || key == "ocean" => {
            panel([l, t, r, b], if matches!(key, "analog" | "ocean") { 0x161922 } else { 0xeef1f2 });
            clock_face(c, box_at(0.08, 0.07, 0.92, 0.93), key, 13, 28, Some(6));
        }
        Preview::Clock => {
            let light = key == "paper";
            panel([l, t, r, b], if light { 0xeeece6 } else { 0x161b2a });
            c.text(if key == "terminal" { "> 13:28" } else { "13:28" }, box_at(0.08, 0.09, 0.92, 0.72), 21., true, if light { 0x2d3643 } else { accent }, 1);
            match key {
                "modular" => {
                    panel(box_at(0.06, 0.08, 0.17, 0.92), accent);
                    panel(box_at(0.8, 0.08, 0.94, 0.92), 0xd98372);
                }
                "sunset" | "neon" => {
                    let size = h * 0.24;
                    c.round([r - size - 5., b - size - 4., r - 5., b - 4.], size / 2., accent, 255, false, false);
                    panel(box_at(0.14, 0.8, 0.69, 0.86), accent);
                }
                "aurora" => {
                    for i in 0..5 {
                        let x = 0.12 + i as f32 * 0.16;
                        panel(box_at(x, 0.75, x + 0.12, 0.88), if i == 2 { 0xeea7ff } else { 0x596686 });
                    }
                }
                "rose" => {
                    panel(box_at(0.14, 0.71, 0.43, 0.9), accent);
                    panel(box_at(0.53, 0.71, 0.86, 0.9), 0x4e5b6d);
                }
                _ => panel(box_at(0.22, 0.77, 0.78, 0.82), accent),
            }
        }
        Preview::Timer => {
            match key {
                "chrono-ring" => {
                    let (cx, cy) = ((l + r) * 0.5, t + h * 0.48);
                    let rad = h.min(w) * 0.34;
                    c.round([cx - rad, cy - rad, cx + rad, cy + rad], rad, 0x3b4458, 180, true, false);
                    c.round([cx - rad, cy - rad, cx + rad, cy + rad], rad, accent, 255, true, false);
                    c.text("25:00", [cx - rad, cy - 9., cx + rad, cy + 9.], 11., true, 0xffffff, 1);
                }
                "flip-studio" | "dashboard" => {
                    panel(box_at(0.10, 0.22, 0.47, 0.72), 0x1b202b);
                    panel(box_at(0.53, 0.22, 0.90, 0.72), 0x1b202b);
                    c.text("25", box_at(0.10, 0.24, 0.47, 0.70), 17., true, 0xffffff, 1);
                    c.text("00", box_at(0.53, 0.24, 0.90, 0.70), 17., true, accent, 1);
                }
                "minimal-zen" => {
                    c.text("25:00", box_at(0.08, 0.20, 0.92, 0.68), 20., false, 0xffffff, 1);
                    panel(box_at(0.20, 0.76, 0.80, 0.82), accent);
                }
                "bento-stats" => {
                    panel(box_at(0.08, 0.18, 0.60, 0.76), 0x1f2533);
                    panel(box_at(0.64, 0.18, 0.92, 0.76), 0x364a6d);
                    c.text("25:00", box_at(0.08, 0.24, 0.60, 0.68), 13., true, 0xffffff, 1);
                    c.text("75m", box_at(0.64, 0.30, 0.92, 0.64), 10., true, accent, 1);
                }
                _ => {
                    panel(box_at(0.09, 0.07, 0.91, 0.22), accent);
                    c.text("25:00", box_at(0.09, 0.23, 0.91, 0.71), if key == "compact" { 14. } else { 19. }, true, 0xffffff, 1);
                    c.text("↺     ▶     ▸", box_at(0., 0.71, 1., 0.98), 11., true, accent, 1);
                }
            }
        }
        Preview::Weather => {
            c.text("☀ 27°", box_at(0.05, 0.02, 0.95, 0.54), if key == "compact" { 14. } else { 20. }, true, 0xffffff, 1);
            if key == "dashboard" {
                panel(box_at(0.07, 0.57, 0.93, 0.92), 0x3b516d);
            }
            for i in 0..3 {
                let x = 0.08 + i as f32 * 0.29;
                if key != "dashboard" {
                    panel(box_at(x, 0.57, x + 0.25, 0.92), 0x3b516d);
                }
                c.text(["29°", "26°", "31°"][i], box_at(x, 0.57, x + 0.25, 0.92), 10., true, accent, 1);
            }
        }
        Preview::Monitor | Preview::Controls => {
            for i in 0..3 {
                let x = 0.07 + i as f32 * 0.30;
                let y = 0.09 + i as f32 * 0.29;
                let vertical = key == "dashboard" || key == "compact";
                let frame = if vertical { box_at(x, 0.1, x + 0.25, 0.9) } else { box_at(0.09, y, 0.91, y + 0.22) };
                panel(frame, 0x394354);
                let fill = if vertical { box_at(x + 0.04, 0.33 + i as f32 * 0.1, x + 0.21, 0.84) } else { box_at(0.13, y + 0.08, 0.57 + i as f32 * 0.12, y + 0.16) };
                panel(fill, [accent, 0xec9cae, 0xa5d296][i]);
            }
        }
        Preview::Power => {
            if key == "dashboard" {
                let radius = h.min(w) * 0.37;
                let (x, y) = ((l + r) * 0.5, t + h * 0.46);
                c.round([x - radius, y - radius, x + radius, y + radius], radius, accent, 255, true, false);
            } else {
                panel(box_at(0.2, 0.22, 0.8, 0.66), 0x4a5755);
                panel(box_at(0.23, 0.27, 0.62, 0.61), 0x91c77e);
            }
            c.text("68%", box_at(0.12, 0.21, 0.88, 0.68), 11., true, 0xffffff, 1);
            panel(box_at(0.25, 0.81, 0.75, 0.88), accent);
        }
        Preview::Music => {
            match key {
                "turntable" | "orbit" => {
                    let size = h * 0.56;
                    let x = (l + r - size) / 2.;
                    c.round([x, t + 5., x + size, t + 5. + size], size / 2., 0x1b1e24, 255, false, false);
                    c.round([x + size * 0.26, t + 5. + size * 0.26, x + size * 0.74, t + 5. + size * 0.74], size * 0.24, accent, 255, false, false);
                    c.text("‹   ▶   ›", box_at(0., 0.68, 1., 0.99), 10., true, 0xffffff, 1);
                }
                "coverflow" => {
                    panel(box_at(0.10, 0.22, 0.90, 0.62), 0x3b4764);
                    let size = h * 0.52;
                    let x = (l + r - size) / 2.;
                    c.round([x, t + 6., x + size, t + 6. + size], 5., accent, 255, false, false);
                    c.text("‹   ▶   ›", box_at(0., 0.68, 1., 0.99), 10., true, 0xffffff, 1);
                }
                "disc" => {
                    let size = h * 0.48;
                    c.round([l + 24., t + 9., l + 24. + size, t + 9. + size], size / 2., 0xdde3ed, 220, false, false);
                    c.round([l + 10., t + 8., l + 10. + size, t + 8. + size], 5., accent, 255, false, false);
                    c.text("‹   ▶   ›", box_at(0., 0.68, 1., 0.99), 10., true, 0xffffff, 1);
                }
                "compact" => {
                    panel(box_at(0.06, 0.24, 0.94, 0.76), 0x242c3b);
                    let size = h * 0.38;
                    c.round([l + 8., t + (h - size) * 0.5, l + 8. + size, t + (h + size) * 0.5], 4., accent, 255, false, false);
                    c.text("‹  ▶  ›", box_at(0.38, 0.28, 0.92, 0.72), 10., true, 0xffffff, 1);
                }
                _ => {
                    let size = h * 0.44;
                    c.round([l + 7., t + 7., l + 7. + size, t + 7. + size], 5., accent, 255, false, false);
                    panel(box_at(0.46, 0.16, 0.92, 0.28), 0xdbe3f4);
                    panel(box_at(0.46, 0.34, 0.78, 0.44), 0x7b89a6);
                    panel(box_at(0.08, 0.60, 0.92, 0.65), accent);
                    c.text("‹   ▶   ›", box_at(0., 0.68, 1., 0.99), 10., true, 0xffffff, 1);
                }
            }
        }
        Preview::Calendar if key == "poster" => {
            c.text("24", box_at(0.08, 0.04, 0.7, 0.62), 26., false, 0xffffff, 0);
            for i in 0..7 {
                let x = 0.09 + i as f32 * 0.12;
                panel(box_at(x, 0.7, x + 0.1, 0.9), if i == 3 { accent } else { 0x516079 });
            }
        }
        Preview::Calendar if key == "timeline" => {
            for j in 0..5 {
                let y = 0.1 + j as f32 * 0.17;
                panel(box_at(0.09, y, 0.91, y + 0.13), if j == 2 { accent } else { 0x516079 });
            }
        }
        Preview::Calendar if key == "year" => {
            for j in 0..3 {
                for i in 0..4 {
                    let (x, y) = (0.08 + i as f32 * 0.22, 0.1 + j as f32 * 0.28);
                    panel(box_at(x, y, x + 0.18, y + 0.22), if (i, j) == (2, 2) { accent } else { 0x516079 });
                }
            }
        }
        Preview::Calendar if key == "ring" => {
            let (cx, cy) = ((l + r) * 0.5, t + h * 0.5);
            let radius = h.min(w) * 0.38;
            for i in 0..30 {
                let a = -std::f32::consts::FRAC_PI_2 + i as f32 / 30. * std::f32::consts::TAU;
                let (x, y) = (cx + radius * a.cos(), cy + radius * a.sin());
                let s = 2.2;
                c.round([x - s, y - s, x + s, y + s], s, if i == 23 { accent } else { 0x8a97ad }, 255, false, false);
            }
            c.text("24", [cx - radius, cy - 12., cx + radius, cy + 12.], 14., true, 0xffffff, 1);
        }
        Preview::Notes | Preview::Calendar | Preview::Dock => {
            let (cols, rows) = match kind {
                Preview::Calendar if key == "agenda" => (1, 4),
                Preview::Calendar if matches!(key, "blocks" | "pop" | "prism" | "grove") => (3, 2),
                Preview::Calendar => (7, 4),
                Preview::Dock if key == "compact" => (6, 2),
                Preview::Dock if key == "large" => (3, 2),
                Preview::Dock => (4, 2),
                _ if matches!(key, "notebook" | "index") => (1, 3),
                _ => (2, 2),
            };
            for j in 0..rows {
                for i in 0..cols {
                    let x = 0.09 + i as f32 * 0.84 / cols as f32;
                    let y = 0.13 + j as f32 * 0.79 / rows as f32;
                    panel(box_at(x, y, x + 0.71 / cols as f32, y + 0.63 / rows as f32), if (i + j) % 3 == 0 { accent } else { 0x516079 });
                }
            }
        }
    }
}
