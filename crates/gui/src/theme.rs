//! Palette, fonts and the egui style. Everything is lit by one acid-green source.
use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke, TextStyle, vec2};

pub const VOID: Color32 = Color32::from_rgb(3, 7, 3);
pub const DEEP: Color32 = Color32::from_rgb(9, 20, 7);
pub const ACID: Color32 = Color32::from_rgb(155, 240, 11);
pub const ACID_HOT: Color32 = Color32::from_rgb(222, 255, 150);
pub const MOSS: Color32 = Color32::from_rgb(70, 118, 20);
pub const AMBER: Color32 = Color32::from_rgb(255, 176, 32);
pub const RED: Color32 = Color32::from_rgb(255, 66, 36);
/// Body text.
pub const TEXT: Color32 = Color32::from_rgb(222, 240, 200);
/// Secondary text; still above 6:1 on the panels.
pub const DIM: Color32 = Color32::from_rgb(150, 182, 118);
/// Paint on gunmetal.
pub const STENCIL: Color32 = Color32::from_rgb(196, 204, 186);
pub const METAL_HI: Color32 = Color32::from_rgb(62, 70, 60);
pub const METAL_LO: Color32 = Color32::from_rgb(25, 30, 25);

pub fn display() -> FontFamily { FontFamily::Name("display".into()) }
/// Wide techno face, for titles and engraved captions.
pub fn wide(size: f32) -> FontId { FontId::new(size, display()) }
pub fn body(size: f32) -> FontId { FontId::new(size, FontFamily::Proportional) }

/// `c` at `k` opacity.
pub fn fade(c: Color32, k: f32) -> Color32 { c.gamma_multiply(k.clamp(0.0, 1.0)) }
/// `c` as pure light: adds to what is below and never darkens it.
pub fn light(c: Color32, k: f32) -> Color32 {
    let k = k.clamp(0.0, 1.0);
    let f = |v: u8| (v as f32 * k) as u8;
    Color32::from_rgba_premultiplied(f(c.r()), f(c.g()), f(c.b()), 0)
}
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 { a.lerp_to_gamma(b, t.clamp(0.0, 1.0)) }

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert("michroma".into(), FontData::from_static(include_bytes!("../assets/Michroma-Regular.ttf")).into());
    fonts.font_data.insert("opensans".into(), FontData::from_static(include_bytes!("../assets/OpenSans-CondensedSemiBold.ttf")).into());
    let prop = fonts.families.entry(FontFamily::Proportional).or_default();
    prop.insert(0, "opensans".into());
    let mut wide = prop.clone();
    wide.insert(0, "michroma".into());
    fonts.families.insert(display(), wide);
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Small, body(13.0)), (TextStyle::Body, body(15.0)), (TextStyle::Button, body(15.0)),
            (TextStyle::Heading, self::wide(15.0)), (TextStyle::Monospace, body(14.0)),
        ].into();
        s.spacing.item_spacing = vec2(7.0, 6.0);
        s.spacing.scroll.floating = false;
        s.spacing.scroll.bar_width = 7.0;
        s.spacing.scroll.foreground_color = false;
        s.interaction.selectable_labels = false;
        s.animation_time = 0.12;
        let v = &mut s.visuals;
        *v = egui::Visuals::dark();
        v.override_text_color = Some(TEXT);
        v.panel_fill = VOID;
        v.window_fill = DEEP;
        v.extreme_bg_color = Color32::from_rgb(4, 9, 3);
        v.window_stroke = Stroke::new(1.0, MOSS);
        v.selection.bg_fill = fade(ACID, 0.32);
        v.selection.stroke = Stroke::new(1.0, ACID);
        v.menu_corner_radius = CornerRadius::ZERO;
        v.window_corner_radius = CornerRadius::ZERO;
        for (w, fill, line) in [
            (&mut v.widgets.noninteractive, DEEP, MOSS), (&mut v.widgets.inactive, Color32::from_rgb(30, 52, 18), MOSS),
            (&mut v.widgets.hovered, Color32::from_rgb(56, 92, 26), ACID), (&mut v.widgets.active, MOSS, ACID_HOT),
            (&mut v.widgets.open, DEEP, ACID),
        ] {
            w.bg_fill = fill; w.weak_bg_fill = fill; w.corner_radius = CornerRadius::ZERO;
            w.bg_stroke = Stroke::new(1.0, line); w.fg_stroke = Stroke::new(1.0, TEXT); w.expansion = 0.0;
        }
        s.spacing.window_margin = Margin::same(12);
    });
}
