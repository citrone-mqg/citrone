//! The Saves tab: where the next start keeps the game's saves, what is in them (read from each save's
//! own header, as the game's load menu shows it: its name and when it was saved), the other folders of
//! saves found on this PC, and a backup.
//!
//! The engine keeps a title's saves in `<data>\<title id>\saves` (`crates/hle-system`, `xgamesave.rs`):
//! `<user>\<configuration>\<container>~<hash>\v<n>\` with `manifest` (the container's name and its
//! blobs' names) and the blobs `0`, `1`, ... The newest `v<n>` is the save. A container of the game's
//! (`SARC0000`... `SARC0015`) holds "Save Game Data" (blob 0, the game's own, not read here) and
//! "Save Game Header" (blob 1): version 6, the data's size, the time of the save (Unix seconds, at
//! byte 16) and the name the load menu shows (UTF-16 from byte 36). The completion and the time played
//! are in the game's data only, which the game keeps closed: not shown.
//!
//! `<data>` is what the start uses: the folder picked on the Saves tab or `HLE_DATA_DIR` in the Extra settings, else
//! `data_dir` of the settings file (hle.toml), else `%LOCALAPPDATA%\hle\data`. Not `HLE_DATA_DIR` in Windows' own
//! environment: `play.ps1` starts the engine without it.
//!
//! A backup, or the saves a zip brought (`%LOCALAPPDATA%\hle\save-imports\<when>`, a data folder too),
//! may have a name the player gave it: `name.txt` in its folder, which keeps its own name.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{json_path, json_str};

/// One save, as the page shows it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Save {
    /// The container's name (`SARC0015`).
    pub container: String,
    /// The name the game shows ("(Autosave) Prologue"), or the container's when it has no header.
    pub name: String,
    /// When it was saved, Unix seconds (the header's, else the file's).
    pub when: u64,
    pub bytes: u64,
}

/// The folder of the engine's only user (`xuser.rs`, its XUID): the saves under another one are not
/// listed by the game.
const USER: &str = "0009000000000001";
/// A name the player gives: at most this many letters.
const NAME_AT_MOST: usize = 60;

/// A folder of a title's data: `<data>\<title id>`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Place {
    pub data: PathBuf,
    pub title: String,
    pub saves: Vec<Save>,
    /// The title's own settings saved there (its settings profile).
    pub profile: bool,
    /// It has saves, and all of them are under another player's folder: the game will not list them.
    pub other_profile: bool,
    /// The name the player gave it ("" for none).
    pub name: String,
}

impl Place {
    pub(crate) fn newest(&self) -> u64 {
        self.saves.iter().map(|s| s.when).max().unwrap_or(0)
    }
}

fn unix(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// A title id: 8 hex digits (the folder the engine names after it).
fn is_title(name: &str) -> bool {
    name.len() == 8 && name.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The name and the time of a "Save Game Header" blob.
pub(crate) fn read_header(b: &[u8]) -> Option<(String, u64)> {
    if b.len() < 40 || u32::from_le_bytes(b[0..4].try_into().ok()?) != 6 {
        return None;
    }
    let when = u64::from(u32::from_le_bytes(b[16..20].try_into().ok()?));
    let units: Vec<u16> = b[36..].as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|&u| u != 0).collect();
    let name = String::from_utf16_lossy(&units).trim().to_string();
    (!name.is_empty()).then_some((name, when))
}

/// The newest version of a container: its folder `v<n>` with the highest n that has a manifest.
fn newest_version(container: &Path) -> Option<PathBuf> {
    fs::read_dir(container)
        .ok()?
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let n: u64 = e.file_name().to_str()?.strip_prefix('v')?.parse().ok()?;
            e.path().join("manifest").is_file().then_some((n, e.path()))
        })
        .max_by_key(|(n, _)| *n)
        .map(|(_, p)| p)
}

/// The saves of `<data>\<title>\saves`, newest first.
pub(crate) fn read_place(data: &Path, title: &str) -> Place {
    let mut place = Place {
        data: data.to_path_buf(),
        title: title.to_string(),
        saves: Vec::new(),
        profile: false,
        other_profile: false,
        name: name_of(data),
    };
    let mut own = false;
    let root = data.join(title).join("saves");
    let mut containers = Vec::new();
    for user in fs::read_dir(&root).into_iter().flatten().flatten() {
        for config in fs::read_dir(user.path()).into_iter().flatten().flatten() {
            for c in fs::read_dir(config.path()).into_iter().flatten().flatten() {
                containers.push(c.path());
            }
        }
    }
    for c in containers {
        let file = c.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let name = file.split('~').next().unwrap_or(&file).to_string();
        let Some(v) = newest_version(&c) else { continue };
        if name.to_ascii_lowercase().contains("settings") {
            place.profile = true;
            continue;
        }
        let manifest = fs::read(v.join("manifest")).unwrap_or_default();
        let manifest = String::from_utf8_lossy(&manifest);
        // The game's saves: the containers with a header blob.
        if !manifest.contains("Header") {
            continue;
        }
        // A save has a header the game wrote with the game's state in bytes 20-31; the player's
        // profile has the same header with those bytes empty.
        let head = fs::read(v.join("1")).unwrap_or_default();
        let profile = head.len() >= 32 && head[20..32].iter().all(|&b| b == 0);
        let Some((shown, when)) = read_header(&head).filter(|_| !profile) else {
            place.profile = true;
            continue;
        };
        let bytes: u64 = fs::read_dir(&v).into_iter().flatten().flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum();
        let file_time = fs::metadata(v.join("0")).and_then(|m| m.modified()).map(unix).unwrap_or(0);
        place.saves.push(Save { container: name, name: shown, when: if when > 0 { when } else { file_time }, bytes });
        own |= c.strip_prefix(&root).is_ok_and(|p| p.starts_with(USER));
    }
    place.other_profile = !place.saves.is_empty() && !own;
    place.saves.sort_by(|a, b| b.when.cmp(&a.when).then(a.container.cmp(&b.container)));
    place
}

/// The title folders in a data folder.
fn titles(data: &Path) -> Vec<String> {
    let mut t: Vec<String> = fs::read_dir(data)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str().map(String::from))
        .filter(|n| is_title(n) && data.join(n).join("saves").is_dir())
        .collect();
    t.sort();
    t
}

/// The data folder of the next start, and what said so.
pub(crate) fn data_dir(more: &str, config: Option<&Path>, local: &Path) -> (PathBuf, &'static str) {
    let from_more = more
        .split(';')
        .filter_map(|p| p.split_once('='))
        .filter(|(k, _)| k.trim().eq_ignore_ascii_case("HLE_DATA_DIR"))
        .map(|(_, v)| v.trim().trim_matches('"').to_string())
        .next_back()
        .filter(|v| !v.is_empty());
    if let Some(d) = from_more {
        return (PathBuf::from(d), "Extra settings (HLE_DATA_DIR)");
    }
    if let Some(cfg) = config
        && let Some(d) = toml_text(&fs::read_to_string(cfg).unwrap_or_default(), "data_dir")
    {
        let d = PathBuf::from(d);
        let d = if d.is_absolute() { d } else { cfg.parent().map(|p| p.join(&d)).unwrap_or(d) };
        return (d, "the settings file (data_dir)");
    }
    (local.join("hle").join("data"), "the default")
}

/// A `key = "value"` or `key = 'value'` of hle.toml, as `play.ps1` takes it for the start: all that is between the quotes
/// (a `#` too), `\\` between double ones being one backslash. `None` when it is not there, or empty.
pub(crate) fn toml_text(text: &str, key: &str) -> Option<String> {
    text.lines()
        .find_map(|l| {
            let v = l.trim_start().strip_prefix(key)?.trim_start().strip_prefix('=')?.trim_start();
            let quote = v.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            let (inside, _) = v[1..].split_once(quote)?;
            Some(if quote == '"' { inside.replace("\\\\", "\\") } else { inside.to_owned() })
        })
        .filter(|v| !v.is_empty())
}

/// Folders no save can be in (other programs' caches, Windows' packages, build outputs): not looked
/// into, so that a search of `%LOCALAPPDATA%` takes a second, not half a minute.
const NOT_IN: &[&str] = &[
    "temp", "packages", "google", "mozilla", "nvidia", "amd", "cache", "caches", "crashdumps", "d3dscache",
    "target", ".git", "node_modules", "repos", "pip", "npm-cache", "cargo", "rustup", "python", "android", "pub", "unity",
    "electron", "squirreltemp", "connecteddevicesplatform", "webview2", "ebwebview", "gpucache", "code cache", "jetbrains",
    "yarn", "go-build", "nuget", "docker", "pnpm", "overwolf", "spotify", "discord", "logs", "launcher-webview",
    "launcher-webview-shot", "downloads",
];

/// The data folders the starts on this PC used, from their logs: the engine writes
/// `title <id>, storage <data>\<id>/storage (... MB)` at the beginning of each start's output
/// (`%LOCALAPPDATA%\hle\logs\run-*.log`). The newest logs first; each read only at its start.
pub(crate) fn from_logs(logs: &Path, most: usize) -> Vec<PathBuf> {
    let mut files: Vec<(SystemTime, PathBuf)> = fs::read_dir(logs)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_ascii_lowercase();
            n.starts_with("run-") && n.ends_with(".log")
        })
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    let mut found: Vec<PathBuf> = Vec::new();
    for (_, f) in files.into_iter().take(most) {
        let Ok(mut file) = fs::File::open(&f) else { continue };
        let mut head = vec![0u8; 256 * 1024];
        let n = std::io::Read::read(&mut file, &mut head).unwrap_or(0);
        let text = String::from_utf8_lossy(&head[..n]);
        for line in text.lines().filter(|l| l.contains(", storage ")) {
            let Some(rest) = line.split(", storage ").nth(1) else { continue };
            let path = rest.rsplit_once(" (").map_or(rest, |(p, _)| p).trim();
            // `<data>\<id>/storage`: the data folder is two up.
            let Some(data) = Path::new(path).parent().and_then(Path::parent) else { continue };
            if !data.as_os_str().is_empty() && !found.iter().any(|d| same(d, data)) {
                found.push(data.to_path_buf());
            }
        }
    }
    found
}

/// The data folders under `root`, at most `depth` folders down: a folder named as a title id (8 hex
/// digits) with `saves` in it is a title's data, and its parent the data folder.
fn search(root: &Path, depth: usize, until: std::time::Instant, out: &mut Vec<PathBuf>) {
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, d)) = stack.pop() {
        if std::time::Instant::now() > until {
            return;
        }
        for e in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let Ok(kind) = e.file_type() else { continue };
            // Not into links (a junction can loop).
            if !kind.is_dir() || kind.is_symlink() {
                continue;
            }
            let name = e.file_name().to_string_lossy().to_string();
            if is_title(&name) && e.path().join("saves").is_dir() {
                if !out.iter().any(|o| same(o, &dir)) {
                    out.push(dir.clone());
                }
                continue;
            }
            if d + 1 < depth && !NOT_IN.contains(&name.to_ascii_lowercase().as_str()) {
                stack.push((e.path(), d + 1));
            }
        }
    }
}

/// Every folder of saves found on this PC: the data folders named by the starts' logs, then those
/// found under each `(root, depth)` (searched until `until`). Each holds a save the game wrote (its
/// header read); the one in use (`skip`) is left out. Newest first.
pub(crate) fn find_all(known: &[PathBuf], roots: &[(PathBuf, usize)], until: std::time::Instant, skip: &Path) -> Vec<Place> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    for k in known {
        if !dirs.iter().any(|d| same(d, k)) {
            dirs.push(k.clone());
        }
    }
    for (root, depth) in roots {
        search(root, *depth, until, &mut dirs);
    }
    let mut found: Vec<Place> = Vec::new();
    for dir in dirs.iter().filter(|d| !same(d, skip)) {
        for t in titles(dir) {
            let p = read_place(dir, &t);
            if !p.saves.is_empty() && !found.iter().any(|f| same(&f.data, &p.data) && f.title == p.title) {
                found.push(p);
            }
        }
    }
    found.sort_by_key(|p| std::cmp::Reverse(p.newest()));
    found
}

fn same(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().trim_end_matches(['\\', '/']).to_ascii_lowercase();
    norm(a) == norm(b)
}

/// A folder copied whole (its files and folders).
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<u64> {
    fs::create_dir_all(to)?;
    let mut n = 0;
    for e in fs::read_dir(from)? {
        let e = e?;
        let target = to.join(e.file_name());
        if e.file_type()?.is_dir() {
            n += copy_tree(&e.path(), &target)?;
        } else {
            fs::copy(e.path(), &target)?;
            n += 1;
        }
    }
    Ok(n)
}

/// Where backups go: `%LOCALAPPDATA%\hle\save-backups\<when>` (a data folder of its own: the found
/// folders list it, and Copy into mine puts it back).
pub(crate) fn backups(local: &Path) -> PathBuf {
    local.join("hle").join("save-backups")
}

/// Where the saves of a zip go: beside the backups, `save-imports\<when>`, a data folder each.
fn imports(backups: &Path) -> PathBuf {
    backups.with_file_name("save-imports")
}

/// A name as it is kept: one line, no control characters, [`NAME_AT_MOST`] letters.
fn clean_name(name: &str) -> String {
    let line: String = name.chars().filter(|c| !c.is_control()).collect();
    line.trim().chars().take(NAME_AT_MOST).collect::<String>().trim_end().to_string()
}

/// The name the player gave a backup or the saves of a zip ("" for none, and for any other folder).
pub(crate) fn name_of(data: &Path) -> String {
    let kept = |n: &str| data.parent().and_then(Path::file_name).is_some_and(|p| p.eq_ignore_ascii_case(n));
    if !kept("save-backups") && !kept("save-imports") {
        return String::new();
    }
    fs::read_to_string(data.join("name.txt")).ok().and_then(|t| t.lines().next().map(clean_name)).unwrap_or_default()
}

/// Gives a backup, or the saves of a zip, a name; an empty one takes it away.
pub(crate) fn set_name(folder: &Path, name: &str, backups: &Path) -> Result<(), String> {
    // One of the folders in the backups or in the zips' folder, and no other place.
    let one = |root: &Path| folder.strip_prefix(root).is_ok_and(|rel| matches!(rel.components().collect::<Vec<_>>()[..], [std::path::Component::Normal(_)]));
    if (!one(backups) && !one(&imports(backups))) || !folder.is_dir() {
        return Err(format!("{} is not a backup.", folder.display()));
    }
    let (file, name) = (folder.join("name.txt"), clean_name(name));
    let done = if !name.is_empty() {
        fs::write(&file, name)
    } else if file.exists() {
        fs::remove_file(&file)
    } else {
        Ok(())
    };
    done.map_err(|e| format!("{}: {e}", file.display()))
}

/// One backup at a time, and none while what one cut off half way left is taken away ([`tidy`]): they share the folder
/// they are made in.
static MAKING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Where a backup is made before it has its name: beside the backups, on the disk they are on (their folder may be a
/// link to another one, and nothing is renamed from a disk to another).
fn making_dir(backups: &Path) -> PathBuf {
    fs::canonicalize(backups).unwrap_or_else(|_| backups.to_path_buf()).with_file_name("save-backup-making")
}

/// A backup of the saves of `title` in `data`: `saves` (and the title's `storage`, where it keeps its
/// own files) copied to `<backups>\<stamp>\<title>`. The folder made. It gets its name only once it is whole: one that
/// was cut off (a full disk, a file held, the PC turned off) is never taken for a backup.
pub(crate) fn back_up(data: &Path, title: &str, backups: &Path, stamp: &str) -> Result<PathBuf, String> {
    let from = data.join(title);
    if !from.join("saves").is_dir() {
        return Err(format!("{} has no saves.", from.display()));
    }
    let dest = backups.join(stamp);
    let to = dest.join(title);
    if to.exists() {
        return Err(format!("{} is there already.", to.display()));
    }
    let _one = MAKING.lock().unwrap_or_else(|e| e.into_inner());
    let making = making_dir(backups);
    let _ = fs::remove_dir_all(&making);
    let copy = || -> Result<(), String> {
        for part in ["saves", "storage"] {
            if from.join(part).is_dir() {
                copy_tree(&from.join(part), &making.join(title).join(part)).map_err(|e| format!("{}: {e}", from.join(part).display()))?;
            }
        }
        // (A backup of another title's made in the same second: this one beside it.)
        fs::create_dir_all(if dest.is_dir() { &dest } else { backups })
            .and_then(|()| if dest.is_dir() { fs::rename(making.join(title), &to) } else { fs::rename(&making, &dest) })
            .map_err(|e| format!("{}: {e}", dest.display()))
    };
    let done = copy();
    let _ = fs::remove_dir_all(&making);
    done.map(|()| dest)
}

/// At the opening: what a backup cut off half way left is taken away (it never had a backup's name).
#[cfg(windows)]
pub(crate) fn tidy(backups: &Path) {
    let _one = MAKING.lock().unwrap_or_else(|e| e.into_inner());
    // (Beside a link too: there it was made before 1.0.2.)
    for dir in [making_dir(backups), backups.with_file_name("save-backup-making")] {
        let _ = fs::remove_dir_all(dir);
    }
}

/// The name of a backup Back up now made: the time it was made, `YYYYMMDD-HHMMSS` (the backups made
/// before a copy or a restore have a word after it, and folders put there by hand other names).
fn made_by_back_up(name: &str) -> bool {
    let b = name.as_bytes();
    b.len() == 15 && b[8] == b'-' && b.iter().enumerate().all(|(i, c)| i == 8 || c.is_ascii_digit())
}

/// The last backup Back up now made (of `title`, when it is known): the newest such folder in the
/// backups with a title's saves in it.
pub(crate) fn last_backup(backups: &Path, title: &str) -> Option<Place> {
    let mut names: Vec<String> = fs::read_dir(backups)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str().map(String::from))
        .filter(|n| made_by_back_up(n))
        .collect();
    // The name is the time: the last one sorts last.
    names.sort();
    names.into_iter().rev().find_map(|n| {
        let dir = backups.join(n);
        let title = if title.is_empty() { titles(&dir).into_iter().next()? } else { title.to_string() };
        dir.join(&title).join("saves").is_dir().then(|| read_place(&dir, &title))
    })
}

/// The files of a folder and all its folders, by their path in it (none when it is not there).
fn files_in(root: &Path) -> std::io::Result<Vec<(PathBuf, u64)>> {
    let mut out = Vec::new();
    if !root.is_dir() {
        return Ok(out);
    }
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for e in fs::read_dir(&dir)? {
            let e = e?;
            if e.file_type()?.is_dir() {
                stack.push(e.path());
            } else {
                let rel = e.path().strip_prefix(root).map(Path::to_path_buf).unwrap_or_default();
                out.push((rel, e.metadata()?.len()));
            }
        }
    }
    out.sort();
    Ok(out)
}

/// The saves of `title` in `data` are the same as those in a backup (`<backup>\<title>`): the same
/// `saves` and `storage`, file by file. A backup then would only push an older one out.
pub(crate) fn same_as_backup(data: &Path, title: &str, backup: &Path) -> bool {
    let (from, to) = (data.join(title), backup.join(title));
    to.join("saves").is_dir()
        && ["saves", "storage"].iter().all(|part| match (from.join(part).is_dir(), to.join(part).is_dir()) {
            (true, true) => same_files(&from.join(part), &to.join(part)),
            (false, false) => true,
            _ => false,
        })
}

/// The same files with the same bytes in both folders.
fn same_files(a: &Path, b: &Path) -> bool {
    match (files_in(a), files_in(b)) {
        (Ok(x), Ok(y)) => x == y && x.iter().all(|(rel, _)| fs::read(a.join(rel)).ok() == fs::read(b.join(rel)).ok()),
        _ => false,
    }
}

/// How a restore went.
#[derive(Debug, PartialEq)]
pub(crate) enum Restored {
    /// Put back; what was there is in this backup (none when there was nothing).
    Done(Option<PathBuf>),
    /// The saves in use are already the backup's: nothing changed.
    Same,
}

/// A backup (a folder in the backups) put back into the data folder in use: what is there now is
/// backed up first (`<stamp>-before-restore`), then the backup's `saves` and `storage` take its place.
pub(crate) fn restore(backup: &Path, data: &Path, title: &str, backups: &Path, stamp: &str) -> Result<Restored, String> {
    let up = backup.components().any(|c| matches!(c, std::path::Component::ParentDir));
    if up || !backup.starts_with(backups) || same(backup, backups) {
        return Err(format!("{} is not a backup.", backup.display()));
    }
    let (from, mine) = (backup.join(title), data.join(title));
    if !from.join("saves").is_dir() {
        return Err(format!("{} has no saves.", from.display()));
    }
    if ["saves", "storage"].iter().all(|part| same_files(&from.join(part), &mine.join(part))) {
        return Ok(Restored::Same);
    }
    copy_in(backup, data, title, backups, &format!("{stamp}-before-restore")).map(Restored::Done)
}

/// The saves of `from` (a found folder) copied into the data folder in use, after a backup of what is
/// there; what was there is set aside whole, not mixed. The backup made, if any.
pub(crate) fn copy_in(from: &Path, data: &Path, title: &str, backups: &Path, stamp: &str) -> Result<Option<PathBuf>, String> {
    if same(from, data) {
        return Err("That is the folder in use.".to_string());
    }
    if !from.join(title).join("saves").is_dir() {
        return Err(format!("{} has no saves.", from.join(title).display()));
    }
    let mine = data.join(title);
    let kept = if mine.join("saves").is_dir() { Some(back_up(data, title, backups, stamp)?) } else { None };
    // Each part taken in so far, and what was there, set aside: both go back when the other part does not come in.
    let mut parts: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut take = || -> Result<(), String> {
        for part in ["saves", "storage"] {
            let src = from.join(title).join(part);
            if !src.is_dir() {
                continue;
            }
            let (dst, old) = (mine.join(part), mine.join(format!("{part}.old-{stamp}")));
            if dst.exists() {
                fs::rename(&dst, &old).map_err(|e| format!("{} could not be set aside ({e}): is the game running?", dst.display()))?;
            }
            parts.push((dst.clone(), old));
            copy_tree(&src, &dst).map_err(|e| format!("{}: {e}", src.display()))?;
        }
        Ok(())
    };
    if let Err(why) = take() {
        let mut back = true;
        for (dst, old) in parts.iter().rev() {
            let _ = fs::remove_dir_all(dst);
            back &= !dst.exists() && (!old.exists() || fs::rename(old, dst).is_ok());
        }
        return Err(match &kept {
            _ if back => format!("{why}; nothing changed."),
            Some(kept) => format!("{why}; your saves as they were are in {}.", kept.display()),
            None => format!("{why}."),
        });
    }
    // Kept in the backup: the set-aside copies go.
    for (_, old) in parts.iter().filter(|(_, old)| old.exists() && kept.is_some()) {
        let _ = fs::remove_dir_all(old);
    }
    Ok(kept)
}

/// Every container of saves under `root` (`<name>~<hash>` with a version in it), at most twelve folders down.
fn containers_in(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        for e in fs::read_dir(&dir).into_iter().flatten().flatten() {
            if !e.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            if e.file_name().to_string_lossy().contains('~') && newest_version(&e.path()).is_some() {
                out.push(e.path());
            } else if depth < 12 {
                stack.push((e.path(), depth + 1));
            }
        }
    }
    out.sort();
    out
}

/// The saves in an unpacked zip made into a data folder of its own, `to`: whatever folders are around
/// them, each container goes where the engine looks for it, `<title>\saves\<user>\<configuration>`. The
/// player's folder stays the one it came with; a part the zip left out is taken from the saves in use
/// (`mine`). Of the same save more than once, the newest. How many saves it has; nothing is left in `to`
/// when there is none.
pub(crate) fn import(unpacked: &Path, to: &Path, mine: Option<(&Path, &str)>) -> Result<usize, String> {
    let hex = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_hexdigit());
    let guid = |s: &str| s.len() == 36 && s.bytes().all(|b| b == b'-' || b.is_ascii_hexdigit());
    let my_config = mine.and_then(|(data, title)| {
        let user = data.join(title).join("saves").join(USER);
        fs::read_dir(user).ok()?.flatten().filter_map(|e| e.file_name().to_str().map(String::from)).find(|n| guid(n))
    });
    let mut found: Vec<(u64, PathBuf, PathBuf, String)> = Vec::new();
    for c in containers_in(unpacked) {
        let up: Vec<PathBuf> = c.ancestors().skip(1).take_while(|p| p.starts_with(unpacked) && *p != unpacked).map(Path::to_path_buf).collect();
        let named = |i: usize| up.get(i).and_then(|p| p.file_name()).and_then(|n| n.to_str()).unwrap_or("").to_string();
        let config = Some(named(0)).filter(|n| guid(n));
        let user = if config.is_some() { Some(named(1)).filter(|n| hex(n, 16)) } else { None };
        // The title: the folder its `saves` are in, else the end of its configuration's name, else mine.
        let title = (1..up.len()).filter(|&i| named(i - 1) == "saves").map(named).find(|n| is_title(n));
        let title = title.or_else(|| config.as_deref().map(|g| g[28..].to_ascii_uppercase()).filter(|t| is_title(t) && t != "00000000"));
        let Some(title) = title.or_else(|| mine.map(|m| m.1.to_string()).filter(|t| is_title(t))) else { continue };
        let Some(config) = config.or_else(|| my_config.clone()) else { continue };
        let file = c.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let name = file.split('~').next().unwrap_or("");
        if name.is_empty() {
            continue;
        }
        let head = newest_version(&c).and_then(|v| fs::read(v.join("1")).ok()).unwrap_or_default();
        let when = read_header(&head).map_or(0, |h| h.1);
        let rel = Path::new(&title).join("saves").join(user.as_deref().unwrap_or(USER)).join(config).join(container_dir(name));
        found.push((when, c, rel, title));
    }
    // The newest first: the older ones find their place taken.
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let fill = || -> std::io::Result<usize> {
        for (_, from, rel, title) in &found {
            let dest = to.join(rel);
            if dest.exists() {
                continue;
            }
            copy_tree(from, &dest)?;
            // The title's own files, kept beside its saves.
            let beside = from.ancestors().find(|p| p.ends_with("saves")).and_then(Path::parent).map(|p| p.join("storage"));
            let storage = to.join(title).join("storage");
            if let Some(b) = beside.filter(|b| b.starts_with(unpacked) && b.is_dir())
                && !storage.exists()
            {
                copy_tree(&b, &storage)?;
            }
        }
        Ok(titles(to).iter().map(|t| read_place(to, t).saves.len()).sum())
    };
    let done = fill().map_err(|e| format!("{}: {e}", to.display()));
    if !matches!(done, Ok(n) if n > 0) {
        let _ = fs::remove_dir_all(to);
    }
    match done {
        Ok(0) => Err("There are no saves of this game in it.".to_string()),
        other => other,
    }
}

/// The page's messages that are this module's (the others of the Saves tab are in `window.rs`); true
/// when `name` was one.
#[cfg(windows)]
pub(crate) fn message(name: &str, data: &[&str]) -> bool {
    use crate::window::{args, local_dir, saves_again};
    let shot = args().shot.is_some();
    match name {
        "savesName" => {
            let folder = Path::new(data.first().copied().unwrap_or("").trim());
            let name = data.get(1).copied().unwrap_or("");
            if !shot {
                match set_name(folder, name, &backups(&local_dir())) {
                    Ok(()) if clean_name(name).is_empty() => saves_again("The name was taken away.", "ok"),
                    Ok(()) => saves_again("Named. A backup with a name is never removed by itself.", "ok"),
                    Err(e) => saves_again(&format!("Not named: {e}"), "bad"),
                }
            }
        }
        "savesZip" => {
            if !shot {
                crate::window::later_run(|hwnd| {
                    let (title, kind) = if crate::window::it() { ("Scegli uno zip con dei salvataggi", "File zip (*.zip)") } else { ("Pick a zip with saves", "Zip files (*.zip)") };
                    if let Some(zip) = crate::care::ask_file(hwnd, title, kind, "*.zip") {
                        std::thread::spawn(move || {
                            let (text, level) = match from_zip(&zip) {
                                Ok(text) => (text, "ok"),
                                Err(e) => (format!("Nothing was brought in. {}", zip_words(&e)), "bad"),
                            };
                            saves_again(&text, level);
                        });
                    }
                });
            }
        }
        _ => return false,
    }
    true
}

/// What the reader of zips says (`library.rs`), in this tab's words: here a zip is picked, never a folder, and nothing is
/// a mod.
#[cfg(any(windows, test))]
fn zip_words(why: &str) -> &str {
    match why {
        "The zip has a password: unpack it yourself, then pick its folder." => "The zip has a password: make one without it, then pick that.",
        "The zip is packed in a way that is not read here: unpack it yourself, then pick its folder." => "The zip is packed in a way that is not read here: make a plain one, then pick that.",
        "Stopped: nothing was added." => "It was stopped.",
        why => why,
    }
}

/// The saves of a zip put beside the others, in a folder of their own: what to say of it.
#[cfg(windows)]
fn from_zip(zip: &Path) -> Result<String, String> {
    use crate::library::unzip;
    const JOB: (&str, &str) = ("savesZip", "Bringing in the saves");
    let stamp = crate::window::local_time(true);
    let work = std::env::temp_dir().join(format!("citrone-saves-{}-{stamp}", std::process::id()));
    let _ = fs::remove_dir_all(&work);
    let mut last = None;
    let unpacked = unzip::extract(zip, &work, &unzip::Limits { files: 20_000, bytes: 2 << 30 }, &mut |got, all| {
        let percent = (got * 100 / all.max(1)) as u32;
        if last != Some(percent / 5) {
            last = Some(percent / 5);
            crate::care::job(JOB.0, JOB.1, Some(percent), "Unpacking the zip", true, false, false);
        }
        !crate::care::cancelled(JOB.0)
    });
    // Beside the saves in use, whose folder says what the zip may leave out.
    let mine = crate::window::game_settings_file().ok();
    let mine = mine.as_deref().and_then(|f| Some((f.parent()?.parent()?, f.parent()?.file_name()?.to_str()?)));
    let to = imports(&backups(&crate::window::local_dir())).join(&stamp);
    let done = unpacked.and_then(|()| import(&work, &to, mine));
    let _ = fs::remove_dir_all(&work);
    crate::care::job(JOB.0, JOB.1, None, if done.is_ok() { "Done" } else { "It did not work" }, false, true, done.is_ok());
    let count = done?;
    let name = zip.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let _ = set_name(&to, &name, &backups(&crate::window::local_dir()));
    let other = titles(&to).iter().any(|t| read_place(&to, t).other_profile);
    Ok(format!(
        "{count} save{} brought in, with the other folders below: yours are as they were.{}",
        if count == 1 { "" } else { "s" },
        if other { " They are another player's: the game lists one only after you put it in a slot of yours." } else { "" }
    ))
}

/// A slot of the game's load menu: `SARC0000`... `SARC0014` the manual ones, `SARC0015` the autosave.
pub(crate) fn is_slot(name: &str) -> bool {
    name.len() == 8
        && name[..6].eq_ignore_ascii_case("SARC00")
        && name[6..].bytes().all(|b| b.is_ascii_digit())
        && name[6..].parse::<u8>().is_ok_and(|n| n <= 15)
}

/// A container's folder: `<name>~<the name's 64-bit FNV-1a, 16 hex digits>`, as the engine names it
/// (`xgamesave.rs`): `SARC0000~f3a9b4e1a0576c96`.
pub(crate) fn container_dir(name: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in name.bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{name}~{h:016x}")
}

/// The folder of container `name` in a title's `saves` (`<user>\<configuration>\<name>~<hash>`).
fn find_container(saves: &Path, name: &str) -> Option<PathBuf> {
    for user in fs::read_dir(saves).into_iter().flatten().flatten() {
        for config in fs::read_dir(user.path()).into_iter().flatten().flatten() {
            for c in fs::read_dir(config.path()).into_iter().flatten().flatten() {
                let file = c.file_name().to_string_lossy().to_string();
                if let Some((n, _)) = file.split_once('~')
                    && n.eq_ignore_ascii_case(name)
                    && c.path().is_dir()
                {
                    return Some(c.path());
                }
            }
        }
    }
    None
}

/// Where a title's slots are kept (`<user>\<configuration>`): beside the slots already there.
fn slots_home(saves: &Path) -> Option<PathBuf> {
    (0..=15).find_map(|n| find_container(saves, &format!("SARC00{n:02}"))).and_then(|c| c.parent().map(Path::to_path_buf))
}

/// The container's name in each of its manifests (`v<n>\manifest`, the name twice) changed to `to`:
/// the same length, byte for byte; the blobs stay as they are.
fn rename_in_manifests(dir: &Path, from: &str, to: &str) -> std::io::Result<()> {
    let (from, to) = (from.as_bytes(), to.as_bytes());
    debug_assert_eq!(from.len(), to.len());
    for v in fs::read_dir(dir)? {
        let m = v?.path().join("manifest");
        if !m.is_file() {
            continue;
        }
        let mut b = fs::read(&m)?;
        let mut i = 0;
        while i + from.len() <= b.len() {
            if b[i..i + from.len()].eq_ignore_ascii_case(from) {
                b[i..i + from.len()].copy_from_slice(to);
                i += from.len();
            } else {
                i += 1;
            }
        }
        fs::write(&m, b)?;
    }
    Ok(())
}

/// A container moved to another name in the same folder: its folder renamed, then its manifests.
fn move_container(dir: &Path, from: &str, to: &str, target: &Path) -> Result<(), String> {
    fs::rename(dir, target).map_err(|e| format!("{} could not be moved ({e}): is the game running?", dir.display()))?;
    rename_in_manifests(target, from, to).map_err(|e| format!("{}: {e}", target.display()))
}

/// The save in slot `from` moved to slot `to` (in the folder in use): to a free slot it moves, with
/// one there the two change places. Everything is backed up first (`<stamp>-before-slots`): that
/// backup, which Undo puts back.
pub(crate) fn slot_move(data: &Path, title: &str, from: &str, to: &str, backups: &Path, stamp: &str) -> Result<PathBuf, String> {
    let (from, to) = (from.to_ascii_uppercase(), to.to_ascii_uppercase());
    if !is_slot(&from) || !is_slot(&to) || from == to {
        return Err("Not two slots of the game.".to_string());
    }
    let saves = data.join(title).join("saves");
    let a = find_container(&saves, &from).ok_or_else(|| format!("{from} is empty."))?;
    let b = find_container(&saves, &to);
    let kept = back_up(data, title, backups, &format!("{stamp}-before-slots"))?;
    let home = a.parent().map(Path::to_path_buf).unwrap_or_else(|| saves.clone());
    match b {
        None => move_container(&a, &from, &to, &home.join(container_dir(&to)))?,
        Some(b) => {
            // One aside under a name the engine does not read, the other in its place, then the first.
            let aside = home.join(format!("{from}.moving-{stamp}"));
            fs::rename(&a, &aside).map_err(|e| format!("{} could not be moved ({e}): is the game running?", a.display()))?;
            let b_home = b.parent().map(Path::to_path_buf).unwrap_or_else(|| home.clone());
            if let Err(e) = move_container(&b, &to, &from, &b_home.join(container_dir(&from))) {
                let _ = fs::rename(&aside, &a);
                return Err(e);
            }
            move_container(&aside, &from, &to, &home.join(container_dir(&to)))?;
        }
    }
    Ok(kept)
}

/// A save (slot `container` of `<src_data>\<src_title>`, a backup or another folder, or the folder in
/// use itself) put into slot `to` of the folder in use: its newest version copied as `v1` of a new
/// container, its name in the manifest changed; what was in `to` goes. Everything is backed up first
/// (`<stamp>-before-slots`, none when the folder had no saves): that backup, which Undo puts back.
pub(crate) fn slot_put(
    src: (&Path, &str, &str),
    data: &Path,
    title: &str,
    to: &str,
    backups: &Path,
    stamp: &str,
) -> Result<Option<PathBuf>, String> {
    let (src_data, src_title, src_name) = (src.0, src.1, src.2.to_ascii_uppercase());
    let to = to.to_ascii_uppercase();
    if !is_slot(&src_name) || !is_slot(&to) {
        return Err("Not a save of the game.".to_string());
    }
    if same(src_data, data) && src_title == title && src_name == to {
        return Err("It is in that slot already.".to_string());
    }
    let src_saves = src_data.join(src_title).join("saves");
    let src_dir = find_container(&src_saves, &src_name).ok_or_else(|| format!("{src_name} of {} is not there.", src_data.display()))?;
    let v = newest_version(&src_dir).ok_or_else(|| format!("{} has no save in it.", src_dir.display()))?;
    let saves = data.join(title).join("saves");
    // Beside the slots there; a folder with none takes the source's `<user>\<configuration>`.
    let home = slots_home(&saves)
        .or_else(|| src_dir.parent().and_then(|p| p.strip_prefix(&src_saves).ok()).map(|rel| saves.join(rel)))
        .ok_or_else(|| "No place for the slot.".to_string())?;
    let kept = if saves.is_dir() { Some(back_up(data, title, backups, &format!("{stamp}-before-slots"))?) } else { None };
    // Made whole under a name the engine does not read, then in the slot's place.
    let new = home.join(format!("{to}.new-{stamp}"));
    let made = copy_tree(&v, &new.join("v1")).map_err(|e| e.to_string()).and_then(|_| rename_in_manifests(&new, &src_name, &to).map_err(|e| e.to_string()));
    if let Err(e) = made {
        let _ = fs::remove_dir_all(&new);
        return Err(format!("{}: {e}; nothing changed.", v.display()));
    }
    if let Some(old) = find_container(&saves, &to) {
        let aside = home.join(format!("{to}.old-{stamp}"));
        if let Err(e) = fs::rename(&old, &aside) {
            let _ = fs::remove_dir_all(&new);
            return Err(format!("{} could not be replaced ({e}): is the game running? Nothing changed.", old.display()));
        }
        // In the backup already.
        let _ = fs::remove_dir_all(&aside);
    }
    fs::rename(&new, home.join(container_dir(&to))).map_err(|e| format!("{}: {e}", new.display()))?;
    Ok(kept)
}

/// One save of a folder's history: where it is (the folder in use or one of its backups), its slot,
/// and whether it is the one in that slot now.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Past {
    pub data: PathBuf,
    pub save: Save,
    pub now: bool,
}

/// The history of the folder in use: the saves in its slots now, then those of its backups (each
/// save once: the same name and time in several backups is one), newest first; at most `most`.
pub(crate) fn history(mine: &Place, backups: &Path, most: usize) -> Vec<Past> {
    let mut out: Vec<Past> = mine.saves.iter().map(|s| Past { data: mine.data.clone(), save: s.clone(), now: true }).collect();
    let mut dirs: Vec<PathBuf> = fs::read_dir(backups).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.join(&mine.title).join("saves").is_dir()).collect();
    // The newest backups first: a save is shown from the last one that has it.
    dirs.sort();
    dirs.reverse();
    for d in dirs {
        for s in read_place(&d, &mine.title).saves {
            if !out.iter().any(|p| p.save.name == s.name && p.save.when == s.when) {
                out.push(Past { data: d.clone(), save: s, now: false });
            }
        }
    }
    out.sort_by(|a, b| b.save.when.cmp(&a.save.when).then(b.now.cmp(&a.now)));
    out.truncate(most);
    out
}

/// The history as the page takes it.
pub(crate) fn history_json(h: &[Past]) -> String {
    let one = |p: &Past| {
        format!(
            r#"{{"data":{},"container":{},"name":{},"when":{},"now":{}}}"#,
            json_path(&p.data),
            json_str(&p.save.container),
            json_str(&p.save.name),
            p.save.when,
            p.now
        )
    };
    format!("[{}]", h.iter().map(one).collect::<Vec<_>>().join(","))
}

/// The JSON the page takes (`last`: the last backup Back up now made, which Restore puts back).
pub(crate) fn json(place: &Place, from: &str, others: &[Place], backups: &Path, last: Option<&Place>) -> String {
    let save = |s: &Save| {
        format!(
            r#"{{"container":{},"name":{},"when":{},"bytes":{},"auto":{}}}"#,
            json_str(&s.container),
            json_str(&s.name),
            s.when,
            s.bytes,
            s.container.eq_ignore_ascii_case("SARC0015")
        )
    };
    let place_json = |p: &Place| {
        format!(
            r#"{{"data":{},"title":{},"profile":{},"otherProfile":{},"name":{},"newest":{},"backup":{},"zip":{},"saves":[{}]}}"#,
            json_path(&p.data),
            json_str(&p.title),
            p.profile,
            p.other_profile,
            json_str(&p.name),
            p.newest(),
            p.data.starts_with(backups),
            p.data.starts_with(imports(backups)),
            p.saves.iter().map(save).collect::<Vec<_>>().join(",")
        )
    };
    format!(
        r#"{{"kind":"saves","mine":{},"from":{},"there":{},"others":[{}],"backups":{},"last":{}}}"#,
        place_json(place),
        json_str(from),
        place.data.join(&place.title).join("saves").is_dir(),
        others.iter().map(place_json).collect::<Vec<_>>().join(","),
        json_path(backups),
        last.map_or_else(|| "null".to_string(), place_json)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(name: &str, when: u32) -> Vec<u8> {
        let mut b = vec![0u8; 36];
        b[0] = 6;
        b[16..20].copy_from_slice(&when.to_le_bytes());
        // The game's state (a profile has none).
        if !name.starts_with("Player") {
            b[24..28].copy_from_slice(&[0x00, 0x81, 0x5C, 0x1C]);
        }
        for u in name.encode_utf16() {
            b.extend_from_slice(&u.to_le_bytes());
        }
        b.resize(296, 0);
        b
    }

    fn save(root: &Path, container: &str, v: u32, name: Option<&str>, when: u32) {
        let d = root.join("7952987A").join("saves").join("0009000000000001").join("00000000-0000-0000-0000-00007952987a");
        let d = d.join(format!("{container}~0123456789abcdef")).join(format!("v{v}"));
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("0"), vec![1u8; 100]).unwrap();
        match name {
            Some(n) => {
                fs::write(d.join("manifest"), format!("{container} {container} Save Game Data Save Game Header")).unwrap();
                fs::write(d.join("1"), header(n, when)).unwrap();
            }
            None => fs::write(d.join("manifest"), format!("{container} {container} Settings")).unwrap(),
        }
    }

    #[test]
    fn headers_are_read() {
        assert_eq!(read_header(&header("(Autosave) Prologue", 1_796_749_631)), Some(("(Autosave) Prologue".to_string(), 1_796_749_631)));
        assert_eq!(read_header(&[0u8; 10]), None);
        let mut other = header("x", 1);
        other[0] = 7;
        assert_eq!(read_header(&other), None);
    }

    #[test]
    fn the_data_folder_is_chosen_as_the_start_does() {
        let local = Path::new("C:\\L");
        let (d, from) = data_dir("A=1;HLE_DATA_DIR=D:\\saves here ;B=2", None, local);
        assert_eq!((d, from), (PathBuf::from("D:\\saves here"), "Extra settings (HLE_DATA_DIR)"));
        assert_eq!(data_dir("", None, local).0, local.join("hle").join("data"));
        let of = |line: &str| toml_text(&format!("[paths]\n{line}\n"), "data_dir");
        assert_eq!(of(r#"data_dir = "D:\\Games\\x" # mine"#).as_deref(), Some(r"D:\Games\x"));
        assert_eq!(of(r#"  data_dir="D:\Games\x""#).as_deref(), Some(r"D:\Games\x"), "one backslash, as play.ps1 takes it too");
        assert_eq!(of("data_dir = 'D:\\Games #1\\it''s'").as_deref(), Some(r"D:\Games #1\it"));
        assert_eq!([of("# data_dir = 'x'"), of("data_dirs = 'x'"), of("data_dir = ''"), of("data_dir = x")], [None, None, None, None]);
    }

    #[test]
    fn saves_are_listed_found_backed_up_and_copied_in() {
        let root = std::env::temp_dir().join(format!("hle-saves-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let mine = root.join("mine");
        let other = root.join("pc").join("old-copy-data").join("data");
        save(&mine, "SARC0015", 3, Some("(Autosave) Mine"), 100);
        save(&other, "SARC0000", 1, Some("Old"), 50);
        save(&other, "SARC0000", 6, Some("Gone Fishing"), 300);
        save(&other, "SARC0015", 2, Some("(Autosave) Gone Fishing"), 200);
        save(&other, "SettingsProfileSettings", 1, None, 0);
        save(&other, "Player", 4, Some("Player"), 400);

        let p = read_place(&other, "7952987A");
        assert_eq!(p.saves.iter().map(|s| (s.container.as_str(), s.name.as_str(), s.when)).collect::<Vec<_>>(),
            [("SARC0000", "Gone Fishing", 300), ("SARC0015", "(Autosave) Gone Fishing", 200)]);
        assert!(p.profile);

        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let found = find_all(&[], &[(root.join("pc"), 4), (mine.clone(), 2)], until, &mine);
        assert_eq!(found.len(), 1);
        assert!(same(&found[0].data, &other));
        // Named by a start's log only (the search does not reach it): found too.
        let logs = root.join("logs");
        fs::create_dir_all(&logs).unwrap();
        let line = format!("title          7952987A, storage {}\\7952987A/storage (2048 MB)\n", other.display());
        fs::write(logs.join("run-20261208-180506.log"), format!("play.ps1 ...\n{line}")).unwrap();
        let known = from_logs(&logs, 50);
        assert_eq!(known.len(), 1);
        assert!(same(&known[0], &other));
        assert_eq!(find_all(&known, &[], until, &mine).len(), 1);

        let backups = root.join("backups");
        let kept = copy_in(&other, &mine, "7952987A", &backups, "20261208-190000").unwrap().unwrap();
        assert_eq!(read_place(&kept, "7952987A").saves[0].name, "(Autosave) Mine");
        assert_eq!(read_place(&mine, "7952987A").saves[0].name, "Gone Fishing");
        assert!(copy_in(&mine, &mine, "7952987A", &backups, "x").is_err());
        assert!(!root.join("save-backup-making").exists());
        assert!(json(&read_place(&mine, "7952987A"), "the default", &found, &backups, None).starts_with(r#"{"kind":"saves""#));
        let _ = fs::remove_dir_all(&root);
    }

    /// The backups' folder is a link to one on another disk: a backup is made there, where it can be renamed.
    #[cfg(windows)]
    #[test]
    fn a_backup_is_made_on_the_disk_the_backups_are_on() {
        let root = std::env::temp_dir().join(format!("hle-saves-link-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (mine, there, link) = (root.join("mine"), root.join("other disk").join("kept"), root.join("save-backups"));
        save(&mine, "SARC0000", 1, Some("Mine"), 100);
        fs::create_dir_all(&there).unwrap();
        let made = std::process::Command::new("cmd").args(["/d", "/c", "mklink", "/J"]).arg(&link).arg(&there).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        assert_eq!(making_dir(&link), fs::canonicalize(&root).unwrap().join("other disk").join("save-backup-making"));
        let to = back_up(&mine, "7952987A", &link, "20261231-130000").unwrap();
        assert_eq!(read_place(&to, "7952987A").saves[0].name, "Mine");
        assert!(there.join("20261231-130000").join("7952987A").join("saves").is_dir());
        // Cut off half way: gone at the next opening, wherever it was being made.
        fs::create_dir_all(making_dir(&link).join("7952987A")).unwrap();
        tidy(&link);
        assert!(!making_dir(&link).exists());
        assert_eq!(fs::read_dir(&there).unwrap().count(), 1);
        fs::remove_dir(&link).unwrap();
        let _ = fs::remove_dir_all(&root);
    }

    /// A file held by another program, in the second of the two parts: the first goes back too, and no half backup stays.
    #[cfg(windows)]
    #[test]
    fn a_copy_that_does_not_come_in_changes_nothing() {
        use std::os::windows::fs::OpenOptionsExt;
        let root = std::env::temp_dir().join(format!("hle-saves-half-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (mine, other, backups) = (root.join("mine"), root.join("other"), root.join("save-backups"));
        save(&mine, "SARC0000", 1, Some("Mine"), 100);
        save(&other, "SARC0000", 1, Some("Other"), 200);
        for (of, text) in [(&mine, "mine"), (&other, "other")] {
            fs::create_dir_all(of.join("7952987A").join("storage")).unwrap();
            fs::write(of.join("7952987A").join("storage").join("file"), text).unwrap();
        }
        let hold = |of: &Path| {
            let file = of.join("7952987A").join("storage").join("file");
            fs::OpenOptions::new().read(true).share_mode(0).open(file).unwrap()
        };
        let held = hold(&other);
        let why = copy_in(&other, &mine, "7952987A", &backups, "20261231-100000").unwrap_err();
        assert!(why.ends_with("nothing changed."), "{why}");
        assert_eq!(read_place(&mine, "7952987A").saves[0].name, "Mine");
        assert_eq!(fs::read_to_string(mine.join("7952987A").join("storage").join("file")).unwrap(), "mine");
        assert_eq!(fs::read_dir(mine.join("7952987A")).unwrap().count(), 2);
        drop(held);
        // The backup before it is whole, and one that cannot be made leaves nothing.
        assert!(backups.join("20261231-100000").join("7952987A").join("storage").join("file").is_file());
        let held = hold(&mine);
        assert!(back_up(&mine, "7952987A", &backups, "20261231-110000").is_err());
        drop(held);
        assert_eq!(fs::read_dir(&backups).unwrap().count(), 1);
        assert!(!root.join("save-backup-making").exists());
        assert!(copy_in(&other, &mine, "7952987A", &backups, "20261231-120000").is_ok());
        assert_eq!(read_place(&mine, "7952987A").saves[0].name, "Other");
        assert_eq!(fs::read_dir(mine.join("7952987A")).unwrap().count(), 2);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_last_backup_is_put_back() {
        let root = std::env::temp_dir().join(format!("hle-saves-restore-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (mine, backups) = (root.join("data"), root.join("save-backups"));
        assert_eq!(last_backup(&backups, "7952987A"), None);

        // Two backups made with Back up now, then the saves go on; a folder put there by hand and a
        // backup made before a copy are newer, but not the last one Back up now made.
        save(&mine, "SARC0000", 1, Some("First"), 100);
        back_up(&mine, "7952987A", &backups, "20261208-100000").unwrap();
        save(&mine, "SARC0000", 2, Some("Second"), 200);
        back_up(&mine, "7952987A", &backups, "20261208-110000").unwrap();
        save(&mine, "SARC0000", 3, Some("Third"), 300);
        back_up(&mine, "7952987A", &backups, "20261208-120000-before-copy").unwrap();
        back_up(&mine, "7952987A", &backups, "20261208-1300-by-hand").unwrap();
        let last = last_backup(&backups, "7952987A").unwrap();
        assert!(same(&last.data, &backups.join("20261208-110000")));
        assert_eq!(last.saves[0].name, "Second");
        assert!(json(&read_place(&mine, "7952987A"), "the default", &[], &backups, Some(&last)).contains(r#""last":{"data""#));
        // With no title known yet, the one in the backup.
        assert_eq!(last_backup(&backups, "").map(|p| p.title), Some("7952987A".to_string()));

        // Put back: the saves of now are backed up first, then the backup's are the ones in use.
        let Restored::Done(Some(kept)) = restore(&last.data, &mine, "7952987A", &backups, "20261208-140000").unwrap() else {
            panic!("not put back");
        };
        assert!(kept.ends_with("20261208-140000-before-restore"));
        assert_eq!(read_place(&kept, "7952987A").saves[0].name, "Third");
        assert_eq!(read_place(&mine, "7952987A").saves[0].name, "Second");
        // That backup is not the last one Back up now made: Restore again puts back the same.
        assert!(same(&last_backup(&backups, "7952987A").unwrap().data, &last.data));
        assert_eq!(restore(&last.data, &mine, "7952987A", &backups, "20261208-150000"), Ok(Restored::Same));
        assert!(!backups.join("20261208-150000-before-restore").exists());
        // Only a folder in the backups.
        assert!(restore(&mine, &mine, "7952987A", &backups, "x").is_err());
        assert!(restore(&backups.join("..").join("data"), &mine, "7952987A", &backups, "x").is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_backup_takes_a_name() {
        let root = std::env::temp_dir().join(format!("hle-saves-name-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (mine, backups) = (root.join("data"), root.join("save-backups"));
        save(&mine, "SARC0000", 1, Some("First"), 100);
        let kept = back_up(&mine, "7952987A", &backups, "20261231-100000").unwrap();
        assert_eq!(read_place(&kept, "7952987A").name, "");
        set_name(&kept, "  Before the \u{1}last heist\r\n ", &backups).unwrap();
        assert_eq!(read_place(&kept, "7952987A").name, "Before the last heist");
        // It is still the last backup made by hand, and has its name on the page.
        let last = last_backup(&backups, "7952987A").unwrap();
        assert!(json(&read_place(&mine, "7952987A"), "x", &[], &backups, Some(&last)).contains(r#""name":"Before the last heist","newest":100,"backup":true,"zip":false,"#));
        set_name(&kept, &"a".repeat(200), &backups).unwrap();
        assert_eq!(name_of(&kept).len(), NAME_AT_MOST);
        set_name(&kept, " ", &backups).unwrap();
        assert!(name_of(&kept).is_empty() && !kept.join("name.txt").exists());
        set_name(&kept, "", &backups).unwrap();
        // Only one of the backups, or of the zips' folders.
        for no in [mine.clone(), backups.clone(), kept.join("7952987A"), backups.join("..").join("data"), backups.join("gone")] {
            assert!(set_name(&no, "x", &backups).is_err(), "{}", no.display());
        }
        let brought = imports(&backups).join("20261231-110000");
        fs::create_dir_all(&brought).unwrap();
        set_name(&brought, "From a friend", &backups).unwrap();
        assert_eq!(name_of(&brought), "From a friend");
        // A name.txt anywhere else is not a name of ours.
        fs::write(mine.join("name.txt"), "x").unwrap();
        assert_eq!(name_of(&mine), "");
        let _ = fs::remove_dir_all(&root);
    }

    /// The saves of a zip, whatever is around them, become a data folder; another player's are told apart.
    #[test]
    fn the_saves_of_a_zip_become_a_folder_of_saves() {
        const CONFIG: &str = "00000000-0000-0000-0000-00007952987a";
        let root = std::env::temp_dir().join(format!("hle-saves-zip-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (mine, backups) = (root.join("data"), root.join("save-backups"));
        save(&mine, "SARC0000", 1, Some("Mine"), 100);
        fs::create_dir_all(mine.join("7952987A").join("storage")).unwrap();
        fs::write(mine.join("7952987A").join("storage").join("GA411_1"), b"x").unwrap();
        assert!(!read_place(&mine, "7952987A").other_profile);

        // As the launcher's own backups are, inside another folder.
        let zip = root.join("one");
        copy_tree(&mine, &zip.join("my saves")).unwrap();
        let to = imports(&backups).join("1");
        assert_eq!(import(&zip, &to, None), Ok(1));
        let p = read_place(&to, "7952987A");
        assert_eq!((p.saves[0].name.as_str(), p.other_profile), ("Mine", false));
        assert!(to.join("7952987A").join("storage").join("GA411_1").is_file());
        let at = to.join("7952987A").join("saves").join(USER).join(CONFIG).join(container_dir("SARC0000"));
        assert!(at.join("v1").join("manifest").is_file());

        // Only a player's folder, not this engine's: its saves come in, said to be another's; two copies of
        // one save: the newest.
        let one = mine.join("7952987A").join("saves").join(USER);
        let zip = root.join("two");
        copy_tree(&one, &zip.join("a").join("000901F000000007")).unwrap();
        save(&root.join("later"), "SARC0000", 4, Some("Later"), 900);
        copy_tree(&root.join("later").join("7952987A").join("saves").join(USER), &zip.join("b").join("000901F000000007")).unwrap();
        let to = imports(&backups).join("2");
        assert_eq!(import(&zip, &to, None), Ok(1));
        let p = read_place(&to, "7952987A");
        assert_eq!((p.saves[0].name.as_str(), p.other_profile), ("Later", true));
        assert!(json(&p, "x", &[], &backups, None).contains(r#""otherProfile":true,"name":"","newest":900,"backup":false,"zip":true,"#));
        // Put in a slot of mine, it is one of mine.
        slot_put((&to, "7952987A", "SARC0000"), &mine, "7952987A", "SARC0002", &backups, "20261231-120000").unwrap();
        assert!(!read_place(&mine, "7952987A").other_profile);
        assert_eq!(read_place(&mine, "7952987A").saves.len(), 2);

        // Only the containers: the rest is as in the saves in use, or there is no way to know it.
        let zip = root.join("three");
        copy_tree(&one.join(CONFIG), &zip.join("saves I found")).unwrap();
        let to = imports(&backups).join("3");
        assert!(import(&zip, &to, None).is_err());
        assert!(!to.exists());
        assert_eq!(import(&zip, &to, Some((mine.as_path(), "7952987A"))), Ok(2));
        assert!(!read_place(&to, "7952987A").other_profile);
        // No saves in it.
        let zip = root.join("four");
        fs::create_dir_all(zip.join("7952987A").join("saves")).unwrap();
        assert!(import(&zip, &imports(&backups).join("4"), Some((mine.as_path(), "7952987A"))).is_err());
        assert!(!imports(&backups).join("4").exists());
        let _ = fs::remove_dir_all(&root);
    }

    /// The slots of a place: (container, name) by container.
    fn slots(data: &Path) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = read_place(data, "7952987A").saves.into_iter().map(|s| (s.container, s.name)).collect();
        v.sort();
        v
    }

    #[test]
    fn saves_move_change_places_and_come_in_from_elsewhere() {
        // The engine's own names (xgamesave.rs), as on a real PC.
        assert_eq!(container_dir("SARC0000"), "SARC0000~f3a9b4e1a0576c96");
        assert_eq!(container_dir("SARC0015"), "SARC0015~f3ad35e1a05a7da0");
        assert!(is_slot("SARC0015") && is_slot("sarc0003") && !is_slot("SARC0016") && !is_slot("Player") && !is_slot("SARC00+1"));

        let root = std::env::temp_dir().join(format!("hle-saves-slots-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (mine, other, backups) = (root.join("data"), root.join("other"), root.join("save-backups"));
        save(&mine, "SARC0015", 7, Some("(Autosave) Coffee"), 300);
        save(&mine, "SARC0000", 2, Some("Manual"), 200);
        save(&mine, "Player", 1, Some("Player"), 100);
        save(&other, "SARC0004", 9, Some("Night"), 50);
        let name = |n: &str| n.to_string();

        // To a free slot: it moves, its folder and manifest named for it; the backup has it as before.
        let kept = slot_move(&mine, "7952987A", "SARC0000", "SARC0003", &backups, "20261217-150000").unwrap();
        assert_eq!(slots(&mine), [(name("SARC0003"), name("Manual")), (name("SARC0015"), name("(Autosave) Coffee"))]);
        let moved = find_container(&mine.join("7952987A").join("saves"), "SARC0003").unwrap();
        assert!(moved.ends_with(container_dir("SARC0003")));
        assert!(fs::read_to_string(moved.join("v2").join("manifest")).unwrap().starts_with("SARC0003 SARC0003 "));
        assert_eq!(slots(&kept), [(name("SARC0000"), name("Manual")), (name("SARC0015"), name("(Autosave) Coffee"))]);

        // To one taken: the two change places.
        slot_move(&mine, "7952987A", "SARC0015", "SARC0003", &backups, "20261217-150100").unwrap();
        assert_eq!(slots(&mine), [(name("SARC0003"), name("(Autosave) Coffee")), (name("SARC0015"), name("Manual"))]);
        assert!(slot_move(&mine, "7952987A", "SARC0007", "SARC0001", &backups, "x").is_err());
        assert!(slot_move(&mine, "7952987A", "SARC0003", "Player", &backups, "y").is_err());

        // From another folder into a slot taken: what was there goes (it is in the backup).
        let kept = slot_put((&other, "7952987A", "SARC0004"), &mine, "7952987A", "SARC0015", &backups, "20261217-150200").unwrap().unwrap();
        assert_eq!(slots(&mine), [(name("SARC0003"), name("(Autosave) Coffee")), (name("SARC0015"), name("Night"))]);
        let put = find_container(&mine.join("7952987A").join("saves"), "SARC0015").unwrap();
        assert!(put.ends_with(container_dir("SARC0015")) && put.join("v1").join("manifest").is_file());
        assert_eq!(slots(&kept)[1], (name("SARC0015"), name("Manual")));
        // The source is left as it was; from the folder in use itself, a copy.
        assert_eq!(slots(&other), [(name("SARC0004"), name("Night"))]);
        slot_put((&mine, "7952987A", "SARC0003"), &mine, "7952987A", "SARC0010", &backups, "20261217-150300").unwrap();
        assert_eq!(slots(&mine).len(), 3);
        assert!(slot_put((&mine, "7952987A", "SARC0010"), &mine, "7952987A", "SARC0010", &backups, "z").is_err());
        // Nothing left half done: no folder the engine would not read.
        let home = slots_home(&mine.join("7952987A").join("saves")).unwrap();
        assert!(fs::read_dir(&home).unwrap().flatten().all(|e| e.file_name().to_string_lossy().contains('~')));

        // The history: the saves of now, then those only in the backups ("Manual", gone from the
        // slots), each once although every backup has the coffee one; newest first.
        let h = history(&read_place(&mine, "7952987A"), &backups, 50);
        let seen: Vec<(&str, bool)> = h.iter().map(|p| (p.save.name.as_str(), p.now)).collect();
        assert_eq!(seen, [("(Autosave) Coffee", true), ("(Autosave) Coffee", true), ("Manual", false), ("Night", true)]);
        assert!(h[2].data.starts_with(&backups));
        assert!(history_json(&h).starts_with(r#"[{"data":"#));
        let _ = fs::remove_dir_all(&root);
    }
}
