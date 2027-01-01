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
/// The folder a copy that was moved came from, kept until it is gone.
const OLD: &str = "PlaceOld";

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
    } else if crate::window::getting() {
        Some("Not now: a download is running.")
    } else {
        crate::pc::tidying().or_else(crate::pc::holds)
    }
}

/// Whether a move was cut off half way, so that [`tidy`] has something to take away.
pub(crate) fn half() -> bool {
    care::kept(HALF).is_some_and(|k| !k.is_empty())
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
        let title = if crate::window::it() { "Dove tenere Citrone (dentro ci va una cartella Citrone)" } else { "Where to keep Citrone (a folder Citrone is made inside it)" };
        if let Some(picked) = care::ask_folder(hwnd, title) {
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
    let ours = noted(HALF).is_some_and(|(half, was)| crate::pc::same_path(&half, &to) && still_ours(&to, was));
    if !ours && fs::read_dir(&to).is_ok_and(|mut d| d.next().is_some()) {
        return Err("There is already a folder named Citrone there with something in it: pick another one.".to_owned());
    }
    Ok(to)
}

/// Writes down a folder of a move's, with when the launcher of the copy it comes from was built.
fn note(key: &str, dir: &Path, copy: &Path) {
    care::keep(key, &format!("{}|{}", dir.display(), built(copy)));
}

/// What [`note`] wrote.
fn noted(key: &str) -> Option<(PathBuf, u64)> {
    let mine = || paths().repo.as_deref().map_or(0, built);
    care::kept(key).map(|k| read_note(&k, mine))
}

/// (One of before 1.0.2 has the folder alone: it was a copy of this one, `mine`.)
fn read_note(kept: &str, mine: impl Fn() -> u64) -> (PathBuf, u64) {
    match kept.split_once('|') {
        Some((dir, was)) => (PathBuf::from(dir), was.parse().unwrap_or(0)),
        None => (PathBuf::from(kept), mine()),
    }
}

/// Whether the folder is still what the move left there: not the one this launcher runs from, nor one with the game or
/// the saves put in it since, or another copy.
fn still_ours(dir: &Path, was: u64) -> bool {
    paths().repo.as_deref().is_some_and(|mine| as_left(dir, was, mine)) && precious(dir).is_none()
}

fn as_left(dir: &Path, was: u64, mine: &Path) -> bool {
    dir.is_absolute() && dir.is_dir() && !inside(mine, dir) && [0, was].contains(&built(dir))
}

/// Whether what was written of a folder can go: the folder went, or is not the move's (any more). With its disk not here
/// now, or a program in it, it stays for the next opening.
fn done_with(dir: &Path, ours: bool, went: bool) -> bool {
    crate::pc::drive_there(dir) && (went || !ours)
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
    note(HALF, &to, from);
    let _ = fs::remove_dir_all(&to);
    let how = copy(from, &to, &|| care::cancelled(JOB), tell).and_then(|()| {
        keep_mark(&to).map_err(|e| format!("Not moved, Citrone is where it was: {e}."))?;
        // From here the new copy is the one used: the choices that name a file of the old one follow it.
        care::job(JOB, NAME, Some(99), "Opening it from there", false, false, false);
        // (A choices file kept in the folder itself goes with it: the one over there is the one read from now on.)
        let old = settings();
        let new = follow(&old, from, &to);
        let here = std::path::absolute(&paths().settings).unwrap_or_else(|_| paths().settings.clone());
        let file = followed(&here, from, &to);
        if new != old {
            write_whole(&file, &new).map_err(|e| format!("Not moved: the choices could not be kept ({e})."))?;
        }
        crate::window::open_moved(&to, from).inspect_err(|_| {
            let _ = write_whole(&file, &old);
        })?;
        // (Its launcher waits for this one to close.)
        crate::pc::card_follows(from, &to);
        Ok(())
    });
    if how.is_err() {
        let _ = fs::remove_dir_all(&to);
    }
    // (What could not be taken away, its disk gone off or a file of it open, stays written down: `tidy`.)
    if how.is_ok() || done_with(&to, true, !to.exists()) {
        care::keep(HALF, "");
    }
    if let Err(why) = how {
        care::job(JOB, NAME, None, &why, false, true, false);
    }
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
    note(OLD, &old, &old);
    thread::spawn(move || {
        // Once the closing launcher has let go of it: never in halves.
        for _ in 0..20 {
            if gone(&old) {
                return care::keep(OLD, "");
            }
            thread::sleep(Duration::from_millis(500));
        }
        send(error(&format!(
            "Citrone was moved, but a program still has its old folder open: {}. It is taken away the next time Citrone opens, or delete it by hand.",
            old.display()
        )));
    });
}

/// Takes the folder away, unless a program in it runs; whether it is gone.
fn gone(dir: &Path) -> bool {
    !dir.exists() || (in_use(dir).is_none() && (fs::remove_dir_all(dir).is_ok() || !dir.exists()))
}

/// When the launcher in a copy was built, in seconds: a copy that was moved has the same, another one put there since
/// has not. 0 with none.
fn built(dir: &Path) -> u64 {
    let exe = dir.join("target").join("release").join("hle-launcher.exe");
    let when = fs::metadata(exe).and_then(|m| m.modified()).ok();
    when.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs())
}

/// At the opening: what a move cut off half way (the window closed, the PC turned off) left in the new folder, and an old
/// folder that could not go before, are taken away.
pub(crate) fn tidy() {
    if paths().repo.is_none() {
        return;
    }
    if clear(HALF, |d| d.file_name().is_some_and(|n| n == "Citrone")) {
        send(error("The move of Citrone was cut off: it is where it was, and its half copy was taken away."));
    }
    // (`drop_old` is at it now, when this launcher was opened by the move.)
    if args().drop.is_none() {
        clear(OLD, |_| true);
    }
}

/// Takes away the folder written down, if it still is what the move left there, and then what was written of it. Whether
/// it was taken away.
fn clear(key: &str, one: impl Fn(&Path) -> bool) -> bool {
    let Some((dir, was)) = noted(key) else { return false };
    let ours = one(&dir) && still_ours(&dir, was);
    let went = ours && gone(&dir);
    if done_with(&dir, ours, went) {
        care::keep(key, "");
    }
    went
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

    /// A half copy on a disk that went off is known for ours when the disk is back; another copy put there since is not.
    #[test]
    fn a_half_copy_stays_written_down_until_it_is_gone() {
        let d = temp("half");
        let (half, mine) = (d.join("Citrone"), d.join("mine"));
        let exe = half.join("target").join("release").join("hle-launcher.exe");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        assert_eq!(read_note(r"D:\Citrone|12", || 7), (PathBuf::from(r"D:\Citrone"), 12));
        assert_eq!(read_note(r"D:\Citrone", || 7), (PathBuf::from(r"D:\Citrone"), 7));
        // Cut off before the launcher in it, then after it.
        assert!(as_left(&half, 5, &mine) && !as_left(&half, 5, &half.join("x")) && !as_left(&d.join("none"), 5, &mine));
        fs::write(&exe, b"x").unwrap();
        assert!(as_left(&half, built(&half), &mine) && !as_left(&half, 5, &mine));
        // Its disk not here, or a program in it: written down still.
        let away = Path::new(r"\\?\Volume{00000000-0000-0000-0000-000000000000}\Citrone");
        assert!(!done_with(away, false, false) && !done_with(away, true, true) && !done_with(&half, true, false));
        assert!(done_with(&half, true, true) && done_with(&half, false, false));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn the_choices_follow_the_copy_and_nothing_else() {
        let old = "Exe=D:\\Games\\Title\\title.exe\nConfig=c:\\apps\\citrone\\hle.toml\nFidelityFX=C:\\Apps\\Citrone2\\ffx\nMore=A=1\n";
        let new = follow(old, Path::new("C:\\Apps\\Citrone"), Path::new("E:\\Citrone"));
        assert_eq!(new, "Exe=D:\\Games\\Title\\title.exe\nConfig=E:\\Citrone\\hle.toml\nFidelityFX=C:\\Apps\\Citrone2\\ffx\nMore=A=1\n");
    }
}
