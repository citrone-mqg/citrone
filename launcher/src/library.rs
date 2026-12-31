//! The Library: the mods the engine loads, each turned on and off by itself, and the photos taken in the
//! game, copied to the player's Pictures. A zip that a player picks is read by `unzip`, here too.
//!
//! The engine (`apps/hle/src/mods.rs`) loads every `.dll` and `.asi` of three folders, in this order:
//! `target\mods`, `mods` beside `hle.exe`, `%LOCALAPPDATA%\hle\mods`; of two files with the same name it
//! takes the first. A mod turned off has `.off` after its name: the engine does not see it, and it is
//! turned on again by taking that away. Nothing here deletes a mod.
//!
//! The game keeps its photos in `<data>\<title>\storage`, two files for each (`GA411_1067863618`, wide,
//! and `GA811_1067863618`, square): a header, the letters `JPEG`, the room there is, the picture's size
//! (both 32 bits), then the picture. They are only read here.

use std::collections::HashSet;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, UNIX_EPOCH};

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::{FOLDERID_Pictures, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
use windows::Win32::UI::WindowsAndMessaging::{IDNO, IDYES, MB_ICONQUESTION, MB_YESNOCANCEL, MessageBoxW};
use windows::core::w;

use crate::care::{cancelled, job};
use crate::report::ModSaid;
use crate::window::{args, choice, error, game_runs, game_settings_file, last_log, later_run, local_dir, local_time, lock, paths, send, take_string};
use crate::{json_path, json_str};

/// What a mod turned off has after its name.
const OFF: &str = ".off";
/// The most a mod may hold: files, and bytes once unpacked.
const MOD_FILES: usize = 4000;
const MOD_BYTES: u64 = 2 << 30;
/// The most a picture may be, read or shown.
const PHOTO_BYTES: usize = 32 << 20;
const PHOTO_SHOWN: usize = 8 << 20;
/// The folder of the player's Pictures the photos go to.
const PHOTO_FOLDER: &str = "Citrone";

/// One mod is added at a time.
static ADDING: Mutex<bool> = Mutex::new(false);

/// The page's messages that are this module's; true when `name` was one.
pub(crate) fn message(name: &str, data: &[&str]) -> bool {
    let shot = args().shot.is_some();
    match name {
        "mods" => mods_said(),
        "modSet" => {
            if !shot {
                mod_set(data.first().copied().unwrap_or(""), data.get(1).copied().unwrap_or(""));
            }
        }
        // `modAdd` asks whether it is a zip or a folder; `modAdd\n<zip|folder>` does not.
        "modAdd" => {
            if !shot {
                let what = data.first().copied().unwrap_or("").trim().to_owned();
                later_run(move |hwnd| mod_pick(hwnd, &what));
            }
        }
        "modsOpen" => {
            let dir = home_mods(&local_dir());
            let _ = fs::create_dir_all(&dir);
            open_folder(&dir);
        }
        "photos" => {
            thread::spawn(|| send(photos_json(&storage().map(|s| photos(&s)).unwrap_or_default())));
        }
        "photo" => {
            let id = data.first().copied().unwrap_or("").trim().to_owned();
            thread::spawn(move || send(photo_json(&id)));
        }
        "photosExport" => {
            if !shot {
                let what = data.first().copied().unwrap_or("all").trim().to_owned();
                thread::spawn(move || photos_export(&what));
            }
        }
        "photosOpen" => match pictures() {
            Some(dir) if dir.is_dir() => open_folder(&dir),
            _ => send(error("No photo was saved there yet.")),
        },
        _ => return false,
    }
    true
}

/// A folder shown in Explorer.
fn open_folder(dir: &Path) {
    let _ = Command::new("explorer.exe").arg(dir).spawn();
}

// ---------------------------------------------------------------------------------------------
// Mods

/// The player's own folder of mods: the one new ones go to (an update does not touch it).
fn home_mods(local: &Path) -> PathBuf {
    local.join("hle").join("mods")
}

/// The folders the engine loads mods from, in its order.
fn mod_folders(repo: Option<&Path>, build: &str, local: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    if let Some(target) = repo.map(|r| r.join("target")) {
        all.push(target.join("mods"));
        all.push(target.join(build).join("mods"));
    }
    all.push(home_mods(local));
    all
}

/// The same for this copy, with the engine the next start uses (as `launcher.ps1` picks it).
fn mod_folders_here() -> Vec<PathBuf> {
    let settings = fs::read_to_string(&paths().settings).unwrap_or_default();
    let repo = paths().repo.as_deref();
    let there = |b: &str| repo.is_some_and(|r| r.join("target").join(b).join("hle.exe").is_file());
    let build = match choice(&settings, "Build").as_str() {
        "diag" => "diag",
        "release" => "release",
        _ if !there("release") && there("diag") => "diag",
        _ => "release",
    };
    mod_folders(repo, build, &local_dir())
}

/// A file the engine would load as a mod.
fn is_code(file: &str) -> bool {
    let end = file.len().checked_sub(4).and_then(|i| file.get(i..)).unwrap_or("");
    file.len() > 4 && (end.eq_ignore_ascii_case(".dll") || end.eq_ignore_ascii_case(".asi"))
}

/// A file's mod, and whether it is on: `trainer.asi`, or `trainer.asi.off`.
fn mod_name(file: &str) -> Option<(&str, bool)> {
    let off = file.len().checked_sub(OFF.len()).filter(|&i| file.get(i..).is_some_and(|e| e.eq_ignore_ascii_case(OFF)));
    let (name, on) = match off {
        Some(i) => (&file[..i], false),
        None => (file, true),
    };
    is_code(name).then_some((name, on))
}

/// A file's name without its last extension, for comparing.
fn stem(name: &str) -> String {
    name.rsplit_once('.').map_or(name, |(s, _)| s).to_lowercase()
}

/// One mod: a `.dll` or `.asi`, with the files that go by its name (`trainer.ini`, a folder `trainer`).
#[derive(Debug, Clone, PartialEq)]
struct Mod {
    name: String,
    on: bool,
    files: usize,
    bytes: u64,
}

/// What a folder holds: each entry's name, whether it is a folder, its size. None through a link.
fn entries(dir: &Path) -> Vec<(String, bool, u64)> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let kind = e.file_type().ok()?;
            if kind.is_symlink() {
                return None;
            }
            Some((e.file_name().to_str()?.to_owned(), kind.is_dir(), e.metadata().ok()?.len()))
        })
        .collect()
}

/// The mods of the folders, by name; of two with one name the first folder's (the engine's), on when any is.
fn read_mods(folders: &[PathBuf]) -> Vec<Mod> {
    let mut all: Vec<Mod> = Vec::new();
    for dir in folders {
        let here = entries(dir);
        for (file, _, bytes) in here.iter().filter(|e| !e.1) {
            let Some((name, on)) = mod_name(file) else { continue };
            if let Some(m) = all.iter_mut().find(|m| m.name.eq_ignore_ascii_case(name)) {
                m.on |= on;
                continue;
            }
            let mut m = Mod { name: name.to_owned(), on, files: 1, bytes: *bytes };
            let own = stem(name);
            for (other, folder, size) in &here {
                if *folder && other.to_lowercase() == own {
                    let inside = walk(&dir.join(other), MOD_FILES, u64::MAX).unwrap_or_default();
                    m.files += inside.len();
                    m.bytes += inside.iter().map(|f| f.1).sum::<u64>();
                } else if !*folder && mod_name(other).is_none() && stem(other) == own {
                    m.files += 1;
                    m.bytes += size;
                }
            }
            all.push(m);
        }
    }
    all.sort_by_key(|m| m.name.to_lowercase());
    all
}

/// The files of a folder and all its folders, by their path in it, with their sizes; links are left out.
/// An error when there are more than `files`, or more than `bytes` in all.
fn walk(root: &Path, files: usize, bytes: u64) -> Result<Vec<(PathBuf, u64)>, String> {
    let mut out = Vec::new();
    let mut sum = 0u64;
    let mut stack = vec![PathBuf::new()];
    while let Some(dir) = stack.pop() {
        for (name, folder, size) in entries(&root.join(&dir)) {
            let path = dir.join(name);
            if folder {
                stack.push(path);
                continue;
            }
            sum = sum.saturating_add(size);
            out.push((path, size));
            if out.len() > files || sum > bytes {
                return Err("There is too much in it for a mod: pick only the mod's own folder.".to_owned());
            }
        }
    }
    out.sort();
    Ok(out)
}

/// The mods as the page takes them; `said`: how the last start loaded them.
fn mods_json(folder: &Path, mods: &[Mod], said: &[ModSaid]) -> String {
    let one = |m: &Mod| {
        // The engine names a mod without its extension.
        let last = said.iter().find(|s| m.on && s.name.to_lowercase() == stem(&m.name));
        format!(
            r#"{{"name":{},"on":{},"files":{},"bytes":{},"code":true,"last":{}}}"#,
            json_str(&m.name),
            m.on,
            m.files,
            m.bytes,
            last.map_or("null".to_owned(), |s| format!(r#"{{"ok":{},"error":{}}}"#, s.ok, json_str(&s.error)))
        )
    };
    format!(
        r#"{{"kind":"mods","folder":{},"drop":true,"items":[{}]}}"#,
        json_path(folder),
        mods.iter().map(one).collect::<Vec<_>>().join(",")
    )
}

/// The list, on a thread (the last start's log is read for how each one went).
fn mods_said() {
    thread::spawn(|| {
        let said = if game_runs() { None } else { last_log().and_then(|l| crate::report::read(&l)) };
        let said = said.map(|r| r.mods).unwrap_or_default();
        send(mods_json(&home_mods(&local_dir()), &read_mods(&mod_folders_here()), &said));
    });
}

/// Turns a mod on or off in every folder that has it: its file renamed, never over another.
fn set_mod(folders: &[PathBuf], name: &str, on: bool) -> Result<(), String> {
    // The first folder's word is the page's: only a name it was given.
    if !is_code(name) || name.contains(['/', '\\', ':']) {
        return Err("Not a mod.".to_owned());
    }
    let mut seen = false;
    for dir in folders {
        for (file, _, _) in entries(dir).iter().filter(|e| !e.1) {
            let Some((own, is_on)) = mod_name(file).filter(|m| m.0.eq_ignore_ascii_case(name)) else { continue };
            seen = true;
            if is_on == on {
                continue;
            }
            let to = dir.join(if on { own.to_owned() } else { format!("{own}{OFF}") });
            if to.exists() {
                return Err(format!("{own} is there twice, on and off: take one of the two out of the mods folder."));
            }
            fs::rename(dir.join(file), &to).map_err(|e| format!("{own} could not be changed ({e}): is the game running?"))?;
        }
    }
    if seen { Ok(()) } else { Err(format!("{name} is not in the mods folder any more.")) }
}

fn mod_set(name: &str, value: &str) {
    if game_runs() {
        return send(error("Not while the game runs: close it first."));
    }
    let on = match value.trim() {
        "on" => true,
        "off" => false,
        _ => return,
    };
    if let Err(text) = set_mod(&mod_folders_here(), name.trim(), on) {
        send(error(&text));
    }
    mods_said();
}

/// Asks for the mod's zip or folder, then adds it.
fn mod_pick(hwnd: HWND, what: &str) {
    if game_runs() {
        return send(error("Not while the game runs: close it first."));
    }
    let it = crate::window::it();
    let zip = match what {
        "zip" => true,
        "folder" => false,
        _ => {
            let (text, title) = if it {
                (w!("La mod è in un file zip?\n\nSì: scegli lo zip.\nNo: scegli la cartella della mod."), w!("Aggiungi una mod"))
            } else {
                (w!("Is the mod in a zip file?\n\nYes: pick the zip.\nNo: pick the mod's folder."), w!("Add a mod"))
            };
            // SAFETY: a modal box over this window, with fixed strings.
            let said = unsafe { MessageBoxW(Some(hwnd), text, title, MB_YESNOCANCEL | MB_ICONQUESTION) };
            if said != IDYES && said != IDNO {
                return;
            }
            said == IDYES
        }
    };
    let from = if zip {
        let (title, kind) = if it { ("Scegli lo zip della mod", "File zip (*.zip)") } else { ("Pick the mod's zip", "Zip files (*.zip)") };
        crate::care::ask_file(hwnd, title, kind, "*.zip")
    } else {
        crate::care::ask_folder(hwnd, if it { "Scegli la cartella della mod" } else { "Pick the mod's folder" })
    };
    if let Some(from) = from {
        mod_add(vec![from]);
    }
}

/// `modDrop`: files dropped on the page (`window.rs` reads their paths).
pub(crate) fn dropped(files: Vec<PathBuf>) {
    if args().shot.is_some() || files.is_empty() {
        return;
    }
    if game_runs() {
        return send(error("Not while the game runs: close it first."));
    }
    mod_add(files);
}

/// Adds each, on a thread, said as a long work; the list again at the end.
fn mod_add(from: Vec<PathBuf>) {
    {
        let mut adding = lock(&ADDING);
        if *adding {
            return send(error("A mod is being added already."));
        }
        *adding = true;
    }
    thread::spawn(move || {
        const NAME: &str = "Adding a mod";
        job("modAdd", NAME, None, "Reading it", true, false, false);
        let home = home_mods(&local_dir());
        let mut added = Vec::new();
        let mut failed = None;
        for f in &from {
            match add_one(f, &home) {
                Ok(names) => added.extend(names),
                Err(e) => {
                    failed = Some(e);
                    break;
                }
            }
        }
        *lock(&ADDING) = false;
        match failed {
            Some(text) if added.is_empty() => job("modAdd", NAME, None, &text, false, true, false),
            Some(text) => job("modAdd", NAME, None, &format!("Added: {}. The next one was not: {text}", added.join(", ")), false, true, false),
            None if added.is_empty() => job("modAdd", NAME, Some(100), "It was in the mods folder already.", false, true, true),
            None => {
                let text = format!("Added: {}. Loaded at the next start; its switch turns it off.", added.join(", "));
                job("modAdd", NAME, Some(100), &text, false, true, true);
            }
        }
        mods_said();
    });
}

/// A zip, a folder, or a `.dll` or `.asi` file put in `home`: the names of the mods it brought.
fn add_one(from: &Path, home: &Path) -> Result<Vec<String>, String> {
    let file = from.file_name().and_then(|n| n.to_str()).unwrap_or("").to_owned();
    if from.is_dir() {
        return put_mod(from, &walk(from, MOD_FILES, MOD_BYTES)?, home);
    }
    if is_code(&file) {
        let dir = from.parent().ok_or("Not a mod.")?;
        let size = fs::metadata(from).map_err(|e| format!("{file}: {e}"))?.len();
        return put_mod(dir, &[(PathBuf::from(&file), size)], home);
    }
    if !file.to_ascii_lowercase().ends_with(".zip") {
        return Err("A mod comes as a zip, a folder, or a .dll or .asi file.".to_owned());
    }
    let work = std::env::temp_dir().join(format!("citrone-mod-{}-{}", std::process::id(), local_time(true)));
    let _ = fs::remove_dir_all(&work);
    let mut last = None;
    let done = unzip::extract(from, &work, &unzip::Limits { files: MOD_FILES, bytes: MOD_BYTES }, &mut |got, all| {
        let percent = (got * 100 / all.max(1)) as u32;
        if last != Some(percent / 5) {
            last = Some(percent / 5);
            job("modAdd", "Adding a mod", Some(percent), "Unpacking it", true, false, false);
        }
        !cancelled("modAdd")
    })
    .and_then(|()| walk(&work, MOD_FILES, MOD_BYTES))
    .and_then(|files| put_mod(&work, &files, home));
    let _ = fs::remove_dir_all(&work);
    done
}

/// A 64-bit Windows program file (a DLL is one), by its header: the only kind the game's process can load.
fn is_64(path: &Path) -> bool {
    let mut head = Vec::new();
    let read = fs::File::open(path).and_then(|f| f.take(4096).read_to_end(&mut head));
    if read.is_err() || !head.starts_with(b"MZ") {
        return false;
    }
    let at = head.get(0x3C..0x40).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize).unwrap_or(usize::MAX);
    at.checked_add(6).and_then(|end| head.get(at..end)) == Some(&[b'P', b'E', 0, 0, 0x64, 0x86][..])
}

/// The folder inside a mod whose files go in the mods folder: the least deep one with a 64-bit `.dll` or `.asi`.
fn mod_root(dir: &Path, files: &[(PathBuf, u64)]) -> Result<PathBuf, String> {
    let code: Vec<&PathBuf> = files.iter().map(|f| &f.0).filter(|p| p.to_str().is_some_and(is_code)).collect();
    if code.is_empty() {
        return Err("There is no .dll or .asi in it: those are the mods the game can load.".to_owned());
    }
    let fit: Vec<&PathBuf> = code.into_iter().filter(|p| is_64(&dir.join(p))).collect();
    let Some(least) = fit.iter().map(|p| p.components().count()).min() else {
        return Err("Its .dll or .asi files are not for a 64-bit game, so they cannot load.".to_owned());
    };
    let mut roots: Vec<PathBuf> = fit
        .iter()
        .filter(|p| p.components().count() == least)
        .map(|p| p.parent().map(Path::to_path_buf).unwrap_or_default())
        .collect();
    roots.sort();
    roots.dedup();
    if roots.len() > 1 {
        return Err("There is more than one mod in it, each in a folder of its own: unpack it, then add the folder you want.".to_owned());
    }
    Ok(roots.remove(0))
}

/// Papers and pictures: one already there with that name is left, and the mod's own is not copied.
fn is_paper(path: &Path) -> bool {
    let end = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    matches!(end.as_str(), "" | "txt" | "md" | "nfo" | "url" | "pdf" | "html" | "png" | "jpg" | "jpeg")
}

/// `files` of `dir` (their paths in it) put in `home`. Nothing there is written over: when a file of the
/// same name differs, nothing is copied. On a failure what was copied is taken away again.
fn put_mod(dir: &Path, files: &[(PathBuf, u64)], home: &Path) -> Result<Vec<String>, String> {
    let root = mod_root(dir, files)?;
    let mut plan: Vec<(PathBuf, PathBuf, bool)> = Vec::new();
    for (path, _) in files {
        let Ok(rel) = path.strip_prefix(&root) else { continue };
        let code = rel.to_str().is_some_and(is_code);
        // One for another kind of processor beside the right ones: it could only fail to load.
        if code && !is_64(&dir.join(path)) {
            continue;
        }
        let to = home.join(rel);
        let off = PathBuf::from(format!("{}{OFF}", to.display()));
        let there = if to.exists() { Some(&to) } else if code && off.exists() { Some(&off) } else { None };
        match there {
            None => plan.push((dir.join(path), to, code)),
            Some(old) if same_bytes(&dir.join(path), old) || (!code && is_paper(rel)) => {}
            Some(_) => {
                return Err(format!(
                    "{} is in the mods folder already, and it is another one: nothing was added. Take the old one out of the folder first.",
                    rel.display()
                ));
            }
        }
    }
    // Its own files first, the program last: half a mod is never loaded.
    plan.sort_by_key(|p| p.2);
    let mut made: Vec<PathBuf> = Vec::new();
    let mut names = Vec::new();
    for (from, to, code) in &plan {
        let done = if cancelled("modAdd") {
            Err("Stopped: nothing was added.".to_owned())
        } else {
            copy_new(from, to).map_err(|e| format!("{} could not be copied ({e}): nothing was added.", to.display()))
        };
        if let Err(e) = done {
            for f in &made {
                let _ = fs::remove_file(f);
            }
            return Err(e);
        }
        made.push(to.clone());
        if *code
            && to.parent() == Some(home)
            && let Some(n) = to.file_name()
        {
            names.push(n.to_string_lossy().into_owned());
        }
    }
    Ok(names)
}

fn same_bytes(a: &Path, b: &Path) -> bool {
    let size = |p: &Path| fs::metadata(p).map(|m| m.len()).ok();
    size(a).is_some() && size(a) == size(b) && matches!((fs::read(a), fs::read(b)), (Ok(x), Ok(y)) if x == y)
}

/// A file copied whole to a name nothing has yet (under another name until it is all there).
fn copy_new(from: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir)?;
    }
    let part = PathBuf::from(format!("{}.part", to.display()));
    let done = fs::copy(from, &part).and_then(|_| if to.exists() { Err(ErrorKind::AlreadyExists.into()) } else { fs::rename(&part, to) });
    if done.is_err() {
        let _ = fs::remove_file(&part);
    }
    done
}

// ---------------------------------------------------------------------------------------------
// Photos

/// A photo of the game: its file's name is its id.
#[derive(Debug, Clone, PartialEq)]
struct Photo {
    id: String,
    path: PathBuf,
    when: u64,
    bytes: u64,
}

/// The title's own files in the folder of saves in use, when it has been played.
fn storage() -> Option<PathBuf> {
    game_settings_file().ok()?.parent().map(|d| d.join("storage"))
}

/// The number a photo's two files share (`1067863618` of `GA411_1067863618`); none for another file.
fn photo_number(file: &str) -> Option<&str> {
    let (kind, number) = file.strip_prefix("GA")?.split_once('_')?;
    let digits = |s: &str| !s.is_empty() && s.len() <= 20 && s.bytes().all(|b| b.is_ascii_digit());
    (digits(kind) && digits(number)).then_some(number)
}

/// Where the picture is in a photo's file, from the file's beginning: its first byte and its size.
fn picture_in(head: &[u8]) -> Option<(usize, usize)> {
    if !head.starts_with(b"ASAV") {
        return None;
    }
    let mark = head.windows(4).position(|w| w == b"JPEG")?;
    let size = head.get(mark + 8..mark + 12)?;
    let size = u32::from_le_bytes([size[0], size[1], size[2], size[3]]) as usize;
    let at = mark + 12;
    (size > 4 && size <= PHOTO_BYTES && head.get(at..at + 3) == Some(&[0xFF, 0xD8, 0xFF][..])).then_some((at, size))
}

/// The photos in the title's own files, newest first, one for each pair: the wide one (its file is larger).
fn photos(storage: &Path) -> Vec<Photo> {
    let mut all: Vec<(u64, Photo)> = Vec::new();
    for e in fs::read_dir(storage).into_iter().flatten().flatten() {
        let Some(name) = e.file_name().to_str().map(String::from) else { continue };
        let Some(number) = photo_number(&name) else { continue };
        let Ok(m) = e.metadata() else { continue };
        if !m.is_file() {
            continue;
        }
        let mut head = Vec::new();
        let read = fs::File::open(e.path()).and_then(|f| f.take(4096).read_to_end(&mut head));
        let Some((_, bytes)) = read.ok().and_then(|_| picture_in(&head)) else { continue };
        let when = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        let photo = Photo { id: name.clone(), path: e.path(), when, bytes: bytes as u64 };
        match all.iter_mut().find(|(_, p)| photo_number(&p.id) == Some(number)) {
            Some(had) if had.0 < m.len() => *had = (m.len(), photo),
            Some(_) => {}
            None => all.push((m.len(), photo)),
        }
    }
    let mut all: Vec<Photo> = all.into_iter().map(|p| p.1).collect();
    all.sort_by(|a, b| b.when.cmp(&a.when).then(a.id.cmp(&b.id)));
    all
}

/// The picture of a photo, whole; none when the file does not hold one from beginning to end.
fn picture(path: &Path) -> Option<Vec<u8>> {
    if fs::metadata(path).ok()?.len() > 2 * PHOTO_BYTES as u64 {
        return None;
    }
    let raw = fs::read(path).ok()?;
    let (at, size) = picture_in(&raw)?;
    let p = raw.get(at..at + size)?;
    p.ends_with(&[0xFF, 0xD9]).then(|| p.to_vec())
}

fn photos_json(all: &[Photo]) -> String {
    let one = |p: &Photo| format!(r#"{{"id":{},"when":{},"bytes":{}}}"#, json_str(&p.id), p.when, p.bytes);
    format!(r#"{{"kind":"photos","items":[{}]}}"#, all.iter().map(one).collect::<Vec<_>>().join(","))
}

/// One photo as the page shows it (`photo`): only one of the list.
fn photo_json(id: &str) -> String {
    let found = storage().and_then(|s| photos(&s).into_iter().find(|p| p.id == id));
    let url = found.and_then(|p| picture(&p.path)).filter(|p| p.len() <= PHOTO_SHOWN);
    let url = url.map_or("null".to_owned(), |p| format!(r#""data:image/jpeg;base64,{}""#, base64(&p)));
    format!(r#"{{"kind":"photo","id":{},"url":{url}}}"#, json_str(id))
}

/// Base64 (RFC 4648), with its padding.
fn base64(bytes: &[u8]) -> String {
    const SIGNS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let at = |i: usize| u32::from(c.get(i).copied().unwrap_or(0));
        let n = (at(0) << 16) | (at(1) << 8) | at(2);
        for i in 0..4 {
            if i <= c.len() {
                out.push(char::from(SIGNS[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The folder the photos are saved to: Citrone in the player's Pictures.
fn pictures() -> Option<PathBuf> {
    // SAFETY: a path Windows allocates for us, taken and freed by take_string.
    let dir = unsafe { SHGetKnownFolderPath(&FOLDERID_Pictures, KF_FLAG_DEFAULT, None).ok().map(|p| PathBuf::from(take_string(p))) }?;
    (!dir.as_os_str().is_empty()).then(|| dir.join(PHOTO_FOLDER))
}

/// Saves the photos as `.jpg` files in `dir`, dated as they were taken: how many are new there. One saved
/// before is left as it is, and nothing is ever written over.
fn save_photos(list: &[Photo], dir: &Path) -> Result<usize, String> {
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut new = 0;
    for p in list {
        let Some(bytes) = picture(&p.path) else { continue };
        let number = photo_number(&p.id).unwrap_or("0");
        for n in 1..100 {
            let to = dir.join(if n == 1 { format!("Citrone photo {number}.jpg") } else { format!("Citrone photo {number} ({n}).jpg") });
            match fs::File::create_new(&to) {
                Ok(mut f) => {
                    if let Err(e) = f.write_all(&bytes) {
                        drop(f);
                        let _ = fs::remove_file(&to);
                        return Err(format!("{}: {e}", to.display()));
                    }
                    let _ = f.set_modified(UNIX_EPOCH + Duration::from_secs(p.when));
                    new += 1;
                    break;
                }
                // The same picture, saved before.
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                    if fs::read(&to).is_ok_and(|had| had == bytes) {
                        break;
                    }
                }
                Err(e) => return Err(format!("{}: {e}", to.display())),
            }
        }
    }
    Ok(new)
}

/// `photosExport\n<all|id,id..>`.
fn photos_export(what: &str) {
    let Some(dir) = pictures() else { return send(error("Windows did not say where your Pictures are.")) };
    let mut list = storage().map(|s| photos(&s)).unwrap_or_default();
    if what != "all" {
        let ids: HashSet<&str> = what.split(',').map(str::trim).collect();
        list.retain(|p| ids.contains(p.id.as_str()));
    }
    send(match save_photos(&list, &dir) {
        Ok(count) => format!(r#"{{"kind":"photosDone","count":{count},"folder":{},"canOpen":true}}"#, json_path(&dir)),
        Err(e) => error(&format!("The photos could not be saved: {e}")),
    });
}

// ---------------------------------------------------------------------------------------------
// Zip files

/// A zip that came from anywhere, unpacked by this program alone: the names it writes are the ones it
/// checked. Refused whole, before anything is written: a name that leaves the folder or that Windows
/// cannot have, a link, a password, two files with one name, too many files or bytes. A file that turns
/// out larger than it said, or with a wrong checksum, stops it.
pub(crate) mod unzip {
    use std::collections::HashSet;
    use std::fs;
    use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
    use std::path::{Path, PathBuf};

    /// The most it may hold.
    pub(crate) struct Limits {
        pub(crate) files: usize,
        pub(crate) bytes: u64,
    }

    #[derive(Debug, PartialEq)]
    pub(super) struct Entry {
        pub(super) path: PathBuf,
        folder: bool,
        method: u16,
        crc: u32,
        packed: u64,
        size: u64,
        /// Where its own header is.
        at: u64,
    }

    const BROKEN: &str = "The zip is damaged, or not a zip.";

    fn u16_at(b: &[u8], i: usize) -> Option<u16> {
        Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?))
    }

    fn u32_at(b: &[u8], i: usize) -> Option<u32> {
        Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
    }

    /// A name in the zip as a path inside the folder, or none when it is not one Windows can have there.
    pub(super) fn safe_path(name: &str) -> Option<PathBuf> {
        const DEVICES: [&str; 6] = ["con", "prn", "aux", "nul", "conin$", "conout$"];
        let name = name.replace('\\', "/");
        let name = name.strip_suffix('/').unwrap_or(&name);
        if name.is_empty() || name.chars().count() > 200 {
            return None;
        }
        let mut path = PathBuf::new();
        for part in name.split('/') {
            let low = part.split('.').next().unwrap_or("").trim_end().to_lowercase();
            let port = low.strip_prefix("com").or(low.strip_prefix("lpt")).is_some_and(|n| n.chars().count() == 1 && n.starts_with(char::is_numeric));
            let bad = part.is_empty()
                || part.ends_with(['.', ' '])
                || part.chars().any(|c| c.is_control() || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|'))
                || DEVICES.contains(&low.as_str())
                || port;
            if bad {
                return None;
            }
            path.push(part);
        }
        (path.components().count() <= 16).then_some(path)
    }

    /// What the zip holds, every entry checked.
    pub(super) fn list(file: &mut fs::File, most: &Limits) -> Result<Vec<Entry>, String> {
        let broken = || BROKEN.to_owned();
        let len = file.metadata().map_err(|e| e.to_string())?.len();
        // Its end: a record of 22 bytes with a comment of 64 KB at most after it.
        let tail_at = len.saturating_sub(22 + 0xFFFF);
        let mut tail = Vec::new();
        file.seek(SeekFrom::Start(tail_at)).and_then(|_| Read::by_ref(file).take(22 + 0xFFFF).read_to_end(&mut tail)).map_err(|e| e.to_string())?;
        let end = (0..tail.len().saturating_sub(21)).rev().find(|&i| tail[i..].starts_with(b"PK\x05\x06")).ok_or_else(broken)?;
        let end = &tail[end..];
        let count = usize::from(u16_at(end, 10).ok_or_else(broken)?);
        let size = u64::from(u32_at(end, 12).ok_or_else(broken)?);
        let from = u64::from(u32_at(end, 16).ok_or_else(broken)?);
        // The larger kind of zip says so with these; it is past the limits in any case.
        if count == 0xFFFF || size == 0xFFFF_FFFF || from == 0xFFFF_FFFF || count > 2 * most.files {
            return Err("There is too much in the zip.".to_owned());
        }
        if from.checked_add(size).is_none_or(|e| e > len) || size > 64 << 20 {
            return Err(broken());
        }
        let mut book = Vec::new();
        file.seek(SeekFrom::Start(from)).and_then(|_| Read::by_ref(file).take(size).read_to_end(&mut book)).map_err(|e| e.to_string())?;

        let mut all = Vec::new();
        let mut names = HashSet::new();
        let (mut files, mut bytes, mut i) = (0usize, 0u64, 0usize);
        for _ in 0..count {
            let b = book.get(i..).ok_or_else(broken)?;
            if !b.starts_with(b"PK\x01\x02") || b.len() < 46 {
                return Err(broken());
            }
            let short = |at: usize| u16_at(b, at).unwrap_or(0);
            let long = |at: usize| u32_at(b, at).unwrap_or(0);
            let (name_len, extra, comment) = (usize::from(short(28)), usize::from(short(30)), usize::from(short(32)));
            let raw = b.get(46..46 + name_len).ok_or_else(broken)?;
            i += 46 + name_len + extra + comment;
            // Names are in UTF-8 or in an old code page: a letter that is not in the first is a mark of ours.
            let name = String::from_utf8(raw.to_vec()).unwrap_or_else(|_| raw.iter().map(|&c| if c.is_ascii() { char::from(c) } else { '_' }).collect());
            // What macOS adds beside each file.
            if name.starts_with("__MACOSX/") || name.ends_with("/.DS_Store") || name == ".DS_Store" {
                continue;
            }
            let path = safe_path(&name).ok_or("A file in the zip has a name that is not allowed: nothing was unpacked.")?;
            let (flags, system, attributes) = (short(8), short(4) >> 8, long(38));
            if flags & 1 != 0 {
                return Err("The zip has a password: unpack it yourself, then pick its folder.".to_owned());
            }
            // A link: by its Unix mode, or by Windows' own mark.
            let unix = system == 3 || system == 19;
            if (unix && (attributes >> 16) & 0xF000 == 0xA000) || (!unix && attributes & 0x400 != 0) {
                return Err("There is a link in the zip: nothing was unpacked.".to_owned());
            }
            let folder = name.ends_with(['/', '\\']);
            let entry = Entry { path, folder, method: short(10), crc: long(16), packed: u64::from(long(20)), size: u64::from(long(24)), at: u64::from(long(42)) };
            if !matches!(entry.method, 0 | 8) {
                return Err("The zip is packed in a way that is not read here: unpack it yourself, then pick its folder.".to_owned());
            }
            if !folder {
                files += 1;
                bytes = bytes.saturating_add(entry.size);
                // Windows takes two names that differ by their capitals as one.
                if !names.insert(entry.path.to_string_lossy().to_lowercase()) {
                    return Err("Two files in the zip have the same name: nothing was unpacked.".to_owned());
                }
            }
            if files > most.files || bytes > most.bytes {
                return Err("There is too much in the zip.".to_owned());
            }
            all.push(entry);
        }
        Ok(all)
    }

    /// Unpacks `zip` into `to`, a new folder (taken away again when it does not go to the end).
    /// `going(done, all)` in bytes, as it goes: false stops it.
    pub(crate) fn extract(zip: &Path, to: &Path, most: &Limits, going: &mut dyn FnMut(u64, u64) -> bool) -> Result<(), String> {
        let mut file = fs::File::open(zip).map_err(|e| format!("The zip could not be opened: {e}"))?;
        let all = list(&mut file, most)?;
        fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
        let sum: u64 = all.iter().map(|e| e.size).sum();
        let mut done = 0;
        let mut each = || {
            for e in &all {
                if !going(done, sum) {
                    return Err("Stopped: nothing was added.".to_owned());
                }
                one(&mut file, e, &to.join(&e.path))?;
                done += e.size;
            }
            Ok(())
        };
        let result = each();
        if result.is_err() {
            let _ = fs::remove_dir_all(to);
        }
        result
    }

    fn one(file: &mut fs::File, e: &Entry, to: &Path) -> Result<(), String> {
        let why = |x: io::Error| match x.kind() {
            io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof => BROKEN.to_owned(),
            _ => format!("{}: {x}", to.display()),
        };
        if e.folder {
            return fs::create_dir_all(to).map_err(why);
        }
        if let Some(dir) = to.parent() {
            fs::create_dir_all(dir).map_err(why)?;
        }
        let mut head = [0u8; 30];
        file.seek(SeekFrom::Start(e.at)).and_then(|_| file.read_exact(&mut head)).map_err(why)?;
        if !head.starts_with(b"PK\x03\x04") {
            return Err(BROKEN.to_owned());
        }
        let skip = u64::from(u16_at(&head, 26).unwrap_or(0)) + u64::from(u16_at(&head, 28).unwrap_or(0));
        file.seek(SeekFrom::Start(e.at + 30 + skip)).map_err(why)?;
        let packed = BufReader::with_capacity(1 << 16, Read::by_ref(file).take(e.packed));
        let made = fs::File::create_new(to).map_err(why)?;
        let mut out = Out::new(BufWriter::with_capacity(1 << 16, made), e.size);
        let read = if e.method == 0 { stored(packed, &mut out) } else { inflate(packed, &mut out) };
        read.and_then(|()| out.end(e.crc)).map_err(why)
    }

    fn stored<W: Write>(mut from: impl Read, out: &mut Out<W>) -> io::Result<()> {
        let mut buf = [0u8; 1 << 14];
        loop {
            let n = from.read(&mut buf)?;
            if n == 0 {
                return Ok(());
            }
            for &b in &buf[..n] {
                out.put(b)?;
            }
        }
    }

    fn bad() -> io::Error {
        io::ErrorKind::InvalidData.into()
    }

    /// Where the bytes go: never more than the entry said, with the last 32 KB at hand (DEFLATE copies
    /// from them) and the checksum.
    pub(super) struct Out<W: Write> {
        to: W,
        last: Vec<u8>,
        made: u64,
        size: u64,
        crc: u32,
        table: [u32; 256],
    }

    impl<W: Write> Out<W> {
        pub(super) fn new(to: W, size: u64) -> Self {
            let mut table = [0u32; 256];
            for (i, t) in table.iter_mut().enumerate() {
                let mut c = i as u32;
                for _ in 0..8 {
                    c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
                }
                *t = c;
            }
            Out { to, last: vec![0; 1 << 15], made: 0, size, crc: !0, table }
        }

        fn put(&mut self, b: u8) -> io::Result<()> {
            if self.made == self.size {
                return Err(bad());
            }
            self.last[(self.made & 0x7FFF) as usize] = b;
            self.made += 1;
            self.crc = self.table[((self.crc ^ u32::from(b)) & 0xFF) as usize] ^ (self.crc >> 8);
            self.to.write_all(&[b])
        }

        fn again(&mut self, back: u64, count: usize) -> io::Result<()> {
            if back == 0 || back > self.made || back > 1 << 15 {
                return Err(bad());
            }
            for _ in 0..count {
                let b = self.last[((self.made - back) & 0x7FFF) as usize];
                self.put(b)?;
            }
            Ok(())
        }

        /// All of it, and with the right checksum.
        pub(super) fn end(mut self, crc: u32) -> io::Result<()> {
            self.to.flush()?;
            if self.made == self.size && !self.crc == crc { Ok(()) } else { Err(bad()) }
        }
    }

    /// The packed bytes, a few bits at a time.
    struct Bits<R: Read> {
        from: R,
        hold: u32,
        have: u32,
    }

    impl<R: Read> Bits<R> {
        fn byte(&mut self) -> io::Result<u8> {
            let mut b = [0u8];
            self.from.read_exact(&mut b)?;
            Ok(b[0])
        }

        /// The next `n` bits (16 at most).
        fn take(&mut self, n: u32) -> io::Result<u32> {
            while self.have < n {
                self.hold |= u32::from(self.byte()?) << self.have;
                self.have += 8;
            }
            let v = self.hold & ((1 << n) - 1);
            self.hold >>= n;
            self.have -= n;
            Ok(v)
        }
    }

    /// A Huffman code: how many symbols have each length, and the symbols in order.
    struct Code {
        count: [u16; 16],
        symbol: Vec<u16>,
    }

    impl Code {
        /// From each symbol's length (0: not used); an error when the lengths do not make a code.
        fn new(lengths: &[u8]) -> io::Result<Code> {
            let mut count = [0u16; 16];
            for &l in lengths {
                count[usize::from(l)] += 1;
            }
            count[0] = 0;
            let mut left = 1i32;
            for &c in &count[1..] {
                left = (left << 1) - i32::from(c);
                if left < 0 {
                    return Err(bad());
                }
            }
            let mut symbol = Vec::with_capacity(lengths.len());
            for len in 1..16u8 {
                symbol.extend((0u16..).zip(lengths).filter(|(_, l)| **l == len).map(|(s, _)| s));
            }
            Ok(Code { count, symbol })
        }

        fn next<R: Read>(&self, bits: &mut Bits<R>) -> io::Result<usize> {
            let (mut code, mut first, mut index) = (0u32, 0u32, 0u32);
            for &count in &self.count[1..] {
                let count = u32::from(count);
                code |= bits.take(1)?;
                // `code` is never less than `first` here.
                if code - first < count {
                    return self.symbol.get((index + code - first) as usize).map(|&s| usize::from(s)).ok_or_else(bad);
                }
                index += count;
                first = (first + count) << 1;
                code <<= 1;
            }
            Err(bad())
        }
    }

    /// DEFLATE (RFC 1951).
    pub(super) fn inflate<W: Write>(from: impl Read, out: &mut Out<W>) -> io::Result<()> {
        const LENGTH: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
        const LENGTH_MORE: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
        const BACK: [u16; 30] = [
            1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
        ];
        const BACK_MORE: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];
        const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
        let mut bits = Bits { from, hold: 0, have: 0 };
        loop {
            let last = bits.take(1)? == 1;
            let (symbols, backs) = match bits.take(2)? {
                0 => {
                    // As it is: from the next whole byte, its length and the length turned over.
                    bits.hold = 0;
                    bits.have = 0;
                    let len = bits.take(16)?;
                    if bits.take(16)? != (!len & 0xFFFF) {
                        return Err(bad());
                    }
                    for _ in 0..len {
                        let b = bits.byte()?;
                        out.put(b)?;
                    }
                    if last {
                        return Ok(());
                    }
                    continue;
                }
                1 => {
                    let mut lengths = [8u8; 288];
                    lengths[144..256].fill(9);
                    lengths[256..280].fill(7);
                    (Code::new(&lengths)?, Code::new(&[5; 30])?)
                }
                2 => {
                    let symbols = bits.take(5)? as usize + 257;
                    let backs = bits.take(5)? as usize + 1;
                    let count = bits.take(4)? as usize + 4;
                    if symbols > 286 || backs > 30 {
                        return Err(bad());
                    }
                    let mut lengths = [0u8; 19];
                    for &at in &ORDER[..count] {
                        lengths[at] = bits.take(3)? as u8;
                    }
                    let code = Code::new(&lengths)?;
                    let mut lengths: Vec<u8> = Vec::with_capacity(symbols + backs);
                    while lengths.len() < symbols + backs {
                        let (value, times) = match code.next(&mut bits)? {
                            16 => (*lengths.last().ok_or_else(bad)?, 3 + bits.take(2)?),
                            17 => (0, 3 + bits.take(3)?),
                            18 => (0, 11 + bits.take(7)?),
                            l => (l as u8, 1),
                        };
                        lengths.extend(std::iter::repeat_n(value, times as usize));
                    }
                    if lengths.len() > symbols + backs || lengths[256] == 0 {
                        return Err(bad());
                    }
                    (Code::new(&lengths[..symbols])?, Code::new(&lengths[symbols..])?)
                }
                _ => return Err(bad()),
            };
            loop {
                match symbols.next(&mut bits)? {
                    256 => break,
                    s if s < 256 => out.put(s as u8)?,
                    s => {
                        let i = s - 257;
                        let (base, more) = (*LENGTH.get(i).ok_or_else(bad)?, *LENGTH_MORE.get(i).ok_or_else(bad)?);
                        let count = u32::from(base) + bits.take(u32::from(more))?;
                        let i = backs.next(&mut bits)?;
                        let (base, more) = (*BACK.get(i).ok_or_else(bad)?, *BACK_MORE.get(i).ok_or_else(bad)?);
                        let back = u32::from(base) + bits.take(u32::from(more))?;
                        out.again(u64::from(back), count as usize)?;
                    }
                }
            }
            if last {
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hle-library-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The first bytes of a program file for a kind of processor (0x8664: 64-bit).
    fn program(machine: u16, more: &[u8]) -> Vec<u8> {
        let mut b = vec![0u8; 0x80];
        b[..2].copy_from_slice(b"MZ");
        b[0x3C] = 0x40;
        b[0x40..0x44].copy_from_slice(b"PE\0\0");
        b[0x44..0x46].copy_from_slice(&machine.to_le_bytes());
        b.extend_from_slice(more);
        b
    }

    fn crc(bytes: &[u8]) -> u32 {
        let mut c = !0u32;
        for b in bytes {
            c ^= u32::from(*b);
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }

    /// A file of a zip: its name, how it is packed, what is written, what it unpacks to, its mode.
    type Entry<'a> = (&'a str, u16, &'a [u8], &'a [u8], u32);

    /// A zip of `(name, method, packed, unpacked, unix mode)`.
    fn zip(entries: &[Entry]) -> Vec<u8> {
        let (mut out, mut book): (Vec<u8>, Vec<u8>) = (Vec::new(), Vec::new());
        for (name, method, packed, plain, mode) in entries {
            let at = out.len() as u32;
            // From "version needed" to the length of the extra field: the same in both headers.
            let mut same: Vec<u8> = vec![20, 0, 0, 0];
            same.extend(method.to_le_bytes());
            same.extend([0u8; 4]);
            same.extend(crc(plain).to_le_bytes());
            same.extend((packed.len() as u32).to_le_bytes());
            same.extend((plain.len() as u32).to_le_bytes());
            same.extend((name.len() as u16).to_le_bytes());
            same.extend([0u8; 2]);
            out.extend(b"PK\x03\x04");
            out.extend(&same);
            out.extend(name.as_bytes());
            out.extend(*packed);
            book.extend(b"PK\x01\x02");
            book.extend([20, 3]);
            book.extend(&same);
            book.extend([0u8; 6]);
            book.extend((mode << 16).to_le_bytes());
            book.extend(at.to_le_bytes());
            book.extend(name.as_bytes());
        }
        let at = out.len() as u32;
        out.extend(&book);
        out.extend(b"PK\x05\x06\0\0\0\0");
        out.extend((entries.len() as u16).to_le_bytes());
        out.extend((entries.len() as u16).to_le_bytes());
        out.extend((book.len() as u32).to_le_bytes());
        out.extend(at.to_le_bytes());
        out.extend([0u8; 2]);
        out
    }

    const MOST: unzip::Limits = unzip::Limits { files: 10, bytes: 10_000 };

    fn unpack(dir: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
        let (file, to) = (dir.join("in.zip"), dir.join("out"));
        let _ = fs::remove_dir_all(&to);
        fs::write(&file, bytes).unwrap();
        unzip::extract(&file, &to, &MOST, &mut |_, _| true).map(|()| to)
    }

    /// A zip is unpacked as it was packed: a file as it is, one packed with codes of its own (made by
    /// another program), one with the fixed codes.
    #[test]
    fn a_zip_is_unpacked() {
        const PACKED: &str = "9594510ec2201044ff3dc51ec00f16160ac7a995a68d288992f4fada1bf87ec9643299c74edb5f559cf455c65665dd5bbdcab18f4d8efebe7f7e8ff390a53fabdce6e57169a75a91da90bab02409c97d44f2c0dc8d654fac98cc5a5707997ae86f064941b205a2856c7d84fe99e50fdee05f835705f99a41ffccf247cffa8913eb3f41be09fa4f30ff04fbc9b0ff02f99644f7017e5075f00254e18929bd61f5702434d015323a73f1ff1dfd02";
        let packed: Vec<u8> = (0..PACKED.len() / 2).map(|i| u8::from_str_radix(&PACKED[2 * i..2 * i + 2], 16).unwrap()).collect();
        let text: String = (0..40).map(|i| format!("line {} of the file, with words that come back\n", i * i)).collect();
        let dir = folder("unzip");
        let short = [0x4b, 0x4c, 0x4a, 0x4e, 0x44, 0x45, 0x8a, 0x00];
        let entries: [Entry; 4] = [
            ("Mod/", 0, b"", b"", 0o40755),
            ("Mod/read me.txt", 8, &packed, text.as_bytes(), 0o100644),
            ("Mod/data/a.ini", 0, b"on=1", b"on=1", 0o100644),
            ("Mod/b.ini", 8, &short, b"abcabcabcabcabcabc!", 0o100644),
        ];
        let to = unpack(&dir, &zip(&entries)).unwrap();
        assert_eq!(fs::read_to_string(to.join("Mod").join("read me.txt")).unwrap(), text);
        assert_eq!(fs::read(to.join("Mod").join("data").join("a.ini")).unwrap(), b"on=1");
        assert_eq!(fs::read(to.join("Mod").join("b.ini")).unwrap(), b"abcabcabcabcabcabc!");
        // Stopped: nothing is left.
        let _ = fs::remove_dir_all(&to);
        assert!(unzip::extract(&dir.join("in.zip"), &to, &MOST, &mut |got, _| got == 0).is_err());
        assert!(!to.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    /// What a zip may not do: leave the folder, bring a link, a name Windows cannot have or has twice, more
    /// than the most, more bytes than it said, other bytes than it said.
    #[test]
    fn a_bad_zip_is_refused_whole() {
        let dir = folder("badzip");
        let good = ("ok.txt", 0u16, &b"fine"[..], &b"fine"[..], 0o100644u32);
        for name in ["../out.txt", "a/../../b", "/etc/x", "\\x", "C:\\x", "C:x", "a//b", "con", "a/NUL.txt", "com1.log", "a.", "a ", "a?b", "x\u{1}y", "."] {
            let r = unpack(&dir, &zip(&[good, (name, 0, b"x", b"x", 0o100644)]));
            assert!(r.is_err(), "{name}");
            assert!(!dir.join("out").exists(), "{name}");
        }
        let link = ("link", 0u16, &b"C:\\Windows"[..], &b"C:\\Windows"[..], 0o120777u32);
        assert!(unpack(&dir, &zip(&[good, link])).is_err_and(|e| e.contains("link")));
        assert!(unpack(&dir, &zip(&[good, ("OK.TXT", 0, b"x", b"x", 0o100644)])).is_err());
        let large = vec![0u8; 10_001];
        assert!(unpack(&dir, &zip(&[("large", 0, &large, &large, 0o100644)])).is_err_and(|e| e.contains("too much")));
        let many: Vec<String> = (0..11).map(|i| format!("f{i}")).collect();
        let many: Vec<Entry> = many.iter().map(|n| (n.as_str(), 0u16, &b""[..], &b""[..], 0o100644u32)).collect();
        assert!(unpack(&dir, &zip(&many)).is_err_and(|e| e.contains("too much")));
        // Its size says 3 and 4 come; then as many come, but not the ones of the checksum.
        assert!(unpack(&dir, &zip(&[good, ("lie", 0, b"abcd", b"abc", 0o100644)])).is_err());
        assert!(unpack(&dir, &zip(&[good, ("lie", 0, b"abd", b"abc", 0o100644)])).is_err());
        assert!(!dir.join("out").exists());
        assert!(unpack(&dir, b"not a zip at all").is_err());
        assert!(unpack(&dir, b"").is_err());
        assert_eq!(unzip::safe_path("Mod\\data/a b.ini"), Some(["Mod", "data", "a b.ini"].iter().collect()));
        assert_eq!(unzip::safe_path("command.txt"), Some(PathBuf::from("command.txt")));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mods_are_listed_and_turned_off_and_on() {
        assert_eq!(mod_name("trainer.asi"), Some(("trainer.asi", true)));
        assert_eq!(mod_name("Trainer.DLL.off"), Some(("Trainer.DLL", false)));
        assert_eq!(mod_name("trainer.ini"), None);
        assert_eq!(mod_name(".asi"), None);
        assert_eq!(mod_name("\u{e9}.off"), None);

        let dir = folder("mods");
        let folders = mod_folders(Some(&dir.join("copy")), "release", &dir.join("local"));
        let (beside, home) = (folders[1].clone(), folders[2].clone());
        assert!(home.ends_with("hle\\mods") && beside.ends_with("target\\release\\mods"));
        assert!(read_mods(&folders).is_empty());
        fs::create_dir_all(&beside).unwrap();
        fs::create_dir_all(home.join("trainer")).unwrap();
        fs::write(home.join("trainer.asi"), b"12345").unwrap();
        fs::write(home.join("trainer.ini"), b"1").unwrap();
        fs::write(home.join("trainer").join("a.dat"), b"22").unwrap();
        fs::write(home.join("notes.txt"), b"nothing of a mod's").unwrap();
        fs::write(home.join("camera.dll"), b"1").unwrap();
        fs::write(beside.join("camera.dll"), b"123").unwrap();
        let m = |name: &str, on, files, bytes| Mod { name: name.to_owned(), on, files, bytes };
        assert_eq!(read_mods(&folders), [m("camera.dll", true, 1, 3), m("trainer.asi", true, 3, 8)]);

        // Off in both folders, nothing deleted; on again.
        set_mod(&folders, "camera.dll", false).unwrap();
        assert!(home.join("camera.dll.off").is_file() && beside.join("camera.dll.off").is_file());
        assert_eq!(read_mods(&folders)[0], m("camera.dll", false, 1, 3));
        set_mod(&folders, "camera.dll", false).unwrap();
        set_mod(&folders, "CAMERA.dll", true).unwrap();
        assert_eq!(read_mods(&folders)[0], m("camera.dll", true, 1, 3));
        // Never over another file; only a mod of the list.
        fs::write(home.join("trainer.asi.off"), b"an older one").unwrap();
        assert!(set_mod(&folders, "trainer.asi", false).is_err());
        assert_eq!(fs::read(home.join("trainer.asi.off")).unwrap(), b"an older one");
        assert!(set_mod(&folders, "..\\mods\\camera.dll", false).is_err());
        assert!(set_mod(&folders, "gone.asi", false).is_err());

        let said = [ModSaid { name: "trainer".to_owned(), ok: false, error: "It \"failed\".".to_owned() }];
        let j = mods_json(&home, &read_mods(&folders), &said);
        assert!(j.contains(r#""name":"camera.dll","on":true,"files":1,"bytes":3,"code":true,"last":null}"#), "{j}");
        assert!(j.contains(r#""last":{"ok":false,"error":"It \"failed\"."}}]}"#), "{j}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_mod_is_added_without_writing_over() {
        let dir = folder("modadd");
        let home = dir.join("home");
        let good = program(0x8664, b"one");
        let old = program(0x14C, b"32-bit");
        let file = dir.join("My mod.zip");
        let pack = |code: &[u8]| {
            zip(&[
                ("My mod/readme.txt", 0, b"hello", b"hello", 0),
                ("My mod/x64/fly.asi", 0, code, code, 0),
                ("My mod/x64/fly.ini", 0, b"speed=1", b"speed=1", 0),
                ("My mod/x64/old.dll", 0, &old, &old, 0),
                ("My mod/x64/fly/map.dat", 0, b"map", b"map", 0),
            ])
        };
        fs::write(&file, pack(&good)).unwrap();
        assert_eq!(add_one(&file, &home), Ok(vec!["fly.asi".to_owned()]));
        assert_eq!(fs::read(home.join("fly.asi")).unwrap(), good);
        assert!(home.join("fly.ini").is_file() && home.join("fly").join("map.dat").is_file());
        assert!(!home.join("old.dll").exists(), "a 32-bit file was copied");
        // Again: nothing new, on or off.
        assert_eq!(add_one(&file, &home), Ok(Vec::new()));
        set_mod(std::slice::from_ref(&home), "fly.asi", false).unwrap();
        assert_eq!(add_one(&file, &home), Ok(Vec::new()));
        // Another one with the same name: refused, and the old one stays.
        fs::write(&file, pack(&program(0x8664, b"two"))).unwrap();
        assert!(add_one(&file, &home).is_err());
        assert_eq!(fs::read(home.join("fly.asi.off")).unwrap(), good);
        assert!(!home.join("fly.asi").exists());

        // A folder; one file; what is no mod.
        let from = dir.join("from");
        fs::create_dir_all(&from).unwrap();
        assert!(add_one(&from, &home).is_err());
        fs::write(from.join("jump.dll"), &old).unwrap();
        assert!(add_one(&from, &home).is_err_and(|e| e.contains("64-bit")));
        fs::write(from.join("jump.dll"), &good).unwrap();
        assert_eq!(add_one(&from, &home), Ok(vec!["jump.dll".to_owned()]));
        fs::write(from.join("run.asi"), &good).unwrap();
        assert_eq!(add_one(&from.join("run.asi"), &home), Ok(vec!["run.asi".to_owned()]));
        assert!(add_one(&dir.join("photo.png"), &home).is_err());
        // Two mods, each in a folder of its own: which one is not guessed.
        for one in ["a", "b"] {
            fs::create_dir_all(dir.join("two").join(one)).unwrap();
            fs::write(dir.join("two").join(one).join("m.asi"), &good).unwrap();
        }
        assert!(add_one(&dir.join("two"), &home).is_err_and(|e| e.contains("more than one")));
        assert!(fs::read_dir(&home).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".part")));
        let _ = fs::remove_dir_all(&dir);
    }

    /// A photo's file as the game writes it, with `picture` in it.
    fn photo_file(picture: &[u8], room: usize) -> Vec<u8> {
        let mut b = b"ASAV".to_vec();
        b.resize(384, 0);
        b.extend(b"JPEG");
        b.extend((room as u32).to_le_bytes());
        b.extend((picture.len() as u32).to_le_bytes());
        b.extend(picture);
        b.resize(396 + room, 0);
        b
    }

    #[test]
    fn photos_are_found_and_saved_once() {
        let dir = folder("photos");
        let (storage, to) = (dir.join("storage"), dir.join("Pictures"));
        fs::create_dir_all(storage.join("settings")).unwrap();
        let (wide, square) = (b"\xFF\xD8\xFFwide picture\xFF\xD9", b"\xFF\xD8\xFFsquare one, longer than it\xFF\xD9");
        fs::write(storage.join("GA411_1067863618"), photo_file(wide, 900)).unwrap();
        fs::write(storage.join("GA811_1067863618"), photo_file(square, 500)).unwrap();
        fs::write(storage.join("GA412_75029864"), photo_file(square, 900)).unwrap();
        fs::write(storage.join("GA411_1"), b"ASAV with no picture").unwrap();
        fs::write(storage.join("OTHER_1"), photo_file(wide, 900)).unwrap();
        for (f, when) in [("GA411_1067863618", 1_796_680_558), ("GA412_75029864", 1_797_212_530)] {
            let f = fs::OpenOptions::new().write(true).open(storage.join(f)).unwrap();
            f.set_modified(UNIX_EPOCH + Duration::from_secs(when)).unwrap();
        }
        let all = photos(&storage);
        assert_eq!(all.iter().map(|p| (p.id.as_str(), p.when, p.bytes)).collect::<Vec<_>>(),
            [("GA412_75029864", 1_797_212_530, square.len() as u64), ("GA411_1067863618", 1_796_680_558, wide.len() as u64)]);
        assert_eq!(photos_json(&all[..1]), format!(r#"{{"kind":"photos","items":[{{"id":"GA412_75029864","when":1797212530,"bytes":{}}}]}}"#, square.len()));
        assert_eq!(picture(&all[1].path).as_deref(), Some(&wide[..]));

        // Another picture has the name already: it stays, and the photo takes the next name.
        fs::create_dir_all(&to).unwrap();
        fs::write(to.join("Citrone photo 1067863618.jpg"), b"the player's own").unwrap();
        assert_eq!(save_photos(&all, &to), Ok(2));
        assert_eq!(fs::read(to.join("Citrone photo 1067863618.jpg")).unwrap(), b"the player's own");
        assert_eq!(fs::read(to.join("Citrone photo 1067863618 (2).jpg")).unwrap(), wide);
        let taken = fs::metadata(to.join("Citrone photo 75029864.jpg")).unwrap().modified().unwrap();
        assert_eq!(taken.duration_since(UNIX_EPOCH).unwrap().as_secs(), 1_797_212_530);
        // Saved before: nothing new.
        assert_eq!(save_photos(&all, &to), Ok(0));
        assert_eq!(fs::read_dir(&to).unwrap().count(), 3);
        // The game's files are as they were.
        assert_eq!(fs::read(storage.join("GA411_1067863618")).unwrap(), photo_file(wide, 900));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_picture_that_is_cut_is_not_one() {
        let mut b = photo_file(b"\xFF\xD8\xFF123\xFF\xD9", 100);
        assert_eq!(picture_in(&b), Some((396, 8)));
        b[392] = 7;
        let f = std::env::temp_dir().join(format!("hle-library-cut-{}", std::process::id()));
        fs::write(&f, &b).unwrap();
        assert_eq!(picture(&f), None);
        let _ = fs::remove_file(&f);
        assert_eq!(picture_in(b"ASAV"), None);
        assert_eq!(photo_number("GA411_1067863618"), Some("1067863618"));
        assert_eq!(photo_number("GA411_../x"), None);
        assert_eq!(photo_number("GAx_1"), None);
    }

    #[test]
    fn base64_is_the_usual_one() {
        for (plain, said) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("foobar", "Zm9vYmFy")] {
            assert_eq!(base64(plain.as_bytes()), said);
        }
    }
}
