//! Windows builds only: version info and icon for the exe, plus one linker fix.
use std::{env, fs, path::{Path, PathBuf}, process::Command};

const ICON: &str = "../../packaging/icon.png";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={ICON}");
    if env::var("CARGO_CFG_WINDOWS").is_err() { return; }
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    if env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|e| e == "gnu") {
        // winapi (via vigem-client) asks for -lxinput, which zig's MinGW lacks. Only its
        // struct types are used, so an empty archive satisfies the linker.
        fs::write(out.join("libxinput.a"), "!<arch>\n").unwrap();
        println!("cargo:rustc-link-search=native={}", out.display());
        if let Err(e) = resource(&out) { println!("cargo:warning=no icon or version info in the exe: {e}"); }
    }
}

fn resource(out: &Path) -> Result<(), String> {
    let icon = match fs::read(ICON) {
        Ok(png) => { fs::write(out.join("icon.ico"), ico(&png)?).map_err(|e| e.to_string())?; "1 ICON \"icon.ico\"\n" }
        Err(_) => "",
    };
    let v = env::var("CARGO_PKG_VERSION").unwrap();
    let commas = format!("{},0", v.split('-').next().unwrap().replace('.', ","));
    let rc = format!(r#"{icon}1 VERSIONINFO
FILEVERSION {commas}
PRODUCTVERSION {commas}
FILEOS 0x40004
FILETYPE 1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "FileDescription", "VT-LINK controller mapper"
      VALUE "FileVersion", "{v}"
      VALUE "OriginalFilename", "vt-link.exe"
      VALUE "ProductName", "VT-LINK"
      VALUE "ProductVersion", "{v}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#);
    fs::write(out.join("app.rc"), rc).map_err(|e| e.to_string())?;
    // llvm-windres would otherwise look for a compiler just to run the preprocessor.
    let tools: [(&str, &[&str]); 2] = [("x86_64-w64-mingw32-windres", &[]), ("llvm-windres", &["--no-preprocess", "--target=x86_64-w64-mingw32"])];
    for (tool, args) in tools {
        let Ok(r) = Command::new(tool).args(args).args(["-O", "coff", "app.rc", "app-res.o"]).current_dir(out).output() else { continue };
        if !r.status.success() { return Err(format!("{tool}: {}", String::from_utf8_lossy(&r.stderr).replace('\n', " "))); }
        println!("cargo:rustc-link-arg-bins={}", out.join("app-res.o").display());
        return Ok(());
    }
    Err("no windres found".into())
}

/// Wraps a PNG of at most 256x256 as a single-image .ico file.
fn ico(png: &[u8]) -> Result<Vec<u8>, String> {
    if png.len() < 24 || !png.starts_with(b"\x89PNG\r\n\x1a\n") { return Err("icon.png is not a PNG".into()); }
    let side = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
    let (w, h) = (side(16), side(20));
    if !(1..=256).contains(&w) || !(1..=256).contains(&h) { return Err(format!("icon.png is {w}x{h}, the limit is 256x256")); }
    // Header, then one directory entry; a side of 256 is stored as 0. The data starts at byte 22.
    let mut o = vec![0, 0, 1, 0, 1, 0, w as u8, h as u8, 0, 0, 1, 0, 32, 0];
    o.extend((png.len() as u32).to_le_bytes());
    o.extend(22u32.to_le_bytes());
    o.extend(png);
    Ok(o)
}
