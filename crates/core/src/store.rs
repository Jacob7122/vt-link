//! Built-in presets plus user profiles and settings on disk.
use crate::{model::Calibration, profile::Profile};
use serde::{Deserialize, Serialize};
use std::{env, fs, io::Write, path::{Path, PathBuf}, sync::OnceLock};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings { pub active_profile: String, pub calibration: Calibration }

const PRESETS: &[(&str, &str)] = &[
    ("armored_core_vi.json", include_str!("../presets/armored_core_vi.json")),
    ("steel_battalion.json", include_str!("../presets/steel_battalion.json")),
    ("mech_sim.json", include_str!("../presets/mech_sim.json")),
    ("ace_flight.json", include_str!("../presets/ace_flight.json")),
    ("flight_sim.json", include_str!("../presets/flight_sim.json")),
    ("space_sim.json", include_str!("../presets/space_sim.json")),
    ("fps_gamepad.json", include_str!("../presets/fps_gamepad.json")),
    ("fps_keyboard_mouse.json", include_str!("../presets/fps_keyboard_mouse.json")),
    ("racing.json", include_str!("../presets/racing.json")),
    ("blank.json", include_str!("../presets/blank.json")),
];
const MAX_IMPORT: u64 = 4 << 20;

pub struct Store { pub dir: PathBuf }
impl Store {
    /// $XDG_CONFIG_HOME/vt-link or %APPDATA%\vt-link
    pub fn open() -> Self {
        let var = |k| env::var_os(k).map(PathBuf::from).filter(|p| p.is_absolute());
        let base = if cfg!(windows) { var("APPDATA") } else { var("XDG_CONFIG_HOME").or_else(|| Some(var("HOME")?.join(".config"))) };
        Self::at(base.unwrap_or_else(|| PathBuf::from(".")).join("vt-link"))
    }
    pub fn at(dir: PathBuf) -> Self { Self { dir } }

    pub fn builtins() -> Vec<Profile> {
        static CACHE: OnceLock<Vec<Profile>> = OnceLock::new();
        CACHE.get_or_init(|| PRESETS.iter().map(|(file, text)| {
            let p: Profile = serde_json::from_str(text).unwrap_or_else(|e| panic!("preset {file}: {e}"));
            Profile { builtin: true, ..p }
        }).collect()).clone()
    }
    /// Case is ignored, so a user profile cannot look like a built-in either.
    pub fn is_builtin(name: &str) -> bool { Self::builtins().iter().any(|p| p.name.to_lowercase() == name.trim().to_lowercase()) }

    /// Built-ins first, then user profiles by name. Broken files are skipped and reported.
    pub fn load_all(&self) -> (Vec<Profile>, Vec<String>) {
        let (user, errors) = self.scan();
        let mut user: Vec<Profile> = user.into_iter().map(|(_, p)| p).collect();
        user.sort_by_key(|p| (p.name.to_lowercase(), p.name.clone()));
        (Self::builtins().into_iter().chain(user).collect(), errors)
    }
    /// `wanted`, or "wanted (2)", "(3)"... if a built-in or user profile already has it.
    pub fn unique_name(&self, wanted: &str) -> String { free_name(wanted, &self.scan().0) }

    /// Overwrites a user profile of the same name; refuses built-in names.
    pub fn save(&self, p: &Profile) -> Result<(), String> {
        if p.name.trim().is_empty() { return Err("The profile needs a name.".into()); }
        if Self::is_builtin(&p.name) { return Err(format!("\"{}\" is a built-in preset. Save it under another name.", p.name)); }
        let known = self.scan().0.into_iter().find(|(_, q)| q.name == p.name).map(|(path, _)| path);
        write_atomic(&known.unwrap_or_else(|| self.profiles().join(file_name(&p.name))), &to_json(p)?)
    }
    pub fn delete(&self, name: &str) -> Result<(), String> {
        if Self::is_builtin(name) { return Err(format!("\"{name}\" is a built-in preset and cannot be deleted.")); }
        let (path, _) = self.scan().0.into_iter().find(|(_, p)| p.name == name).ok_or_else(|| format!("No saved profile called \"{name}\"."))?;
        fs::remove_file(&path).map_err(|e| fail(&path, e))
    }
    /// Copies a profile file into the store and returns it, renamed if the name is taken.
    pub fn import(&self, path: &Path) -> Result<Profile, String> {
        let mut p = read_profile(path)?;
        if p.name.trim().is_empty() { p.name = "Imported".into(); }
        p.name = self.unique_name(&p.name);
        self.save(&p)?;
        Ok(p)
    }
    pub fn export(&self, p: &Profile, path: &Path) -> Result<(), String> { write_atomic(path, &to_json(p)?) }

    pub fn load_settings(&self) -> Settings {
        fs::read_to_string(self.settings()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }
    pub fn save_settings(&self, s: &Settings) -> Result<(), String> {
        write_atomic(&self.settings(), &serde_json::to_string_pretty(s).map_err(|e| e.to_string())?)
    }

    fn profiles(&self) -> PathBuf { self.dir.join("profiles") }
    fn settings(&self) -> PathBuf { self.dir.join("settings.json") }

    /// User profiles with their files. A hand-copied file whose name is taken gets a free
    /// name here, so load, save and delete all agree on which file it is.
    fn scan(&self) -> (Vec<(PathBuf, Profile)>, Vec<String>) {
        let (mut found, mut errors) = (vec![], vec![]);
        let dir = self.profiles();
        let entries = match fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (found, errors),
            Err(e) => return (found, vec![fail(&dir, e)]),
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("json"))).collect();
        paths.sort();
        for path in paths {
            match read_profile(&path) {
                Ok(mut p) => { p.name = free_name(&p.name, &found); found.push((path, p)); }
                Err(e) => errors.push(e),
            }
        }
        (found, errors)
    }
}

fn fail(path: &Path, e: impl std::fmt::Display) -> String { format!("{}: {e}", path.display()) }

fn free_name(wanted: &str, user: &[(PathBuf, Profile)]) -> String {
    let wanted = if wanted.trim().is_empty() { "Unnamed" } else { wanted };
    let taken = |n: &str| Store::is_builtin(n) || user.iter().any(|(_, p)| p.name == n);
    if !taken(wanted) { return wanted.into(); }
    (2..).map(|n| format!("{wanted} ({n})")).find(|n| !taken(n)).unwrap()
}

/// Readable part plus a hash of the exact name: names that differ only in case or
/// punctuation get different files, and no name can leave the folder.
fn file_name(name: &str) -> String {
    let slug: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).take(40).collect();
    let hash = name.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    format!("{}-{hash:016x}.json", slug.trim_matches('-'))
}

/// JSON has no NaN or infinity: serde writes null, which would not load again.
fn to_json(p: &Profile) -> Result<String, String> {
    let text = serde_json::to_string_pretty(p).map_err(|e| e.to_string())?;
    serde_json::from_str::<Profile>(&text).map_err(|e| format!("\"{}\" contains an invalid value: {e}", p.name))?;
    Ok(text)
}

fn read_profile(path: &Path) -> Result<Profile, String> {
    if fs::metadata(path).map_err(|e| fail(path, e))?.len() > MAX_IMPORT { return Err(fail(path, "too large to be a profile")); }
    let text = fs::read_to_string(path).map_err(|e| fail(path, e))?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| fail(path, e))
}

fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let name = path.file_name().ok_or_else(|| fail(path, "not a file name"))?.to_string_lossy();
    // Same folder, because a rename cannot cross drives.
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let write = || -> std::io::Result<()> {
        fs::create_dir_all(dir)?;
        let mut f = fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    };
    write().map_err(|e| { let _ = fs::remove_file(&tmp); fail(path, e) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{engine::Engine, model::*, profile::*};
    use std::{collections::BTreeSet, time::Duration};

    struct Temp(Store);
    impl Temp {
        fn new(tag: &str) -> Self {
            let d = env::temp_dir().join(format!("vt-core-test-{}-{tag}", std::process::id()));
            let _ = fs::remove_dir_all(&d);
            Self(Store::at(d))
        }
    }
    impl Drop for Temp { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0.dir); } }
    fn named(name: &str) -> Profile { Profile { name: name.into(), ..Default::default() } }

    #[test]
    fn presets() {
        let all = Store::builtins();
        let names: BTreeSet<_> = all.iter().map(|p| p.name.to_lowercase()).collect();
        assert_eq!((all.len(), names.len()), (10, 10));
        for p in &all {
            let n = &p.name;
            assert!(p.builtin && ["FLIGHT", "FPS", "MECH", "RACING", "SPACE", "CUSTOM"].contains(&p.category.as_str()), "{n}");
            assert!(!p.description.is_empty() && p.lamp_brightness <= 15, "{n}");
            let back: Profile = serde_json::from_str(&serde_json::to_string(p).unwrap()).unwrap();
            assert_eq!(&Profile { builtin: true, ..back }, p);
            for t in &p.tuning {
                assert!((0.0..0.5).contains(&t.deadzone) && t.saturation > t.deadzone && t.saturation <= 1.0 && (0.5..=3.0).contains(&t.curve), "{n}");
                if let AxisStyle::Track { edge } = t.style { assert!((0.5..=1.0).contains(&edge), "{n}"); }
            }
            for (i, b) in p.bindings.iter().enumerate() {
                match b.source {
                    Source::Gear(g) => assert!(matches!(g, -2 | -1 | 1..=5), "{n}: {b:?}"),
                    Source::Tuner(t) => assert!(t < 16, "{n}: {b:?}"),
                    Source::AxisZone { axis, dir, threshold } => assert!(threshold > 0.05 && threshold < 1.0 && !(axis.is_pedal() && dir == Dir::Neg), "{n}: {b:?}"),
                    _ => {}
                }
                // The aiming stick stays where it is left: as a turn rate it would spin forever.
                if let Source::Axis(a @ (Axis::AimX | Axis::AimY)) = b.source {
                    let turns = matches!(b.target, Target::MouseX(_) | Target::MouseY(_) | Target::PadAxis { axis: PadAxis::RX | PadAxis::RY, .. });
                    assert!(!turns || matches!(p.tuning[a.index()].style, AxisStyle::Track { .. }), "{n}: {b:?}");
                }
                if let Mode::Turbo { hz } = b.mode { assert!(hz > 0.0 && hz <= 30.0, "{n}: {b:?}"); }
                if let Source::Button(x) = b.source {
                    // A flip switch held on would keep a game button pressed.
                    if x.is_toggle() { assert_eq!(b.mode, Mode::TapOnChange, "{n}: {b:?}"); }
                }
                assert!(!p.bindings[..i].contains(b), "{n}: duplicate {b:?}");
            }
            if n == "Blank" { assert!(p.bindings.is_empty()); continue; }
            if n == "Steel Battalion" { continue; } // The game's menus use the controller itself; see its own test.
            let hits = |ts: &[Target]| p.bindings.iter().any(|b| matches!(b.source, Source::Button(_)) && ts.contains(&b.target));
            use Target::{Key as K, PadButton as P};
            assert!(hits(&[P(PadButton::A), K(Key::Enter)]), "{n}: confirm");
            assert!(hits(&[P(PadButton::B), K(Key::Escape)]), "{n}: back");
            assert!(hits(&[P(PadButton::Start), K(Key::Escape)]), "{n}: pause");
        }
    }

    /// An emulator can only tell the controls apart if every one sends its own key.
    #[test]
    fn steel_battalion_covers_every_control_once() {
        let p = Store::builtins().into_iter().find(|p| p.name == "Steel Battalion").unwrap();
        for b in Button::ALL { assert_eq!(p.bindings.iter().filter(|x| x.source == Source::Button(*b)).count(), 1, "{b:?}"); }
        let keys: Vec<Key> = p.bindings.iter().filter_map(|b| if let Target::Key(k) = b.target { Some(k) } else { None }).collect();
        assert_eq!(keys.iter().collect::<std::collections::BTreeSet<_>>().len(), keys.len());
        // F keys, Esc and Alt are emulator or Windows shortcuts.
        assert!(!keys.iter().any(|k| (Key::F1..=Key::F12).contains(k) || matches!(k, Key::Escape | Key::LAlt | Key::RAlt)));
        assert_eq!((keys.len(), p.bindings.len()), (52, 54));
    }

    /// A pilot who touches nothing must not press anything, whatever the levers rest on.
    #[test]
    fn presets_are_silent_at_rest() {
        for p in Store::builtins() {
            for gear in [-2, -1, 0, 1, 5] {
                let mut e = Engine::new();
                let mut i = InputState { gear, tuner: 9, ..Default::default() };
                for b in Button::ALL.iter().filter(|b| b.is_toggle()) { i.set(*b, true); }
                let held = p.bindings.iter().any(|b| b.source == Source::Gear(gear) && b.mode == Mode::Hold);
                for _ in 0..50 {
                    let f = e.tick(&i, &p, Duration::from_millis(4));
                    assert!(held || f == OutputFrame::default(), "{} gear {gear}: {f:?}", p.name);
                }
            }
        }
    }

    #[test]
    fn save_load_delete() {
        let t = Temp::new("crud");
        let s = &t.0;
        assert_eq!((s.load_all().0.len(), s.load_all().1.len()), (10, 0));
        for n in ["zeta", "Foo", "foo", "a/b", "a\\b", "../../evil", "CON", "", " "] {
            assert_eq!(s.save(&named(n)).is_ok(), !n.trim().is_empty(), "{n:?}");
        }
        assert_eq!(fs::read_dir(&s.dir).unwrap().count(), 1);
        assert_eq!(fs::read_dir(s.profiles()).unwrap().count(), 7, "one file each, no temp files left");
        s.save(&Profile { lamp_brightness: 3, ..named("Foo") }).unwrap();
        let (all, errors) = s.load_all();
        assert!(errors.is_empty() && all.len() == 17 && all[..10].iter().all(|p| p.builtin) && all[10..].iter().all(|p| !p.builtin));
        assert_eq!(all.iter().find(|p| p.name == "Foo").unwrap().lamp_brightness, 3);
        assert_eq!(all.last().unwrap().name, "zeta");
        s.delete("Foo").unwrap();
        assert!(s.delete("Foo").is_err() && s.load_all().0.iter().any(|p| p.name == "foo"));
    }

    #[test]
    fn builtins_are_protected() {
        let t = Temp::new("builtin");
        let s = &t.0;
        assert!(s.save(&named("Racing")).is_err() && s.save(&named("racing ")).is_err() && s.delete("Racing").is_err());
        fs::create_dir_all(s.profiles()).unwrap();
        fs::write(s.profiles().join("mine.json"), r#"{"name":"Racing"}"#).unwrap();
        fs::write(s.profiles().join("broken.json"), "{").unwrap();
        let (all, errors) = s.load_all();
        assert_eq!((all.last().unwrap().name.as_str(), errors.len()), ("Racing (2)", 1));
        s.save(all.last().unwrap()).unwrap();
        assert_eq!(fs::read_dir(s.profiles()).unwrap().count(), 2, "saved back into the same file");
        s.delete("Racing (2)").unwrap();
        assert_eq!(s.load_all().0.len(), 10);
    }

    #[test]
    fn import_export_settings() {
        let t = Temp::new("io");
        let s = &t.0;
        let out = s.dir.join("share/ac6.json");
        s.export(&Store::builtins()[0], &out).unwrap();
        let p = s.import(&out).unwrap();
        assert_eq!((p.name.as_str(), p.builtin), ("Armored Core VI (2)", false));
        assert_eq!(s.import(&out).unwrap().name, "Armored Core VI (3)");
        assert_eq!(p.bindings, Store::builtins()[0].bindings);
        assert!(s.import(&s.dir.join("nope.json")).is_err());
        let mut bad = named("bad");
        bad.tuning[0].curve = f32::NAN;
        assert!(s.save(&bad).is_err());

        assert_eq!(s.load_settings().active_profile, "");
        let mut set = Settings { active_profile: "Foo".into(), ..Default::default() };
        set.calibration.axes[0].center = 30000;
        s.save_settings(&set).unwrap();
        let got = s.load_settings();
        assert_eq!((got.active_profile, got.calibration), (set.active_profile, set.calibration));
        fs::write(s.settings(), "garbage").unwrap();
        assert_eq!(s.load_settings().active_profile, "");
    }
}
