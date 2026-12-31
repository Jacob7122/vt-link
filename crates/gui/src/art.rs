//! Drawing primitives: machined plates, ribbed glass, light, hazard paint, the core.
use crate::theme::*;
use eframe::egui::{self, Color32, CornerRadius, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, TextureHandle, TextureId, TextureOptions, Vec2, epaint::{PathShape, PathStroke, RectShape, Vertex}, pos2, vec2};
use std::f32::consts::TAU;

/// Tiling textures made at start-up: horizontal scanlines and brushed steel.
pub struct Tex { scan: TextureHandle, steel: TextureHandle }
impl Tex {
    pub fn new(ctx: &egui::Context) -> Self {
        let scan = egui::ColorImage::new([1, 3], vec![Color32::from_black_alpha(36), Color32::TRANSPARENT, Color32::TRANSPARENT]);
        const N: usize = 128;
        let mut seed = 0x9E37u32;
        let mut rnd = || { seed ^= seed << 13; seed ^= seed >> 17; seed ^= seed << 5; (seed & 0xFFFF) as f32 / 65535.0 };
        let mut px = Vec::with_capacity(N * N);
        for _ in 0..N {
            let row = rnd();
            let mut v = rnd();
            for _ in 0..N {
                v = v * 0.93 + rnd() * 0.07;
                px.push(Color32::from_gray((205.0 + 34.0 * (row - 0.5) + 60.0 * (v - 0.5)) as u8));
            }
        }
        Self {
            scan: ctx.load_texture("scan", scan, TextureOptions::NEAREST_REPEAT),
            steel: ctx.load_texture("steel", egui::ColorImage::new([N, N], px), TextureOptions::LINEAR_REPEAT),
        }
    }
    pub fn scanlines(&self, p: &Painter, r: Rect) {
        let mut m = Mesh::with_texture(self.scan.id());
        m.add_rect_with_uv(r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, r.height() / 3.0)), Color32::WHITE);
        p.add(m);
    }
}

/// Rect with cut corners, clockwise from the top left. Cuts: [nw, ne, se, sw].
pub fn chamfer(r: Rect, [nw, ne, se, sw]: [f32; 4]) -> Vec<Pos2> {
    let mut v = Vec::with_capacity(8);
    let mut corner = |c: f32, a: Pos2, b: Pos2| { v.push(a); if c > 0.0 { v.push(b); } };
    corner(nw, pos2(r.left(), r.top() + nw), pos2(r.left() + nw, r.top()));
    corner(ne, pos2(r.right() - ne, r.top()), pos2(r.right(), r.top() + ne));
    corner(se, pos2(r.right(), r.bottom() - se), pos2(r.right() - se, r.bottom()));
    corner(sw, pos2(r.left() + sw, r.bottom()), pos2(r.left(), r.bottom() - sw));
    v
}
pub fn cut(r: Rect, c: f32) -> Vec<Pos2> { chamfer(r, [c, 0.0, c, 0.0]) }

fn fan(pts: &[Pos2], tex: TextureId, vert: impl Fn(Pos2) -> (Pos2, Color32)) -> Mesh {
    let mut m = Mesh::with_texture(tex);
    for &pos in pts { let (uv, color) = vert(pos); m.vertices.push(Vertex { pos, uv, color }); }
    for i in 1..pts.len() as u32 - 1 { m.add_triangle(0, i, i + 1); }
    m
}
/// Convex polygon with a vertical gradient.
pub fn grad(p: &Painter, pts: &[Pos2], top: Color32, bot: Color32) {
    let b = Rect::from_points(pts);
    p.add(fan(pts, TextureId::default(), |q| (egui::epaint::WHITE_UV, mix(top, bot, (q.y - b.top()) / b.height().max(1.0)))));
}
pub fn outline(p: &Painter, pts: Vec<Pos2>, s: Stroke) { p.add(PathShape::closed_line(pts, PathStroke::new(s.width, s.color))); }

/// Light falling off from `c`. Additive.
pub fn glow(p: &Painter, c: Pos2, r: Vec2, color: Color32, k: f32) {
    if k <= 0.003 { return; }
    const SEG: u32 = 40;
    // Three rings approximate a soft falloff without a texture.
    let rings = [(0.0, 1.0), (0.3, 0.52), (0.62, 0.15), (1.0, 0.0)];
    let mut m = Mesh::default();
    m.colored_vertex(c, light(color, k));
    for (ri, (d, e)) in rings.iter().enumerate().skip(1) {
        for i in 0..SEG {
            let a = i as f32 / SEG as f32 * TAU;
            m.colored_vertex(c + vec2(a.cos() * r.x, a.sin() * r.y) * *d, light(color, k * e));
        }
        let base = 1 + (ri as u32 - 1) * SEG;
        for i in 0..SEG {
            let j = (i + 1) % SEG;
            if ri == 1 { m.add_triangle(0, base + i, base + j); }
            else { m.add_triangle(base - SEG + i, base + i, base + j); m.add_triangle(base - SEG + i, base + j, base - SEG + j); }
        }
    }
    p.add(m);
}
pub fn halo(p: &Painter, r: Rect, blur: f32, color: Color32, k: f32) {
    if k > 0.003 { p.add(RectShape::filled(r, CornerRadius::same(3), light(color, k)).with_blur_width(blur)); }
}
pub fn shadow(p: &Painter, r: Rect, blur: f32, k: f32) {
    p.add(RectShape::filled(r.translate(vec2(0.0, blur * 0.3)), CornerRadius::same(4), Color32::from_black_alpha((k * 255.0) as u8)).with_blur_width(blur));
}

/// A slab of brushed gunmetal with bevelled edges and a machined seam.
pub fn plate(p: &Painter, tex: &Tex, r: Rect, cuts: [f32; 4], hi: Color32, lo: Color32) {
    let pts = chamfer(r, cuts);
    p.add(fan(&pts, tex.steel.id(), |q| (pos2(q.x / 256.0, q.y / 128.0), mix(hi, lo, (q.y - r.top()) / r.height()))));
    bevel(p, &pts, 0.30, 0.65, 1.5);
}
/// Lit from above: edges facing up catch light, edges facing down go dark.
pub fn bevel(p: &Painter, pts: &[Pos2], hi: f32, lo: f32, w: f32) {
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        let n = (b - a).normalized();
        // Clockwise winding: a rightward edge faces up.
        let up = n.x * 0.9 - n.y * 0.45;
        let c = if up > 0.0 { light(Color32::from_rgb(200, 225, 180), hi * up) } else { Color32::from_black_alpha((lo * -up * 255.0) as u8) };
        p.line_segment([a, b], Stroke::new(w, c));
    }
}
/// Sunken well: dark fill, dark upper lip, lit lower lip.
pub fn well(p: &Painter, r: Rect, c: f32) {
    let pts = cut(r, c);
    grad(p, &pts, Color32::from_rgb(3, 5, 3), Color32::from_rgb(12, 19, 10));
    bevel(p, &pts, -0.0, -0.0, 0.0);
    outline(p, pts, Stroke::new(1.0, Color32::from_rgb(2, 3, 2)));
    p.line_segment([pos2(r.left() + 1.0, r.bottom()), pos2(r.right() - c, r.bottom())], Stroke::new(1.0, light(STENCIL, 0.22)));
}

/// Translucent ribbed green glass, the dashboard's basic surface.
pub fn glass(p: &Painter, r: Rect, cuts: [f32; 4], k: f32) {
    let pts = chamfer(r, cuts);
    grad(p, &pts, fade(Color32::from_rgb(30, 56, 14), 0.80 * k + 0.12), fade(Color32::from_rgb(8, 17, 5), 0.90));
    ribs(p, r.shrink2(vec2(cuts[0].max(cuts[3]).max(3.0), 3.0)), 5.0, 0.05 + 0.05 * k);
    outline(p, pts, Stroke::new(1.0, fade(ACID, 0.26 + 0.35 * k)));
    // Bright lip along the top edge.
    let y = r.top() + 0.5;
    let (a, b) = (r.left() + cuts[0], r.right() - cuts[1]);
    p.add(Shape::gradient_rect(Rect::from_min_max(pos2(a, y), pos2(a + (b - a) * 0.6, y + 1.5)), egui::Direction::LeftToRight, [light(ACID, 0.55 + 0.4 * k), light(ACID, 0.0)]));
}
pub fn ribs(p: &Painter, r: Rect, pitch: f32, k: f32) {
    let mut m = Mesh::default();
    let mut y = r.top() + pitch;
    while y < r.bottom() {
        m.add_colored_rect(Rect::from_min_max(pos2(r.left(), y), pos2(r.right(), y + 1.0)), light(ACID, k));
        y += pitch;
    }
    if !m.is_empty() { p.add(m); }
}

/// Diagonal warning stripes, clipped to `r`.
pub fn hazard(p: &Painter, r: Rect, w: f32, color: Color32) {
    let p = p.with_clip_rect(r.intersect(p.clip_rect()));
    p.rect_filled(r, 0.0, Color32::from_rgb(14, 13, 8));
    let h = r.height();
    let mut m = Mesh::default();
    let mut x = r.left() - h - w;
    while x < r.right() + w {
        let i = m.vertices.len() as u32;
        for q in [pos2(x, r.bottom()), pos2(x + h, r.top()), pos2(x + h + w, r.top()), pos2(x + w, r.bottom())] { m.colored_vertex(q, color); }
        m.add_triangle(i, i + 1, i + 2); m.add_triangle(i, i + 2, i + 3);
        x += w * 2.0;
    }
    p.add(m);
}
/// Indicator lamp in a metal bezel.
pub fn lamp(p: &Painter, c: Pos2, r: f32, color: Color32, on: f32) {
    p.circle_filled(c, r + 2.0, Color32::from_rgb(8, 10, 7));
    p.circle_stroke(c, r + 2.0, Stroke::new(1.0, Color32::from_rgb(88, 98, 82)));
    p.circle_filled(c, r, mix(mix(Color32::from_rgb(14, 16, 10), color, 0.16), color, on));
    glow(p, c, Vec2::splat(r * 3.4), color, on * 0.55);
    p.circle_filled(c - vec2(r * 0.25, r * 0.3), r * 0.35, light(Color32::WHITE, 0.14 + 0.5 * on));
}

pub fn arc(c: Pos2, r: f32, from: f32, to: f32) -> Vec<Pos2> {
    let n = ((to - from).abs() * r / 5.0).clamp(4.0, 72.0) as usize;
    (0..=n).map(|i| { let a = from + (to - from) * i as f32 / n as f32; c + vec2(a.cos(), a.sin()) * r }).collect()
}

/// The room behind everything: a dark reactor hall lit from its core.
pub fn backdrop(p: &Painter, r: Rect, core: Pos2, t: f32) {
    grad(p, &cut(r, 0.0), Color32::from_rgb(4, 10, 3), Color32::from_rgb(2, 5, 2));
    let reach = r.width().max(r.height());
    glow(p, core, Vec2::splat(reach * 0.75), Color32::from_rgb(64, 120, 12), 0.42 + 0.03 * (t * 0.9).sin());
    // Machined rings and radial ribs of the hall, brightest near the core.
    for (i, k) in [(0.17, 0.14), (0.23, 0.10), (0.36, 0.10), (0.385, 0.06), (0.55, 0.07), (0.72, 0.05)] {
        let rad = reach * i;
        let spin = t * 0.015 * if (i * 100.0) as i32 % 2 == 0 { 1.0 } else { -1.0 };
        for s in 0..6 {
            let a = spin + s as f32 * TAU / 6.0;
            p.line(arc(core, rad, a, a + TAU / 6.0 - 0.10), Stroke::new(reach * 0.0035, light(ACID, k)));
        }
    }
    for i in 0..36 {
        let a = i as f32 * TAU / 36.0 + 0.04;
        let d = vec2(a.cos(), a.sin());
        let long = i % 3 == 0;
        p.line_segment([core + d * reach * 0.39, core + d * reach * if long { 0.55 } else { 0.42 }], Stroke::new(if long { 3.0 } else { 1.5 }, light(ACID, if long { 0.055 } else { 0.07 })));
    }
}

/// The core: a slow molten blob in a cage. `heat` 0..1 is how awake it is.
pub fn core(p: &Painter, c: Pos2, r: f32, t: f32, heat: f32, tint: Color32) {
    glow(p, c, Vec2::splat(r * 2.1), tint, 0.16 + 0.34 * heat);
    // Cage
    for (k, a0) in [(1.0, 0.2), (1.0, 0.2 + TAU / 3.0), (1.0, 0.2 + TAU * 2.0 / 3.0)] {
        let a = a0 + t * 0.12;
        p.line(arc(c, r * 1.02 * k, a, a + 1.55), Stroke::new(r * 0.075, Color32::from_rgb(38, 46, 34)));
        p.line(arc(c, r * 1.05 * k, a + 0.03, a + 1.50), Stroke::new((r * 0.018).max(0.8), light(ACID_HOT, 0.38)));
        for e in [a, a + 1.55] {
            let d = vec2(e.cos(), e.sin());
            p.line_segment([c + d * r * 0.93, c + d * r * 1.12], Stroke::new(r * 0.07, Color32::from_rgb(70, 82, 60)));
        }
    }
    // Body: layered lobes, each hotter and smaller, drifting out of phase.
    const SEG: usize = 56;
    let layers = [(0.84, 0.05, 0.10), (0.74, 0.09, 0.30), (0.58, 0.13, 0.55), (0.40, 0.16, 0.85)];
    for (li, (size, wob, k)) in layers.into_iter().enumerate() {
        let ph = li as f32 * 1.7;
        let mut m = Mesh::default();
        let mid = c + vec2((t * 0.5 + ph).sin(), (t * 0.37 + ph).cos()) * r * 0.05 * li as f32;
        let hot = mix(mix(Color32::from_rgb(20, 46, 4), tint, k), Color32::WHITE, (k - 0.6).max(0.0) * 1.2 * heat);
        let lum = 0.35 + 0.65 * heat;
        m.colored_vertex(mid, light(hot, lum * (0.35 + 0.35 * k)));
        for i in 0..SEG {
            let a = i as f32 / SEG as f32 * TAU;
            let w = (a * 3.0 + t * 0.8 + ph).sin() * 0.5 + (a * 5.0 - t * 1.1 + ph * 2.0).sin() * 0.3 + (a * 2.0 + t * 0.43).cos() * 0.4;
            m.colored_vertex(mid + vec2(a.cos(), a.sin()) * r * size * (1.0 + wob * w), light(hot, lum * 0.30 * k + 0.05));
        }
        for i in 0..SEG as u32 { m.add_triangle(0, 1 + i, 1 + (i + 1) % SEG as u32); }
        p.add(m);
    }
    glow(p, c - vec2(r * 0.05, r * 0.05), Vec2::splat(r * 0.6), ACID_HOT, 0.30 + 0.45 * heat);
    // Glass over it.
    p.circle_stroke(c, r * 0.88, Stroke::new(1.0, light(tint, 0.35)));
    p.line(arc(c, r * 0.80, 3.6, 4.9), Stroke::new((r * 0.05).max(1.0), light(Color32::WHITE, 0.16)));
}

/// Lettering that emits light.
pub fn lit_text(p: &Painter, at: Pos2, al: egui::Align2, s: &str, f: egui::FontId, c: Color32) -> Rect {
    let r = al.anchor_size(at, p.layout_no_wrap(s.into(), f.clone(), c).size());
    glow(p, r.center(), vec2(r.width() * 0.62, r.height() * 1.3), c, 0.20);
    p.text(at, al, s, f, c)
}
/// Shortens `s` with an ellipsis until it fits, then paints it.
pub fn fit_text(p: &Painter, at: Pos2, al: egui::Align2, s: &str, f: egui::FontId, c: Color32, w: f32) -> Rect {
    let mut job = egui::text::LayoutJob::simple_singleline(s.into(), f, c);
    job.wrap = egui::text::TextWrapping { max_width: w, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    let g = p.layout_job(job);
    let r = al.anchor_size(at, g.size());
    p.galley(r.min, g, c);
    r
}
/// Largest size up to `max` at which every line of `s` fits `w`.
pub fn fit_size(p: &Painter, s: &str, max: f32, w: f32) -> f32 {
    let full = p.layout_no_wrap(s.into(), body(max), Color32::WHITE).size().x;
    if full > w { (max * w / full).max(11.0) } else { max }
}
pub fn frame_sel(p: &Painter, r: Rect, t: f32) {
    // Corner brackets that breathe around the selected control.
    let r = r.expand(3.0 + (t * 4.0).sin() * 0.7);
    halo(p, r, 12.0, ACID, 0.09);
    let l = (r.width().min(r.height()) * 0.3).clamp(5.0, 14.0);
    for (c, x, y) in [(r.left_top(), 1.0, 1.0), (r.right_top(), -1.0, 1.0), (r.left_bottom(), 1.0, -1.0), (r.right_bottom(), -1.0, -1.0)] {
        p.line(vec![c + vec2(l * x, 0.0), c, c + vec2(0.0, l * y)], Stroke::new(2.0, ACID_HOT));
    }
}
pub fn rect_line(p: &Painter, r: Rect, w: f32, c: Color32) { p.rect_stroke(r, 0.0, Stroke::new(w, c), StrokeKind::Inside); }
