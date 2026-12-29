//! Box-drawing and block glyphs painted as geometry, so TUI borders join across rows
//! even with a 1.25 line height (xterm.js does the same with `customGlyphs`).

use gpui::{
    fill, point, px, quad, size, BorderStyle, Bounds, Corners, Edges, Hsla, Pixels, Window,
};

/// Line weight towards [up, right, down, left]: 0 none, 1 light, 2 heavy.
fn arms(c: char) -> Option<[u8; 4]> {
    Some(match c {
        '─' | '╌' | '┄' | '┈' => [0, 1, 0, 1],
        '━' | '╍' | '┅' | '┉' => [0, 2, 0, 2],
        '│' | '╎' | '┆' | '┊' => [1, 0, 1, 0],
        '┃' | '╏' | '┇' | '┋' => [2, 0, 2, 0],
        '┌' => [0, 1, 1, 0],
        '┐' => [0, 0, 1, 1],
        '└' => [1, 1, 0, 0],
        '┘' => [1, 0, 0, 1],
        '├' => [1, 1, 1, 0],
        '┤' => [1, 0, 1, 1],
        '┬' => [0, 1, 1, 1],
        '┴' => [1, 1, 0, 1],
        '┼' => [1, 1, 1, 1],
        '┏' => [0, 2, 2, 0],
        '┓' => [0, 0, 2, 2],
        '┗' => [2, 2, 0, 0],
        '┛' => [2, 0, 0, 2],
        '┣' => [2, 2, 2, 0],
        '┫' => [2, 0, 2, 2],
        '┳' => [0, 2, 2, 2],
        '┻' => [2, 2, 0, 2],
        '╋' => [2, 2, 2, 2],
        '╴' => [0, 0, 0, 1],
        '╵' => [1, 0, 0, 0],
        '╶' => [0, 1, 0, 0],
        '╷' => [0, 0, 1, 0],
        _ => return None,
    })
}

type Rect = (f32, f32, f32, f32);

/// Filled rectangles as fractions of the cell `(x0, y0, x1, y1)`, plus opacity.
fn blocks(c: char) -> Option<(Vec<Rect>, f32)> {
    const UL: Rect = (0., 0., 0.5, 0.5);
    const UR: Rect = (0.5, 0., 1., 0.5);
    const LL: Rect = (0., 0.5, 0.5, 1.);
    const LR: Rect = (0.5, 0.5, 1., 1.);
    let code = c as u32;
    let solid = |rects: Vec<_>| Some((rects, 1.));
    match c {
        '▀' => solid(vec![(0., 0., 1., 0.5)]),
        '▁'..='█' => solid(vec![(0., 1. - (code - 0x2580) as f32 / 8., 1., 1.)]),
        '▉'..='▏' => solid(vec![(0., 0., (0x2590 - code) as f32 / 8., 1.)]),
        '▐' => solid(vec![(0.5, 0., 1., 1.)]),
        '░' => Some((vec![(0., 0., 1., 1.)], 0.25)),
        '▒' => Some((vec![(0., 0., 1., 1.)], 0.5)),
        '▓' => Some((vec![(0., 0., 1., 1.)], 0.75)),
        '▔' => solid(vec![(0., 0., 1., 0.125)]),
        '▕' => solid(vec![(0.875, 0., 1., 1.)]),
        '▖' => solid(vec![LL]),
        '▗' => solid(vec![LR]),
        '▘' => solid(vec![UL]),
        '▙' => solid(vec![UL, LL, LR]),
        '▚' => solid(vec![UL, LR]),
        '▛' => solid(vec![UL, UR, LL]),
        '▜' => solid(vec![UL, UR, LR]),
        '▝' => solid(vec![UR]),
        '▞' => solid(vec![UR, LL]),
        '▟' => solid(vec![UR, LL, LR]),
        _ => None,
    }
}

pub fn is_drawn(c: char) -> bool {
    ('\u{2500}'..='\u{259f}').contains(&c)
        && (matches!(c, '╭' | '╮' | '╯' | '╰') || arms(c).is_some() || blocks(c).is_some())
}

pub fn paint(c: char, cell: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let (left, top) = (cell.left(), cell.top());
    let (w, h) = (cell.size.width, cell.size.height);
    let snap = |v: Pixels| px((f32::from(v) * 2.).round() / 2.);
    let rect = |x0: Pixels, y0: Pixels, x1: Pixels, y1: Pixels| {
        Bounds::from_corners(
            point(snap(left + x0), snap(top + y0)),
            point(snap(left + x1), snap(top + y1)),
        )
    };
    let light = px(1.);
    let (mid_x, mid_y) = (snap((w - light) / 2.), snap((h - light) / 2.));

    if matches!(c, '╭' | '╮' | '╯' | '╰') {
        let radius = w / 2.;
        let mut corners = Corners::default();
        let mut edges = Edges::default();
        let right_side = matches!(c, '╭' | '╰');
        let bottom_side = matches!(c, '╭' | '╮');
        // Overshoot past the cell on the open sides is clipped by keeping them borderless.
        let (x0, x1) = if right_side {
            (mid_x, w)
        } else {
            (px(0.), mid_x + light)
        };
        let (y0, y1) = if bottom_side {
            (mid_y, h)
        } else {
            (px(0.), mid_y + light)
        };
        if right_side {
            edges.left = light;
        } else {
            edges.right = light;
        }
        if bottom_side {
            edges.top = light;
        } else {
            edges.bottom = light;
        }
        match c {
            '╭' => corners.top_left = radius,
            '╮' => corners.top_right = radius,
            '╯' => corners.bottom_right = radius,
            _ => corners.bottom_left = radius,
        }
        window.paint_quad(quad(
            rect(x0, y0, x1, y1),
            corners,
            gpui::transparent_black(),
            edges,
            color,
            BorderStyle::Solid,
        ));
    } else if let Some([up, right, down, left_arm]) = arms(c) {
        let weight = |arm: u8| if arm == 2 { light * 2. } else { light };
        if right > 0 || left_arm > 0 {
            let x0 = if left_arm > 0 { px(0.) } else { mid_x };
            let x1 = if right > 0 { w } else { mid_x + light };
            let thickness = weight(right.max(left_arm));
            window.paint_quad(fill(rect(x0, mid_y, x1, mid_y + thickness), color));
        }
        if up > 0 || down > 0 {
            let y0 = if up > 0 { px(0.) } else { mid_y };
            let y1 = if down > 0 { h } else { mid_y + light };
            let thickness = weight(up.max(down));
            window.paint_quad(fill(rect(mid_x, y0, mid_x + thickness, y1), color));
        }
    } else if let Some((rects, alpha)) = blocks(c) {
        for (x0, y0, x1, y1) in rects {
            let bounds = rect(w * x0, h * y0, w * x1, h * y1);
            window.paint_quad(fill(
                Bounds::new(bounds.origin, size(bounds.size.width, bounds.size.height)),
                color.opacity(alpha),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_the_glyphs_tuis_use() {
        for c in "─│┌┐└┘├┤┬┴┼╭╮╯╰━┃█▀▄▌▐░▒▓▛▜▙▟▘▝".chars()
        {
            assert!(is_drawn(c), "{c}");
        }
        for c in "aé═╬➜●".chars() {
            assert!(!is_drawn(c), "{c}");
        }
    }
}
