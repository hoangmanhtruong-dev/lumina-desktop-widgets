//! Miniature widget artwork shown on the General Settings widget cards.
use crate::render::Canvas;

pub(super) fn widget_preview(c: &Canvas, r: [f32; 4], label: &str, dpi: f32, ink: u32) {
    let name = label.to_lowercase();
    let key = if name.contains("clock") {
        "gradient:afterglow"
    } else {
        "gradient:aurora"
    };
    crate::surface::swatch(c, r, 14., key, dpi);
    let at = |x: f32, y: f32, w: f32, h: f32| [r[0] + x, r[1] + y, r[0] + x + w, r[1] + y + h];
    if name.contains("clock") {
        c.text(
            "MAKE TIME FOR TODAY",
            at(9., 10., 94., 10.),
            4.5,
            true,
            ink,
            0,
        );
        c.text("10:08", at(10., 24., 92., 36.), 27., false, ink, 0);
        c.text(
            "Monday, November 9",
            at(10., 65., 92., 12.),
            6.,
            true,
            ink,
            0,
        );
    } else if name.contains("calendar") {
        c.text("November 2026", at(10., 8., 92., 13.), 7., true, ink, 0);
        for i in 0..28 {
            let x = 10. + (i % 7) as f32 * 13.;
            let y = 26. + (i / 7) as f32 * 13.;
            if i == 8 {
                c.round(at(x, y, 11., 12.), 4., ink, 55, false, false);
            }
            c.text(&(i + 1).to_string(), at(x, y, 11., 12.), 6., i == 8, ink, 1);
        }
    } else if name.contains("music") {
        for (x, y, size, color) in [
            (12., 21., 34., 0x728dba),
            (67., 21., 34., 0x8465ad),
            (33., 13., 46., 0x8f83c4),
        ] {
            c.round(at(x, y, size, size), 7., color, 255, false, false);
        }
        c.text("♪", at(33., 13., 46., 46.), 25., false, ink, 1);
        c.round(at(10., 68., 92., 13.), 6., ink, 35, false, false);
        c.text("‹     ▶     ›", at(10., 68., 92., 13.), 9., true, ink, 1);
    } else if name.contains("note") {
        c.round(at(9., 9., 94., 11.), 5., ink, 20, false, false);
        for (y, color) in [(27., 0xc99365), (56., 0x9b83c4)] {
            c.round(at(9., y, 94., 25.), 7., color, 150, false, false);
            c.round(at(14., y + 5., 4., 4.), 2., ink, 180, false, false);
            c.line(
                &[(r[0] + 23., r[1] + y + 8.), (r[0] + 83., r[1] + y + 8.)],
                ink,
                120,
                1.,
            );
        }
    } else if name.contains("control") {
        for i in 0..4 {
            let x = 9. + (i % 2) as f32 * 49.;
            let y = 9. + (i / 2) as f32 * 35.;
            c.round(at(x, y, 45., 30.), 9., ink, 35, false, false);
            c.round(at(x + 7., y + 6., 12., 12.), 6., ink, 130, false, false);
            c.line(
                &[
                    (r[0] + x + 8., r[1] + y + 24.),
                    (r[0] + x + 36., r[1] + y + 24.),
                ],
                ink,
                180,
                2.,
            );
        }
    } else {
        c.round(at(8., 8., 96., 14.), 7., 0, 50, false, false);
        c.text("Search apps…", at(14., 8., 83., 14.), 5.5, false, ink, 0);
        for i in 0..8 {
            let x = 12. + (i % 4) as f32 * 24.;
            let y = 30. + (i / 4) as f32 * 26.;
            let color = [0xd3b244, 0x9060de, 0xd68c40, 0xa0bb54][i % 4];
            c.round(at(x, y, 16., 16.), 4., color, 255, false, false);
            c.line(
                &[(r[0] + x, r[1] + y + 21.), (r[0] + x + 16., r[1] + y + 21.)],
                ink,
                110,
                1.,
            );
        }
    }
}
