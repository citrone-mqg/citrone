//! What goes with an update: the version before kept and put back, a version not to offer again, a copy of
//! the saves made before anything is replaced, and why an update did not work in plain words. The update
//! itself is `launcher.ps1 -Update` (`-Rollback` for the way back), started by `window.rs`.
//!
//! The version before is kept by `launcher.ps1`, one only, with `previous.json` beside its files (their
//! sizes and SHA-256): in `.previous` of a ready-made copy, in `target\previous` of a Git copy, where the
//! commit gives back the rest.

use std::fs;
use std::path::{Path, PathBuf};

use crate::care::{self, Json};
use crate::window::{args, game_settings_file, local_dir, local_time, paths};
use crate::{COMMIT, json_str, json_string_field};

/// The page's messages that are this module's; true when `name` was one.
pub(crate) fn message(name: &str, data: &[&str]) -> bool {
    match name {
        "skipVersion" => {
            let version: String = data.first().copied().unwrap_or("").trim().chars().filter(|c| !c.is_control()).take(80).collect();
            care::keep(SKIPPED, &version);
        }
        "rollback" => {
            if args().shot.is_none() {
                crate::window::update_now(false, true);
            }
        }
        _ => return false,
    }
    true
}

/// The version not to offer again, as `launcher-care.txt` keeps it.
const SKIPPED: &str = "SkippedVersion";

/// The version before this one, still here.
#[derive(Debug, PartialEq)]
struct Previous {
    version: String,
    /// When it was replaced, in Unix seconds.
    when: u64,
}

/// The version of a ready-made copy (its release.json); None for a Git copy.
fn release_version(repo: &Path) -> Option<String> {
    json_string_field(&fs::read_to_string(repo.join("release.json")).ok()?, "version")
}

/// The version before in `repo`, when it can be put back: its files are all there and, in a Git copy, this
/// program (made from `commit`) is the one that took its place.
fn previous(repo: &Path, commit: &str) -> Option<Previous> {
    let now = release_version(repo);
    let dir = match now {
        Some(_) => repo.join(".previous"),
        None => repo.join("target").join("previous"),
    };
    let text = fs::read_to_string(dir.join("previous.json")).ok()?;
    let j = Json::read(text.trim_start_matches('\u{feff}').trim())?;
    let word = |k: &str| j.get(k).and_then(Json::text).unwrap_or("").to_owned();
    let version = word("version");
    let other = match &now {
        Some(now) => version != *now,
        None => word("to") == commit,
    };
    let Some(Json::List(files)) = j.get("files") else { return None };
    let whole = !files.is_empty()
        && files.iter().all(|f| {
            let (path, bytes) = (f.get("path").and_then(Json::text), f.get("bytes").and_then(Json::number));
            path.zip(bytes).is_some_and(|(p, b)| fs::metadata(dir.join(p)).is_ok_and(|m| m.is_file() && m.len() as f64 == b))
        });
    let when = j.get("when").and_then(Json::number).unwrap_or(0.0) as u64;
    (other && whole && !version.is_empty()).then_some(Previous { version, when })
}

/// `"previous":...,"skipped":...` of the page's `init`.
pub(crate) fn init_fields() -> String {
    let before = paths().repo.as_deref().and_then(|r| previous(r, COMMIT));
    let before = before.map_or("null".to_owned(), |p| format!(r#"{{"version":{},"when":{}}}"#, json_str(&p.version), p.when));
    format!(r#""previous":{before},"skipped":{}"#, json_str(&care::kept(SKIPPED).unwrap_or_default()))
}

/// The version that is left when going back: not offered again by itself (the page has Offer it again).
pub(crate) fn leaving() -> String {
    paths().repo.as_deref().and_then(release_version).unwrap_or_else(|| COMMIT.to_owned())
}

pub(crate) fn skip(version: &str) {
    care::keep(SKIPPED, version);
}

/// `launcher.ps1 -UpdateCheck`'s answer with what this program adds to it.
pub(crate) fn facts(j: &str) -> String {
    match (saves_here(), j.strip_prefix('{')) {
        (Ok(Some(_)), Some(rest)) if !rest.trim_start().starts_with('}') => format!(r#"{{"copiesSaves":true,{rest}"#),
        _ => j.to_owned(),
    }
}

/// The data folder and the title of the saves the next start uses; None when there are none yet.
fn saves_here() -> Result<Option<(PathBuf, String)>, String> {
    // (A folder of the player's own that is not there now, a drive taken out, is an error: not "no saves".)
    let file = game_settings_file()?;
    let place = || Some((file.parent()?.parent()?.to_path_buf(), file.parent()?.file_name()?.to_str()?.to_owned()));
    Ok(place().filter(|(data, title)| data.join(title).join("saves").is_dir()))
}

/// The name of a copy made before an update ends so (`saves.rs` and the page know it by it).
const BEFORE: &str = "-before-update";

/// Copies the saves before an update; no second copy when they are the same as the newest of these.
pub(crate) fn copy_saves() -> Result<(), String> {
    let Some((data, title)) = saves_here()? else { return Ok(()) };
    copy_before(&data, &title, &crate::saves::backups(&local_dir()), &local_time(true))
}

fn copy_before(data: &Path, title: &str, backups: &Path, stamp: &str) -> Result<(), String> {
    let mut had: Vec<PathBuf> = fs::read_dir(backups)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(BEFORE))
        .map(|e| e.path())
        .collect();
    // The name is the time.
    had.sort();
    if had.last().is_some_and(|b| crate::saves::same_as_backup(data, title, b)) {
        return Ok(());
    }
    crate::saves::back_up(data, title, backups, &format!("{stamp}{BEFORE}")).map(|_| ())
}

/// What the page is told when the saves could not be copied: nothing was started.
pub(crate) const NO_COPY: &str =
    r#"{"text":"Your saves could not be copied first, so nothing was changed.","fix":"Make sure the disk has room, then try again."}"#;

/// Why an update did not work, for the page: the kind `launcher.ps1` gave it (`why` of its state), or what
/// its lines say; `null` when neither tells.
pub(crate) fn why(state: &str, lines: &[String]) -> String {
    let kind = json_string_field(state, "why").unwrap_or_default();
    let kind = match kind.as_str() {
        "" | "build" => from_lines(lines).unwrap_or(&kind),
        k => k,
    };
    let (text, fix) = match kind {
        "game" => ("The game is open.", "Close it, then try again."),
        "lock" => ("Another build is running on this PC.", "Try again when it ends."),
        "needs" => ("This folder cannot be updated in place.", "The list below says what to do."),
        "changed" => ("Files of the program were changed by hand.", "Put them back, then try again."),
        "own" => ("This copy has changes of its own, so it cannot move forward.", "Get a fresh copy: your saves are kept apart from it."),
        "network" => ("The download did not work.", "Check the internet connection, then try again."),
        "disk" => ("There is too little room on the disk.", "Make some room (3 GB is enough), then try again."),
        "denied" => ("Windows did not let the program change its files.", "Check that its folder is not read-only, then try again."),
        "inuse" => ("A file is in use by another program.", "Close what uses it, then try again."),
        "virus" => ("The antivirus stopped one of the new files.", "Its history says which one and why."),
        "checksum" => ("The download came damaged.", "Try again."),
        "policy" => (
            "Smart App Control, in this Windows, stopped a program that was just built.",
            "Citrone is built on this PC, so it needs it off: Windows Security, App & browser control.",
        ),
        "memory" => ("The PC ran out of memory while building.", "Close other programs, then try again."),
        "gone" => ("The files of the version before are not whole any more.", "Stay on this one: the next update will come as usual."),
        "moved" => ("The files are not the ones that update left.", "Stay on this one: the next update will come as usual."),
        "build" => ("The build did not work.", "Details has the errors. If it stops there again, send the logs."),
        _ => return "null".to_owned(),
    };
    format!(r#"{{"text":{},"fix":{}}}"#, json_str(text), json_str(fix))
}

/// The kind of a failure by what the tools wrote: Windows' own error numbers, the same in every language.
fn from_lines(lines: &[String]) -> Option<&'static str> {
    const SIGNS: [(&str, &str); 12] = [
        ("(os error 4551)", "policy"),
        ("(os error 112)", "disk"),
        ("(os error 39)", "disk"),
        ("LNK1180", "disk"),
        ("(os error 225)", "virus"),
        ("(os error 226)", "virus"),
        ("(os error 1455)", "memory"),
        ("LNK1102", "memory"),
        ("(os error 32)", "inuse"),
        ("LNK1104", "inuse"),
        ("(os error 5)", "denied"),
        ("Could not resolve host", "network"),
    ];
    SIGNS.iter().find(|(sign, _)| lines.iter().any(|l| l.contains(sign))).map(|s| s.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hle-updates-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_version_before_is_offered_only_when_it_can_be_put_back() {
        const COMMIT: &str = "b111111111111111111111111111111111111111";
        let dir = folder("previous");
        let kept = dir.join("target").join("previous");
        fs::create_dir_all(kept.join("files")).unwrap();
        fs::write(kept.join("files").join("hle.exe"), b"12345").unwrap();
        let said = |to: &str, bytes: u32| {
            format!(r#"{{"version":"a2222222","when":1798700000,"head":"a2","to":"{to}","files":[{{"path":"files\\hle.exe","bytes":{bytes},"sha256":"00"}}]}}"#)
        };
        assert_eq!(previous(&dir, COMMIT), None);
        fs::write(kept.join("previous.json"), said(COMMIT, 5)).unwrap();
        assert_eq!(previous(&dir, COMMIT), Some(Previous { version: "a2222222".to_owned(), when: 1_798_700_000 }));
        // Another program than the one that update made; a file cut short; one gone.
        fs::write(kept.join("previous.json"), said("c3", 5)).unwrap();
        assert_eq!(previous(&dir, COMMIT), None);
        fs::write(kept.join("previous.json"), said(COMMIT, 6)).unwrap();
        assert_eq!(previous(&dir, COMMIT), None);
        fs::write(kept.join("previous.json"), said(COMMIT, 5)).unwrap();
        fs::remove_file(kept.join("files").join("hle.exe")).unwrap();
        assert_eq!(previous(&dir, COMMIT), None);
        // A ready-made copy: by its version.
        let kept = dir.join(".previous");
        fs::create_dir_all(kept.join("files")).unwrap();
        fs::write(kept.join("files").join("hle.exe"), b"12345").unwrap();
        fs::write(kept.join("previous.json"), said("", 5)).unwrap();
        fs::write(dir.join("release.json"), r#"{"version":"v2","files":[]}"#).unwrap();
        assert!(previous(&dir, COMMIT).is_some());
        fs::write(dir.join("release.json"), r#"{"version":"a2222222","files":[]}"#).unwrap();
        assert_eq!(previous(&dir, COMMIT), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failure_is_said_in_plain_words() {
        let lines = |l: &str| vec!["Compiling".to_owned(), l.to_owned()];
        assert_eq!(why("null", &lines("x")), "null");
        assert_eq!(why(r#"{"step":1,"why":""}"#, &[]), "null");
        assert!(why(r#"{"step":1,"why":"game"}"#, &[]).starts_with(r#"{"text":"The game is open.","fix":"#));
        assert!(why(r#"{"why":"build"}"#, &lines("error: ... (os error 112)")).contains("too little room on the disk"));
        assert!(why(r#"{"why":"build"}"#, &lines("error[E0425]")).contains("build did not work"));
        // What the script knows is not guessed again.
        assert!(why(r#"{"why":"lock"}"#, &lines("(os error 5)")).contains("Another build"));
        assert!(crate::json_object(NO_COPY).is_some() && Json::read(NO_COPY).is_some());
    }

    #[test]
    fn the_saves_are_copied_once_before_updates() {
        let dir = folder("copy");
        let (data, backups) = (dir.join("data"), dir.join("save-backups"));
        let version = data.join("7952987A").join("saves").join("u").join("c").join("SARC0000~0").join("v1");
        fs::create_dir_all(&version).unwrap();
        fs::write(version.join("1"), b"one").unwrap();
        copy_before(&data, "7952987A", &backups, "20261231-100000").unwrap();
        assert!(backups.join("20261231-100000-before-update").join("7952987A").join("saves").is_dir());
        copy_before(&data, "7952987A", &backups, "20261231-110000").unwrap();
        assert_eq!(fs::read_dir(&backups).unwrap().count(), 1);
        fs::write(version.join("1"), b"another").unwrap();
        copy_before(&data, "7952987A", &backups, "20261231-120000").unwrap();
        assert_eq!(fs::read_dir(&backups).unwrap().count(), 2);
        let _ = fs::remove_dir_all(&dir);
    }

    /// The scripts' own way, on a made-up ready-made copy: updated from a folder of the release's two files,
    /// back to the version before, forward again; then one whose kept files were changed, which stays.
    #[test]
    fn an_update_keeps_the_version_before_and_goes_back() {
        let dir = folder("rollback");
        let (copy, source, local) = (dir.join("copy"), dir.join("source"), dir.join("local"));
        let bin = copy.join("target").join("release");
        for d in [&bin, &source, &local, &copy.join("scripts")] {
            fs::create_dir_all(d).unwrap();
        }
        let scripts = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("scripts");
        for f in fs::read_dir(scripts).unwrap().flatten() {
            fs::copy(f.path(), copy.join("scripts").join(f.file_name())).unwrap();
        }
        let list = r"target\\release\\hle.exe";
        let window = r"target\\release\\hle-launcher.exe";
        let write = |root: &Path, version: &str, extra: &str| {
            let bin = root.join("target").join("release");
            fs::create_dir_all(&bin).unwrap();
            fs::write(bin.join("hle.exe"), format!("engine {version}")).unwrap();
            fs::write(bin.join("hle-launcher.exe"), format!("window {version}")).unwrap();
            fs::write(root.join(extra), version).unwrap();
            let j = format!(r#"{{"version":"{version}","built":"{version}","files":["{list}","{window}","{extra}"]}}"#);
            fs::write(root.join("release.json"), j).unwrap();
        };
        write(&copy, "v1", "only-in-1.txt");
        let new = dir.join("new");
        write(&new, "v2", "only-in-2.txt");
        // The release: a zip with its size and SHA-256, made by PowerShell as the real one's reader is.
        let make = format!(
            "Add-Type -AssemblyName System.IO.Compression.FileSystem; $z='{0}\\r.zip'; [IO.Compression.ZipFile]::CreateFromDirectory('{1}', $z); \
             $h=(Get-FileHash -Algorithm SHA256 -LiteralPath $z).Hash; $b=(Get-Item -LiteralPath $z).Length; \
             [IO.File]::WriteAllText('{0}\\hle-release.json', ('{{\"version\":\"v2\",\"built\":\"v2\",\"zip\":\"r.zip\",\"bytes\":'+$b+',\"sha256\":\"'+$h+'\",\"changes\":[],\"note\":\"Hello\"}}'))",
            source.display(),
            new.display()
        );
        assert!(crate::powershell().arg("-Command").arg(make).status().unwrap().success());
        let run = |back: bool| {
            let (state, log) = (dir.join("state.json"), dir.join("log.txt"));
            let _ = fs::remove_file(&state);
            let mut c = crate::powershell();
            c.arg("-File").arg(copy.join("scripts").join("launcher.ps1")).arg("-Update");
            if back {
                c.arg("-Rollback");
            }
            let code = c.arg("-State").arg(&state).arg("-Log").arg(&log).env("LOCALAPPDATA", &local).env("HLE_RELEASE_SOURCE", &source).status().unwrap();
            (code.code(), fs::read_to_string(state).unwrap_or_default(), fs::read_to_string(log).unwrap_or_default())
        };
        let is = |version: &str, other: &str| {
            let n = &version[1..];
            assert_eq!(fs::read_to_string(bin.join("hle.exe")).unwrap(), format!("engine {version}"));
            assert_eq!(fs::read_to_string(bin.join("hle-launcher.exe")).unwrap(), format!("window {version}"));
            assert_eq!(release_version(&copy).as_deref(), Some(version));
            assert!(copy.join(format!("only-in-{n}.txt")).is_file());
            assert!(!copy.join(format!("only-in-{}.txt", &other[1..])).exists());
            assert_eq!(previous(&copy, "").map(|p| p.version).as_deref(), Some(other));
            assert!(!copy.join(".update-backup").exists());
        };
        // Nothing to go back to yet.
        let (code, state, log) = run(true);
        assert_eq!(code, Some(1), "{log}");
        assert!(why(&state, &[]).contains("version before"), "{state}");

        let (code, _, log) = run(false);
        assert_eq!(code, Some(0), "{log}");
        is("v2", "v1");
        let (code, _, log) = run(true);
        assert_eq!(code, Some(0), "{log}");
        is("v1", "v2");
        let (code, _, log) = run(true);
        assert_eq!(code, Some(0), "{log}");
        is("v2", "v1");

        // The same size, other bytes: not put back.
        let kept = copy.join(".previous").join("files").join("target").join("release").join("hle.exe");
        assert_eq!(fs::read_to_string(&kept).unwrap(), "engine v1");
        fs::write(&kept, "Engine v1").unwrap();
        let (code, state, log) = run(true);
        assert_eq!(code, Some(1), "{log}");
        assert_eq!(json_string_field(&state, "why").as_deref(), Some("gone"), "{state}");
        assert_eq!(fs::read_to_string(bin.join("hle.exe")).unwrap(), "engine v2");
        let _ = fs::remove_dir_all(&dir);
    }
}
