//! Profile library: browse by category, activate, copy, rename, import, export.
use crate::{app::{Ask, VtApp}, art, edit::*, theme::*, widgets::*};
use eframe::egui::{self, Align2, Color32, CursorIcon, Rect, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use std::path::{Path, PathBuf};
use vt_core::{profile::*, store::Store};

const CATS: [&str; 6] = ["MECH", "FLIGHT", "SPACE", "FPS", "RACING", "CUSTOM"];

pub(crate) struct ProfView {
    /// Highlighted entry; not necessarily the active one.
    pub cursor: String,
    cat: Option<&'static str>,
    rename: Option<String>,
    path: String,
}
impl ProfView { pub fn new(name: &str) -> Self { Self { cursor: name.into(), cat: None, rename: None, path: String::new() } } }

/// `~/x` works, quotes from a copied path are dropped.
fn clean_path(s: &str) -> PathBuf {
    let s = s.trim().trim_matches(['"', '\'']);
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    match (s.strip_prefix("~/"), home) { (Some(rest), Some(h)) => Path::new(&h).join(rest), _ => s.into() }
}

impl VtApp {
    pub(crate) fn delete(&mut self, name: &str) {
        if self.report(self.store.delete(name)).is_none() { return; }
        self.deck.remove(name);
        // Never keep running a profile that no longer exists.
        if self.deck.base() == name { self.deck.revert(); }
        self.prof.cursor = self.deck.work.name.clone();
        self.persist();
        self.info(format!("Deleted {name}"));
    }
    /// Saves `p` as a new library entry and highlights it.
    fn store_new(&mut self, p: Profile) {
        if self.report(self.store.save(&p)).is_none() { return; }
        self.prof.cursor = p.name.clone();
        self.info(format!("Created {}", p.name));
        self.deck.put(p);
    }
    pub(crate) fn rename(&mut self, old: &str, new: &str) {
        let new = new.trim();
        if new == old { return; }
        if new.is_empty() { return self.error("A profile needs a name."); }
        if Store::is_builtin(new) || self.deck.library.iter().any(|p| p.name.eq_ignore_ascii_case(new) && p.name != old) { return self.error(format!("\"{new}\" is already taken.")); }
        let Some(p) = self.deck.find(old).cloned() else { return };
        let p = Profile { name: new.into(), ..p };
        if self.report(self.store.save(&p)).is_none() { return; }
        self.report(self.store.delete(old));
        self.deck.renamed(old, p);
        self.prof.cursor = new.into();
        self.persist();
    }

    pub(crate) fn profiles(&mut self, ui: &mut Ui, r: Rect) {
        let left = r.with_max_x(r.left() + 296.0);
        let right = r.with_min_x(r.right() - (r.width() * 0.30).clamp(330.0, 420.0));
        self.menu(ui, left);
        self.list(ui, Rect::from_min_max(pos2(left.right() + 8.0, r.top()), pos2(right.left() - 13.0, r.bottom())));
        self.detail(ui, right);
    }

    /// The core with its category arms.
    fn menu(&mut self, ui: &mut Ui, r: Rect) {
        let rad = (r.height() * 0.155).clamp(72.0, 104.0);
        let c = pos2(r.left() + rad * 1.18, r.top() + rad * 1.2);
        art::core(ui.painter(), c, rad, self.t, 1.0, ACID);
        let top = c.y + rad * 1.32;
        let p = ui.painter();
        p.text(pos2(r.left() + 6.0, top), Align2::LEFT_CENTER, "ACTIVE", wide(10.0), DIM);
        art::fit_text(p, pos2(r.left() + 6.0, top + 19.0), Align2::LEFT_CENTER, &self.deck.work.name, body(19.0), ACID_HOT, r.width() - 12.0);
        let n = CATS.len() as f32 + 1.0;
        let h = ((r.bottom() - top - 44.0) / n).min(48.0);
        for (i, cat) in std::iter::once(None).chain(CATS.map(Some)).enumerate() {
            let on = self.prof.cat == cat;
            let name = cat.unwrap_or("ALL PROFILES");
            let count = self.deck.library.iter().filter(|p| cat.is_none_or(|c| p.category == c)).count();
            let b = Rect::from_min_size(pos2(r.left(), top + 42.0 + i as f32 * h), vec2(r.width() - if on { 0.0 } else { 16.0 }, h - 6.0));
            let resp = ui.interact(b, egui::Id::unique(("cat", name)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            resp.widget_info(|| WidgetInfo::selected(Role::Tab, true, on, name));
            if resp.clicked() { self.prof.cat = cat; }
            let k = ui.ctx().animate_bool(resp.id, on).max(0.4 * ui.ctx().animate_bool(resp.id.with("h"), resp.hovered()));
            let p = ui.painter();
            art::halo(p, b, 18.0, ACID, 0.22 * k);
            art::glass(p, b, [0.0, 0.0, 14.0, 0.0], k);
            p.rect_filled(b.with_max_x(b.left() + 4.0), 0.0, mix(MOSS, ACID, k));
            p.text(b.left_center() + vec2(18.0, 0.0), Align2::LEFT_CENTER, name, wide(12.0), mix(TEXT, ACID_HOT, k));
            p.text(b.right_center() - vec2(16.0, 0.0), Align2::RIGHT_CENTER, count.to_string(), body(16.0), if count > 0 { ACID } else { MOSS });
        }
    }

    fn list(&mut self, ui: &mut Ui, r: Rect) {
        panel(ui, r, self.prof.cat.unwrap_or("All profiles"), |ui| {
            let foot = 34.0;
            let a = ui.available_rect_before_wrap();
            at(ui, a.with_max_y(a.bottom() - foot - 6.0), |ui| scroll(ui, "lib", |ui| {
                let items: Vec<Profile> = self.deck.library.iter().filter(|p| self.prof.cat.is_none_or(|c| p.category == c)).cloned().collect();
                if items.is_empty() { para(ui, "Nothing in this category yet.", DIM); }
                for q in items {
                    let (b, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::click());
                    let cur = self.prof.cursor == q.name;
                    let live = self.deck.base() == q.name;
                    resp.widget_info(|| WidgetInfo::selected(Role::ListItem, true, cur, &q.name));
                    if resp.clicked() { self.prof.cursor = q.name.clone(); self.prof.rename = None; }
                    if resp.double_clicked() { self.activate(&q.name); }
                    let p = ui.painter();
                    art::glass(p, b, [10.0, 0.0, 10.0, 0.0], if cur { 1.0 } else if resp.hovered() { 0.5 } else { 0.12 });
                    if cur { art::halo(p, b, 14.0, ACID, 0.10); }
                    art::lamp(p, b.left_center() + vec2(20.0, 0.0), 6.0, ACID, if live { 1.0 } else { 0.0 });
                    let t = p.text(b.right_top() + vec2(-12.0, 11.0), Align2::RIGHT_TOP, if q.builtin { "PRESET" } else { "YOURS" }, body(13.0), if q.builtin { DIM } else { AMBER });
                    let x = b.left() + 40.0;
                    art::fit_text(p, pos2(x, b.top() + 19.0), Align2::LEFT_CENTER, &q.name, body(18.0), if cur { ACID_HOT } else { TEXT }, t.left() - x - 8.0);
                    let sub = if q.description.is_empty() { format!("{} bindings", q.bindings.len()) } else { q.description.clone() };
                    art::fit_text(p, pos2(x, b.bottom() - 17.0), Align2::LEFT_CENTER, &sub, body(14.0), if cur { TEXT } else { DIM }, b.right() - x - 14.0);
                    resp.on_hover_cursor(CursorIcon::PointingHand);
                }
            }));
            at(ui, a.with_min_y(a.bottom() - foot), |ui| ui.horizontal(|ui| {
                if btn(ui, "+ New", Kind::Go).clicked() {
                    let p = Profile { name: self.deck.unique("New Profile"), ..Default::default() };
                    self.store_new(p);
                }
                let w = (ui.available_width() - 156.0).max(90.0);
                field(ui, &mut self.prof.path, "File path to import or export", w);
                let ok = !self.prof.path.trim().is_empty();
                ui.add_enabled_ui(ok, |ui| {
                    if btn_w(ui, "Import", Kind::Plain, 70.0).clicked() && let Some(p) = self.report(self.store.import(&clean_path(&self.prof.path))) {
                        self.info(format!("Imported {}", p.name));
                        self.prof.cursor = p.name.clone();
                        self.prof.cat = None;
                        self.deck.put(p);
                    }
                    if btn_w(ui, "Export", Kind::Plain, 70.0).clicked() && let Some(p) = self.shown() {
                        let mut path = clean_path(&self.prof.path);
                        if path.is_dir() { path.push(format!("{}.json", p.name.replace(['/', '\\', ':'], "-"))); }
                        // Exporting never replaces a file the user did not expect.
                        if path.exists() { self.error(format!("{} already exists. Pick another file name.", path.display())); }
                        else if self.report(self.store.export(&p, &path)).is_some() { self.info(format!("Exported {} to {}", p.name, path.display())); }
                    }
                });
            }));
        });
    }
    /// The highlighted profile, with live edits if it is the active one.
    fn shown(&self) -> Option<Profile> {
        if self.prof.cursor == self.deck.work.name { return Some(self.deck.work.clone()); }
        self.deck.find(&self.prof.cursor).cloned()
    }

    fn detail(&mut self, ui: &mut Ui, r: Rect) {
        panel(ui, r, "Profile sheet", |ui| {
            let Some(q) = self.shown() else { para(ui, "Pick a profile from the list.", DIM); return };
            let live = q.name == self.deck.work.name;
            let on_disk = self.deck.find(&q.name).is_some();
            let w = ui.available_width();
            if let Some(mut s) = self.prof.rename.take() {
                let r = field(ui, &mut s, "Profile name", w);
                r.request_focus();
                let (mut ok, mut no) = (ui.input(|i| i.key_pressed(egui::Key::Enter)), ui.input(|i| i.key_pressed(egui::Key::Escape)));
                ui.horizontal(|ui| { ok |= btn(ui, "Rename", Kind::Go).clicked(); no |= btn(ui, "Cancel", Kind::Plain).clicked(); });
                if ok { self.rename(&q.name, &s); } else if !no { self.prof.rename = Some(s); }
            } else { ui.add(egui::Label::new(egui::RichText::new(&q.name).size(22.0).color(ACID_HOT)).wrap()); }
            ui.horizontal(|ui| {
                for (s, c) in [(q.category.as_str(), ACID), (if q.builtin { "PRESET, READ-ONLY" } else { "YOURS" }, if q.builtin { DIM } else { AMBER })] {
                    let g = ui.painter().layout_no_wrap(s.into(), body(13.0), c);
                    let (r, _) = ui.allocate_exact_size(g.size() + vec2(16.0, 6.0), Sense::hover());
                    art::outline(ui.painter(), art::cut(r, 5.0), Stroke::new(1.0, fade(c, 0.7)));
                    ui.painter().galley(r.min + vec2(8.0, 3.0), g, c);
                }
            });
            ui.add_space(4.0);
            let half = (w - 7.0) / 2.0;
            ui.horizontal(|ui| {
                if live { ui.add_enabled_ui(false, |ui| btn_w(ui, "Active", Kind::Plain, half)); }
                else if btn_w(ui, "Activate", Kind::Go, half).clicked() { self.activate(&q.name); }
                if btn_w(ui, "Duplicate", Kind::Plain, half).clicked() { let c = self.deck.duplicate(&q); self.store_new(c); }
            });
            if !q.builtin && on_disk && self.prof.rename.is_none() {
                ui.horizontal(|ui| {
                    if btn_w(ui, "Rename", Kind::Plain, half).clicked() { self.prof.rename = Some(q.name.clone()); }
                    if btn_w(ui, "Delete", Kind::Danger, half).clicked() { self.ask = Some(Ask::Delete(q.name.clone())); }
                });
            }
            ui.add_space(4.0);
            scroll(ui, "sheet", |ui| {
                // Text and category of your own active profile are editable in place.
                if live && !q.builtin {
                    let mut p = q.clone();
                    field(ui, &mut p.description, "Description", ui.available_width());
                    let opts: Vec<(&str, &str)> = CATS.iter().map(|c| (*c, *c)).collect();
                    let mut cat = CATS.iter().copied().find(|c| *c == p.category).unwrap_or("CUSTOM");
                    if seg(ui, &mut cat, &opts, |_| false) { p.category = cat.into(); }
                    if p != q { self.deck.commit(p); }
                } else { para(ui, if q.description.is_empty() { "No description." } else { &q.description }, TEXT); }
                if q.builtin { para(ui, "Editing a preset makes your own copy. The preset stays as it is.", DIM); }
                ui.add_space(4.0);
                caption(ui, &format!("{} bindings", q.bindings.len()));
                ui.spacing_mut().item_spacing.y = 1.0;
                for (i, b) in q.bindings.iter().enumerate() {
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
                    let p = ui.painter();
                    if i % 2 == 0 { p.rect_filled(r, 0.0, Color32::from_rgba_unmultiplied(155, 240, 11, 9)); }
                    let half = r.width() * 0.54;
                    art::fit_text(p, r.left_center() + vec2(4.0, 0.0), Align2::LEFT_CENTER, &source_line(&b.source), body(14.0), DIM, half - 8.0);
                    art::fit_text(p, pos2(r.left() + half, r.center().y), Align2::LEFT_CENTER, &long(&b.target), body(14.0), TEXT, r.width() - half - 4.0);
                }
            });
        });
    }
}
fn source_line(s: &Source) -> String {
    match s {
        Source::Button(b) => b.label().into(), Source::Axis(a) => axis_name(*a).into(),
        Source::AxisZone { axis, dir, .. } => format!("{} {}", axis_name(*axis), zone_name(*axis, *dir).to_lowercase()),
        Source::Gear(g) => Sel::Gear(*g).title(), Source::GearShift(d) => Sel::Shift(*d).title(),
        Source::Tuner(n) => Sel::Tuner(*n).title(), Source::TunerStep(d) => Sel::Dial(*d).title(),
    }
}
