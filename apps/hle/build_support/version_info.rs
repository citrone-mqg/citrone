//! What Windows shows of the program (its Properties, Task Manager): the name Citrone and the release's
//! version (`HLE_RELEASE_VERSION` where the build sets it, else the number in the repository's VERSION file).
//! The file stays `hle.exe`: the graphics drivers keep their shader caches and profiles by that name.
//! Compiled by the Windows SDK's `rc.exe`; without it a warning, and the program has no such information.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The SDK's `rc.exe` for this PC: in the Windows SDK `WindowsSdkDir` names (the one `scripts\tools.ps1` got, or a
/// developer prompt's), else in `Windows Kits\10`.
fn rc_exe() -> Option<PathBuf> {
    println!("cargo:rerun-if-env-changed=WindowsSdkDir");
    let named = std::env::var_os("WindowsSdkDir").map(PathBuf::from);
    let usual = std::env::var_os("ProgramFiles(x86)").map(|p| PathBuf::from(p).join("Windows Kits").join("10"));
    named.into_iter().chain(usual).find_map(|kit| rc_in(&kit.join("bin")))
}

/// The highest version in an SDK's `bin` that has an `rc.exe`.
fn rc_in(root: &Path) -> Option<PathBuf> {
    std::fs::read_dir(root)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let version: Vec<u32> = name.split('.').map(|p| p.parse().ok()).collect::<Option<_>>()?;
            let rc = e.path().join("x64").join("rc.exe");
            rc.is_file().then_some((version, rc))
        })
        .max()
        .map(|(_, rc)| rc)
}

/// The four numbers Windows keeps of a version: `1.0.0` -> 1, 0, 0, 0.
fn numbers(version: &str) -> [u16; 4] {
    let mut n = [0; 4];
    for (slot, part) in n.iter_mut().zip(version.split(['.', '-', '+'])) {
        *slot = part.parse().unwrap_or(0);
    }
    n
}

fn text(version: &str) -> String {
    let [a, b, c, d] = numbers(version);
    let strings: String = [
        ("CompanyName", "Citrone"),
        ("FileDescription", "Citrone"),
        ("FileVersion", version),
        ("InternalName", "hle"),
        ("LegalCopyright", "GPL-3.0-or-later"),
        ("OriginalFilename", "hle.exe"),
        ("ProductName", "Citrone"),
        ("ProductVersion", version),
    ]
    .iter()
    .map(|(key, value)| format!("VALUE \"{key}\", \"{value}\"\n"))
    .collect();
    // VOS_NT_WINDOWS32 0x40004, VFT_APP 1; language 0x409 (English, US) in Unicode (1200).
    format!(
        "1 VERSIONINFO\nFILEVERSION {a},{b},{c},{d}\nPRODUCTVERSION {a},{b},{c},{d}\nFILEFLAGSMASK 0x3F\nFILEFLAGS 0x0\n\
         FILEOS 0x40004\nFILETYPE 0x1\nFILESUBTYPE 0x0\nBEGIN\nBLOCK \"StringFileInfo\"\nBEGIN\nBLOCK \"040904B0\"\nBEGIN\n\
         {strings}END\nEND\nBLOCK \"VarFileInfo\"\nBEGIN\nVALUE \"Translation\", 0x409, 1200\nEND\nEND\n"
    )
}

/// Compiles the version information and links it into the program.
pub fn add() {
    println!("cargo:rerun-if-env-changed=HLE_RELEASE_VERSION");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let version = std::env::var("HLE_RELEASE_VERSION").ok().map(|v| v.trim().to_owned());
    // A release's number only: digits and dots, so nothing else reaches the .rc file.
    let version = version.filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit() || b == b'.'));
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("VERSION");
    println!("cargo:rerun-if-changed={}", file.display());
    let version = version.unwrap_or_else(|| std::fs::read_to_string(&file).map_or_else(|_| "0.0.0".to_owned(), |t| t.trim().to_owned()));
    let Some(rc) = rc_exe() else {
        println!("cargo:warning=no rc.exe of the Windows SDK found: hle.exe is built without its version information");
        return;
    };
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    let (source, compiled) = (out.join("version.rc"), out.join("version.res"));
    std::fs::write(&source, text(&version)).unwrap_or_else(|e| panic!("{} not written: {e}", source.display()));
    match Command::new(&rc).arg("/nologo").arg("/fo").arg(&compiled).arg(&source).status() {
        Ok(s) if s.success() => println!("cargo:rustc-link-arg-bins={}", compiled.display()),
        Ok(s) => println!("cargo:warning={} ended with {s}: hle.exe is built without its version information", rc.display()),
        Err(e) => println!("cargo:warning={} did not start ({e}): hle.exe is built without its version information", rc.display()),
    }
}
