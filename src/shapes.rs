//! Annotations and how they're drawn. Coordinates are in shot pixels; a
//! transform maps them to the window or to the exported crop.

use crate::color::Rgb;
use crate::font::Font;
use tiny_skia::{
    FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Point, Rect, Stroke, Transform,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Pen,
    Line,
    Arrow,
    Rect,
    Ellipse,
    Marker,
    Text,
    Pixelate,
    Counter,
}

impl Tool {
    pub const ALL: [Tool; 9] = [
        Tool::Pen,
        Tool::Line,
        Tool::Arrow,
        Tool::Rect,
        Tool::Ellipse,
        Tool::Marker,
        Tool::Text,
        Tool::Pixelate,
        Tool::Counter,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Tool::Pen => "Pen",
            Tool::Line => "Line",
            Tool::Arrow => "Arrow",
            Tool::Rect => "Rectangle",
            Tool::Ellipse => "Ellipse",
            Tool::Marker => "Highlighter",
            Tool::Text => "Text",
            Tool::Pixelate => "Pixelate",
            Tool::Counter => "Numbered step",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Tool::Pen => "pen",
            Tool::Line => "line",
            Tool::Arrow => "arrow",
            Tool::Rect => "rect",
            Tool::Ellipse => "ellipse",
            Tool::Marker => "marker",
            Tool::Text => "text",
            Tool::Pixelate => "pixelate",
            Tool::Counter => "counter",
        }
    }

    pub fn from_id(s: &str) -> Option<Tool> {
        Tool::ALL.into_iter().find(|t| t.id() == s)
    }
}

#[derive(Debug, Clone)]
pub enum Shape {
    Pen {
        pts: Vec<(f32, f32)>,
        color: Rgb,
        width: f32,
    },
    Marker {
        pts: Vec<(f32, f32)>,
        color: Rgb,
        width: f32,
    },
    Line {
        a: (f32, f32),
        b: (f32, f32),
        color: Rgb,
        width: f32,
    },
    Arrow {
        a: (f32, f32),
        b: (f32, f32),
        color: Rgb,
        width: f32,
    },
    Rect {
        a: (f32, f32),
        b: (f32, f32),
        color: Rgb,
        width: f32,
        filled: bool,
    },
    Ellipse {
        a: (f32, f32),
        b: (f32, f32),
        color: Rgb,
        width: f32,
        filled: bool,
    },
    Text {
        pos: (f32, f32),
        text: String,
        color: Rgb,
        size: f32,
    },
    Pixelate {
        a: (f32, f32),
        b: (f32, f32),
        block: u32,
    },
    Counter {
        at: (f32, f32),
        n: u32,
        color: Rgb,
        size: f32,
    },
}

pub fn text_size(width: f32) -> f32 {
    12.0 + width * 3.0
}

fn paint(c: Rgb, alpha: f32) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(c.to_skia(alpha));
    p.anti_alias = true;
    p
}

fn stroke(width: f32) -> Stroke {
    Stroke {
        width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    }
}

fn norm(a: (f32, f32), b: (f32, f32)) -> Option<Rect> {
    Rect::from_ltrb(a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1))
}

fn smooth_path(pts: &[(f32, f32)]) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    let first = *pts.first()?;
    pb.move_to(first.0, first.1);
    if pts.len() == 1 {
        pb.line_to(first.0 + 0.01, first.1);
    } else if pts.len() == 2 {
        pb.line_to(pts[1].0, pts[1].1);
    } else {
        for w in pts.windows(2).skip(1) {
            let (p, q) = (w[0], w[1]);
            pb.quad_to(p.0, p.1, (p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0);
        }
        let last = pts[pts.len() - 1];
        pb.line_to(last.0, last.1);
    }
    pb.finish()
}

/// Constrain b relative to a: 45-degree steps for lines, squares for boxes.
pub fn constrain(a: (f32, f32), b: (f32, f32), square: bool) -> (f32, f32) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    if square {
        let s = dx.abs().max(dy.abs());
        return (a.0 + s * dx.signum(), a.1 + s * dy.signum());
    }
    let ang = dy.atan2(dx);
    let step = std::f32::consts::FRAC_PI_4;
    let snapped = (ang / step).round() * step;
    let len = (dx * dx + dy * dy).sqrt();
    (a.0 + len * snapped.cos(), a.1 + len * snapped.sin())
}

impl Shape {
    /// `base` is the untouched screenshot, used by pixelate.
    pub fn draw(&self, pm: &mut Pixmap, t: Transform, font: &mut Font, base: &Pixmap) {
        match self {
            Shape::Pen { pts, color, width } => {
                if let Some(p) = smooth_path(pts) {
                    pm.stroke_path(&p, &paint(*color, 1.0), &stroke(*width), t, None);
                }
            }
            Shape::Marker { pts, color, width } => {
                if let Some(p) = smooth_path(pts) {
                    let mut s = stroke(*width * 3.5);
                    s.line_cap = LineCap::Square;
                    pm.stroke_path(&p, &paint(*color, 0.38), &s, t, None);
                }
            }
            Shape::Line { a, b, color, width } => {
                let mut pb = PathBuilder::new();
                pb.move_to(a.0, a.1);
                pb.line_to(b.0, b.1);
                if let Some(p) = pb.finish() {
                    pm.stroke_path(&p, &paint(*color, 1.0), &stroke(*width), t, None);
                }
            }
            Shape::Arrow { a, b, color, width } => draw_arrow(pm, *a, *b, *color, *width, t),
            Shape::Rect {
                a,
                b,
                color,
                width,
                filled,
            } => {
                if let Some(r) = norm(*a, *b) {
                    let p = PathBuilder::from_rect(r);
                    if *filled {
                        pm.fill_path(&p, &paint(*color, 1.0), FillRule::Winding, t, None);
                    } else {
                        let mut s = stroke(*width);
                        s.line_join = LineJoin::Miter;
                        s.line_cap = LineCap::Square;
                        pm.stroke_path(&p, &paint(*color, 1.0), &s, t, None);
                    }
                }
            }
            Shape::Ellipse {
                a,
                b,
                color,
                width,
                filled,
            } => {
                if let Some(r) = norm(*a, *b)
                    && let Some(p) = PathBuilder::from_oval(r)
                {
                    if *filled {
                        pm.fill_path(&p, &paint(*color, 1.0), FillRule::Winding, t, None);
                    } else {
                        pm.stroke_path(&p, &paint(*color, 1.0), &stroke(*width), t, None);
                    }
                }
            }
            Shape::Text {
                pos,
                text,
                color,
                size,
            } => {
                let (x, y) = map(t, *pos);
                let scale = t.sx;
                font.draw_raw(
                    pm,
                    text,
                    x,
                    y,
                    size * scale,
                    [color.0, color.1, color.2, 255],
                );
            }
            Shape::Pixelate { a, b, block } => draw_pixelate(pm, base, *a, *b, *block, t),
            Shape::Counter { at, n, color, size } => {
                let r = size / 2.0;
                if let Some(c) = PathBuilder::from_circle(at.0, at.1, r) {
                    pm.fill_path(&c, &paint(*color, 1.0), FillRule::Winding, t, None);
                    pm.stroke_path(
                        &c,
                        &paint(color.contrast_text(), 0.9),
                        &Stroke {
                            width: (r / 9.0).max(1.0),
                            ..Stroke::default()
                        },
                        t,
                        None,
                    );
                }
                let label = n.to_string();
                let fs = size * 0.58 * t.sx;
                let (w, h) = font.measure(&label, fs);
                let (cx, cy) = map(t, *at);
                let tc = color.contrast_text();
                font.draw_raw(
                    pm,
                    &label,
                    cx - w / 2.0,
                    cy - h / 2.0,
                    fs,
                    [tc.0, tc.1, tc.2, 255],
                );
            }
        }
    }

    /// Rough bounds, for hit testing and text editing.
    pub fn is_empty(&self) -> bool {
        match self {
            Shape::Text { text, .. } => text.trim().is_empty(),
            Shape::Line { a, b, .. } | Shape::Arrow { a, b, .. } => {
                (a.0 - b.0).abs() + (a.1 - b.1).abs() < 2.0
            }
            Shape::Rect { a, b, .. }
            | Shape::Ellipse { a, b, .. }
            | Shape::Pixelate { a, b, .. } => (a.0 - b.0).abs() < 2.0 || (a.1 - b.1).abs() < 2.0,
            _ => false,
        }
    }
}

fn map(t: Transform, p: (f32, f32)) -> (f32, f32) {
    let mut pt = Point::from_xy(p.0, p.1);
    t.map_point(&mut pt);
    (pt.x, pt.y)
}

fn draw_arrow(pm: &mut Pixmap, a: (f32, f32), b: (f32, f32), color: Rgb, width: f32, t: Transform) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1.0 {
        return;
    }
    let (ux, uy) = (dx / len, dy / len);
    // A compact head: about 2.5x the line width, never more than half the arrow.
    let head = (width * 2.5 + 7.0).min(len * 0.5);
    let half = head * 0.5;
    let base = (b.0 - ux * head, b.1 - uy * head);
    let mut pb = PathBuilder::new();
    pb.move_to(a.0, a.1);
    pb.line_to(base.0 + ux * 1.0, base.1 + uy * 1.0);
    if let Some(p) = pb.finish() {
        pm.stroke_path(&p, &paint(color, 1.0), &stroke(width), t, None);
    }
    let mut hb = PathBuilder::new();
    hb.move_to(b.0, b.1);
    hb.line_to(base.0 - uy * half, base.1 + ux * half);
    hb.line_to(base.0 + uy * half, base.1 - ux * half);
    hb.close();
    if let Some(p) = hb.finish() {
        pm.fill_path(&p, &paint(color, 1.0), FillRule::Winding, t, None);
        let mut s = stroke(width.min(3.0));
        s.line_join = LineJoin::Round;
        pm.stroke_path(&p, &paint(color, 1.0), &s, t, None);
    }
}

fn draw_pixelate(
    pm: &mut Pixmap,
    base: &Pixmap,
    a: (f32, f32),
    b: (f32, f32),
    block: u32,
    t: Transform,
) {
    let Some(r) = norm(a, b) else { return };
    let block = block.max(2);
    let x0 = r.left().max(0.0) as u32;
    let y0 = r.top().max(0.0) as u32;
    let x1 = (r.right() as u32).min(base.width());
    let y1 = (r.bottom() as u32).min(base.height());
    let src = base.pixels();
    let bw = base.width();
    let mut by = y0;
    while by < y1 {
        let mut bx = x0;
        let bh = block.min(y1 - by);
        while bx < x1 {
            let bwid = block.min(x1 - bx);
            let (mut rs, mut gs, mut bs, mut n) = (0u32, 0u32, 0u32, 0u32);
            // Sample a sparse grid inside the block, that's plenty for averaging.
            let step = (block / 4).max(1);
            let mut yy = by;
            while yy < by + bh {
                let mut xx = bx;
                while xx < bx + bwid {
                    let p = src[(yy * bw + xx) as usize];
                    rs += p.red() as u32;
                    gs += p.green() as u32;
                    bs += p.blue() as u32;
                    n += 1;
                    xx += step;
                }
                yy += step;
            }
            if n > 0
                && let Some(cell) = Rect::from_xywh(bx as f32, by as f32, bwid as f32, bh as f32)
            {
                let c = Rgb((rs / n) as u8, (gs / n) as u8, (bs / n) as u8);
                let mut p = paint(c, 1.0);
                p.anti_alias = false;
                // Plain offsets: move the cell and keep the fast rect path, so
                // partial repaints match full ones pixel for pixel.
                if t.sx == 1.0 && t.sy == 1.0 && t.kx == 0.0 && t.ky == 0.0 {
                    if let Some(moved) = Rect::from_xywh(
                        cell.x() + t.tx,
                        cell.y() + t.ty,
                        cell.width(),
                        cell.height(),
                    ) {
                        pm.fill_rect(moved, &p, Transform::identity(), None);
                    }
                } else {
                    pm.fill_rect(cell, &p, t, None);
                }
            }
            bx += block;
        }
        by += block;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constrain_snaps() {
        let (x, y) = constrain((0.0, 0.0), (10.0, 1.0), false);
        assert!((y).abs() < 0.01 && x > 9.0);
        let (x, y) = constrain((0.0, 0.0), (10.0, 4.0), true);
        assert_eq!((x, y), (10.0, 10.0));
    }

    #[test]
    fn tool_ids_round_trip() {
        for t in Tool::ALL {
            assert_eq!(Tool::from_id(t.id()), Some(t));
        }
    }
}
