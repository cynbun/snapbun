//! Toolbar icons, drawn as simple strokes on a 24x24 grid so they stay crisp
//! at any scale and cost nothing to ship.

use crate::shapes::Tool;
use tiny_skia::{FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Tool(Tool),
    Undo,
    Redo,
    Copy,
    Save,
    Close,
    Dropper,
    Fill,
    Plus,
    Sliders,
    Gif,
    Video,
}

fn st(w: f32) -> Stroke {
    Stroke {
        width: w,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    }
}

/// Draw `icon` in a box at (x, y) with side `size`.
pub fn draw(xf: Transform, pm: &mut Pixmap, icon: Icon, x: f32, y: f32, size: f32, rgba: [u8; 4]) {
    let s = size / 24.0;
    // `xf` maps screen coordinates into the target (a damage tile may be offset).
    let t = xf.pre_concat(Transform::from_row(s, 0.0, 0.0, s, x, y));
    let mut paint = Paint::default();
    paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
    paint.anti_alias = true;
    let w = 1.9;
    let mut pb = PathBuilder::new();
    let mut fill = PathBuilder::new();

    match icon {
        Icon::Tool(Tool::Pen) => {
            pb.move_to(5.0, 19.0);
            pb.line_to(6.0, 15.0);
            pb.line_to(16.0, 5.0);
            pb.line_to(19.0, 8.0);
            pb.line_to(9.0, 18.0);
            pb.close();
            pb.move_to(14.0, 7.0);
            pb.line_to(17.0, 10.0);
        }
        Icon::Tool(Tool::Line) => {
            pb.move_to(5.0, 19.0);
            pb.line_to(19.0, 5.0);
        }
        Icon::Tool(Tool::Arrow) => {
            pb.move_to(5.0, 19.0);
            pb.line_to(18.0, 6.0);
            pb.move_to(10.0, 6.0);
            pb.line_to(18.0, 6.0);
            pb.line_to(18.0, 14.0);
        }
        Icon::Tool(Tool::Rect) => {
            pb.move_to(5.0, 6.0);
            pb.line_to(19.0, 6.0);
            pb.line_to(19.0, 18.0);
            pb.line_to(5.0, 18.0);
            pb.close();
        }
        Icon::Tool(Tool::Ellipse) => {
            if let Some(o) = tiny_skia::Rect::from_ltrb(4.0, 6.0, 20.0, 18.0) {
                pb.push_oval(o);
            }
        }
        Icon::Tool(Tool::Marker) => {
            pb.move_to(8.0, 14.0);
            pb.line_to(15.0, 5.0);
            pb.line_to(19.0, 9.0);
            pb.line_to(11.0, 17.0);
            pb.close();
            fill.move_to(4.0, 19.0);
            fill.line_to(20.0, 19.0);
            fill.line_to(20.0, 21.0);
            fill.line_to(4.0, 21.0);
            fill.close();
        }
        Icon::Tool(Tool::Text) => {
            pb.move_to(6.0, 6.0);
            pb.line_to(18.0, 6.0);
            pb.move_to(12.0, 6.0);
            pb.line_to(12.0, 19.0);
            pb.move_to(9.0, 19.0);
            pb.line_to(15.0, 19.0);
        }
        Icon::Tool(Tool::Pixelate) => {
            for (i, j) in [
                (0, 0),
                (2, 0),
                (1, 1),
                (3, 1),
                (0, 2),
                (2, 2),
                (1, 3),
                (3, 3),
            ] {
                let (cx, cy) = (4.0 + i as f32 * 4.0, 4.0 + j as f32 * 4.0);
                fill.move_to(cx, cy);
                fill.line_to(cx + 4.0, cy);
                fill.line_to(cx + 4.0, cy + 4.0);
                fill.line_to(cx, cy + 4.0);
                fill.close();
            }
        }
        Icon::Tool(Tool::Counter) => {
            pb.push_circle(12.0, 12.0, 8.0);
            pb.move_to(10.5, 9.0);
            pb.line_to(12.5, 7.5);
            pb.line_to(12.5, 16.5);
        }
        Icon::Undo | Icon::Redo => {
            let flip = icon == Icon::Redo;
            let fx = |v: f32| if flip { 24.0 - v } else { v };
            pb.move_to(fx(9.0), 7.0);
            pb.line_to(fx(5.0), 11.0);
            pb.line_to(fx(9.0), 15.0);
            pb.move_to(fx(5.0), 11.0);
            pb.line_to(fx(14.0), 11.0);
            pb.cubic_to(fx(21.0), 11.0, fx(21.0), 19.0, fx(14.0), 19.0);
            pb.line_to(fx(11.0), 19.0);
        }
        Icon::Copy => {
            pb.move_to(8.0, 8.0);
            pb.line_to(19.0, 8.0);
            pb.line_to(19.0, 20.0);
            pb.line_to(8.0, 20.0);
            pb.close();
            pb.move_to(5.0, 16.0);
            pb.line_to(5.0, 4.0);
            pb.line_to(15.0, 4.0);
        }
        Icon::Save => {
            pb.move_to(12.0, 4.0);
            pb.line_to(12.0, 15.0);
            pb.move_to(7.0, 10.0);
            pb.line_to(12.0, 15.0);
            pb.line_to(17.0, 10.0);
            pb.move_to(5.0, 19.0);
            pb.line_to(19.0, 19.0);
        }
        Icon::Close => {
            pb.move_to(7.0, 7.0);
            pb.line_to(17.0, 17.0);
            pb.move_to(17.0, 7.0);
            pb.line_to(7.0, 17.0);
        }
        Icon::Dropper => {
            pb.move_to(5.0, 19.0);
            pb.line_to(6.0, 15.0);
            pb.line_to(13.0, 8.0);
            pb.line_to(16.0, 11.0);
            pb.line_to(9.0, 18.0);
            pb.close();
            pb.move_to(12.0, 6.0);
            pb.line_to(18.0, 12.0);
            fill.push_circle(17.0, 7.0, 3.2);
        }
        Icon::Fill => {
            fill.move_to(5.0, 6.0);
            fill.line_to(19.0, 6.0);
            fill.line_to(19.0, 18.0);
            fill.line_to(5.0, 18.0);
            fill.close();
        }
        Icon::Sliders => {
            for (y, knob) in [(7.0, 15.0), (12.0, 8.0), (17.0, 13.0)] {
                pb.move_to(4.0, y);
                pb.line_to(20.0, y);
                fill.push_circle(knob, y, 2.4);
            }
        }
        Icon::Video => {
            // A small camera: body and lens.
            pb.move_to(3.0, 7.0);
            pb.line_to(15.0, 7.0);
            pb.line_to(15.0, 17.0);
            pb.line_to(3.0, 17.0);
            pb.close();
            pb.move_to(15.0, 10.5);
            pb.line_to(21.0, 7.5);
            pb.line_to(21.0, 16.5);
            pb.line_to(15.0, 13.5);
        }
        Icon::Gif => {
            // A film frame with a play triangle.
            pb.move_to(4.0, 5.0);
            pb.line_to(20.0, 5.0);
            pb.line_to(20.0, 19.0);
            pb.line_to(4.0, 19.0);
            pb.close();
            pb.move_to(4.0, 9.0);
            pb.line_to(20.0, 9.0);
            pb.move_to(4.0, 15.0);
            pb.line_to(20.0, 15.0);
            fill.move_to(10.5, 10.0);
            fill.line_to(14.5, 12.0);
            fill.line_to(10.5, 14.0);
            fill.close();
        }
        Icon::Plus => {
            pb.move_to(12.0, 6.0);
            pb.line_to(12.0, 18.0);
            pb.move_to(6.0, 12.0);
            pb.line_to(18.0, 12.0);
        }
    }
    if let Some(p) = pb.finish() {
        pm.stroke_path(&p, &paint, &st(w), t, None);
    }
    if let Some(p) = fill.finish() {
        pm.fill_path(&p, &paint, FillRule::Winding, t, None);
    }
}
