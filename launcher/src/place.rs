//! Where this copy of Citrone is, and moving it to a folder the player picks.
//!
//! The move copies first: the copy that runs stays whole until the new one has opened, and only then is
//! taken away, by the new one. Only a copy the launcher may remove is moved (`window::removable`): a
//! source folder somebody works in stays where it is. The game and `%LOCALAPPDATA%\hle` are not touched.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::pc::settings;
use crate::window::{args, error, game_runs, in_use, keep_mark, later_run, paths, precious, removable, send, write_whole};
use crate::{care, json_str};

const JOB: &str = "placeMove";
const NAME: &str = "Moving Citrone";
/// The folder a move is filling, kept until the move has ended.
const HALF: &str = "PlaceMoving";

/// The copy is on its way to another folder.
static MOVING: AtomicBool = AtomicBool::new(false);

pub(crate) fn moving() -> bool {
    MOVING.load(Ordering::Acquire)
}

/// The page's messages about this; false when `name` is none of them.
pub(crate) fn message(name: &str) -> bool {
    match name {
        "place" => {
            thread::spawn(|| send(place()));
        }
        "placeMove" if args().shot.is_none() => ask(),
        "placeMove" => {}
        _ => return false,
    }
    true
}

/// Where the game and this copy are.
fn place() -> String {
    let path = |p: Option<PathBuf>| p.map_or("null".to_owned(), |p| json_str(&p.to_string_lossy()));
    let copy = paths().repo.clone();
    let can = copy.as_deref().is_some_and(removable);
    format!(r#"{{"kind":"place","game":{},"copy":{},"canMove":{can}}}"#, path(crate::pc::game_dir(Duration::from_secs(20))), path(copy))
}

/// Why it has to wait; `None` when it has not.
fn waits() -> Option<&'static str> {
    if game_runs() {
        Some("Not while the game runs: close it first.")
    } else if crate::window::files_busy() {
        Some("Not now: the caches are being emptied, or an update is running.")
    } else {
        crate::pc::holds()
    }
}

fn ask() {
    if let Some(why) = waits() {
        return send(error(why));
    }
    let Some(from) = paths().repo.clone().filter(|r| removable(r)) else {
        return send(error("This is a folder of source code, not an installed copy: it is not moved."));
    };
    if let Some(why) = precious(&from) {
        return send(error(why));
    }
    later_run(move |hwnd| {
        if let Some(picked) = care::ask_folder(hwnd, "Where to keep Citrone (a folder Citrone is made inside it)") {
            thread::spawn(move || go(&picked, &from));
        }
    });
}

/// Where the copy goes for the folder picked, or why it cannot.
fn target(picked: &Path, from: &Path, game: Option<&Path>) -> Result<PathBuf, String> {
    let to = crate::window::setup_target(picked)?;
    if inside(&to, from) {
        return Err(if inside(from, &to) { "Citrone is there already.".to_owned() } else { "Not inside Citrone's own folder: pick another one.".to_owned() });
    }
    if game.is_some_and(|g| inside(&to, g)) {
        return Err("Not inside the game's folder: pick another one.".to_owned());
    }
    if !crate::pc::stays(&to) {
        return Err("Pick a folder on a disk of this PC: not a USB stick, nor a network folder.".to_owned());
    }
    // What a move cut off half way (the window closed, the PC turned off) left there is ours: `go` starts it again.
    let ours = care::kept(HALF).is_some_and(|k| crate::pc::same_path(Path::new(&k), &to));
    if !ours && fs::read_dir(&to).is_ok_and(|mut d| d.next().is_some()) {
        return Err("There is already a folder named Citrone there with something in it: pick another one.".to_owned());
    }
    Ok(to)
}

/// Whether `path` is `dir`, or in it.
fn inside(path: &Path, dir: &Path) -> bool {
    path.ancestors().any(|p| crate::pc::same_path(p, dir))
}

fn go(picked: &Path, from: &Path) {
    let game = crate::pc::game_dir(Duration::ZERO);
    let to = match target(picked, from, game.as_deref()) {
        Ok(to) => to,
        Err(why) => return send(error(&why)),
    };
    if let Some(why) = waits() {
        return send(error(why));
    }
    if MOVING.swap(true, Ordering::AcqRel) {
        return;
    }
    care::job(JOB, NAME, None, "Counting the files", true, false, false);
    let mut said = Instant::now();
    let tell = |done: u64, all: u64| {
        if said.elapsed() >= Duration::from_millis(300) {
            said = Instant::now();
            let percent = (done.saturating_mul(100) / all.max(1)).min(99) as u32;
            care::job(JOB, NAME, Some(percent), &format!("{} copied", crate::pc::megabytes(done >> 20)), true, false, false);
        }
    };
    care::keep(HALF, &to.to_string_lossy());
    let _ = fs::remove_dir_all(&to);
    let how = copy(from, &to, &|| care::cancelled(JOB), tell).and_then(|()| {
        keep_mark(&to).map_err(|e| format!("Not moved, Citrone is where it was: {e}."))?;
        // From here the new copy is the one used: the choices that name a file of the old one follow it.
        care::job(JOB, NAME, Some(99), "Opening it from there", false, false, false);
        let old = settings();
        let new = follow(&old, from, &to);
        if new != old {
            write_whole(&paths().settings, &new).map_err(|e| format!("Not moved: the choices could not be kept ({e})."))?;
        }
        crate::window::open_moved(&to, from).inspect_err(|_| {
            let _ = write_whole(&paths().settings, &old);
        })
    });
    if let Err(why) = how {
        let _ = fs::remove_dir_all(&to);
        care::job(JOB, NAME, None, &why, false, true, false);
    }
    care::keep(HALF, "");
    MOVING.store(false, Ordering::Release);
}

/// The choices, with each value that names something in `from` naming it in `to`.
fn follow(choices: &str, from: &Path, to: &Path) -> String {
    let line = |l: &str| -> String {
        let Some((key, value)) = l.split_once('=') else { return l.to_owned() };
        let value = Path::new(value.trim());
        let new = followed(value, from, to);
        if new == value { l.to_owned() } else { format!("{key}={}", new.display()) }
    };
    let mut out: String = choices.lines().map(line).collect::<Vec<_>>().join("\n");
    if choices.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// A path in `from`, by its place in `to`; any other as it is.
pub(crate) fn followed(path: &Path, from: &Path, to: &Path) -> PathBuf {
    let (text, old) = (path.to_string_lossy(), from.to_string_lossy());
    let old = old.trim_end_matches('\\');
    match (text.get(..old.len()), text.get(old.len()..)) {
        (Some(head), Some(rest)) if head.eq_ignore_ascii_case(old) && (rest.is_empty() || rest.starts_with('\\')) => {
            PathBuf::from(format!("{}{rest}", to.to_string_lossy().trim_end_matches('\\')))
        }
        _ => path.to_path_buf(),
    }
}

/// Copies the whole of `from` into `to`, which is empty or not there. A link is not followed, nor copied.
/// `tell`: how far it is (bytes done, all).
fn copy(from: &Path, to: &Path, stop: &dyn Fn() -> bool, mut tell: impl FnMut(u64, u64)) -> Result<(), String> {
    let unread = |e: io::Error| format!("Not moved: Citrone's folder could not be read ({e}).");
    let (mut dirs, mut files, mut left) = (Vec::new(), Vec::new(), vec![PathBuf::new()]);
    while let Some(at) = left.pop() {
        for e in fs::read_dir(from.join(&at)).map_err(unread)? {
            let e = e.map_err(unread)?;
            let kind = e.file_type().map_err(unread)?;
            if kind.is_dir() {
                left.push(at.join(e.file_name()));
            } else if kind.is_file() {
                files.push((at.join(e.file_name()), e.metadata().map_err(unread)?.len()));
            }
        }
        dirs.push(at);
    }
    let all: u64 = files.iter().map(|f| f.1).sum();
    // On the disk each file takes whole blocks of 4 KB; and a GB is left free.
    let room = all + files.len() as u64 * 4096 + (1 << 30);
    if crate::pc::free_bytes(to).is_some_and(|free| free < room) {
        return Err(format!("Not enough room there: it takes {}.", crate::pc::megabytes(room >> 20)));
    }
    let failed = |e: io::Error| format!("Not moved, Citrone is where it was: {e}.");
    for d in &dirs {
        fs::create_dir_all(to.join(d)).map_err(failed)?;
    }
    let mut done = 0u64;
    for (f, len) in &files {
        if stop() {
            return Err("Stopped: Citrone is where it was.".to_owned());
        }
        // Windows' own copy: the file's time stays, which is how cargo knows what is built already.
        if fs::copy(from.join(f), to.join(f)).map_err(failed)? != *len {
            return Err("Not moved, Citrone is where it was: a file changed while it was copied.".to_owned());
        }
        done += len;
        tell(done, all);
    }
    Ok(())
}

/// `-Drop <folder>`, given to the launcher of a copy that was moved: the folder it came from is taken away.
/// Never the folder this launcher runs from, nor one that is no installed copy.
pub(crate) fn drop_old(old: &Path) {
    let mine = paths().repo.clone();
    if !removable(old) || mine.is_none_or(|m| inside(&m, old)) {
        return;
    }
    let old = old.to_path_buf();
    thread::spawn(move || {
        // Once the closing launcher has let go of it: never in halves.
        for _ in 0..20 {
            if in_use(&old).is_none() && (fs::remove_dir_all(&old).is_ok() || !old.exists()) {
                return;
            }
            thread::sleep(Duration::from_millis(500));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("citrone-place-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_copy_is_moved_whole_and_stopping_says_so() {
        let d = temp("copy");
        let (from, to) = (d.join("from"), d.join("to").join("Citrone"));
        fs::create_dir_all(from.join("target").join("release")).unwrap();
        fs::create_dir_all(from.join(".git")).unwrap();
        fs::write(from.join("target").join("release").join("hle.exe"), b"engine").unwrap();
        fs::write(from.join(".git").join("HEAD"), b"ref").unwrap();
        assert!(copy(&from, &to, &|| true, |_, _| {}).unwrap_err().starts_with("Stopped"));
        let _ = fs::remove_dir_all(&to);
        let mut last = (0, 0);
        copy(&from, &to, &|| false, |done, all| last = (done, all)).unwrap();
        assert_eq!(last, (9, 9));
        assert_eq!(fs::read(to.join("target").join("release").join("hle.exe")).unwrap(), b"engine");
        let time = |p: &Path| fs::metadata(p.join(".git").join("HEAD")).unwrap().modified().unwrap();
        assert_eq!(time(&from), time(&to));
        assert!(from.join(".git").join("HEAD").is_file(), "the old one is left to the new launcher");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn where_it_cannot_go() {
        let d = temp("target");
        let (from, game) = (d.join("Citrone"), d.join("Game"));
        fs::create_dir_all(&from).unwrap();
        fs::create_dir_all(&game).unwrap();
        let why = |p: &Path| target(p, &from, Some(&game)).unwrap_err();
        assert!(why(&d).contains("there already"));
        assert!(why(&from.join("deeper")).contains("own folder"));
        assert!(why(&game).contains("game's folder"));
        fs::create_dir_all(d.join("Full").join("Citrone").join("x")).unwrap();
        assert!(why(&d.join("Full")).contains("something in it"));
        assert_eq!(target(&d.join("Free"), &from, Some(&game)).unwrap(), d.join("Free").join("Citrone"));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_choices_follow_the_copy_and_nothing_else() {
        let old = "Exe=D:\\Games\\Title\\title.exe\nConfig=c:\\apps\\citrone\\hle.toml\nFidelityFX=C:\\Apps\\Citrone2\\ffx\nMore=A=1\n";
        let new = follow(old, Path::new("C:\\Apps\\Citrone"), Path::new("E:\\Citrone"));
        assert_eq!(new, "Exe=D:\\Games\\Title\\title.exe\nConfig=E:\\Citrone\\hle.toml\nFidelityFX=C:\\Apps\\Citrone2\\ffx\nMore=A=1\n");
    }
}
