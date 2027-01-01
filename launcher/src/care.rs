//! What the launcher does when a start went wrong, and what it keeps by itself.
//!
//! - **Why the game ended** (`why`): the engine's exit code and its own words in the log (`report.rs`), in plain
//!   words, with what can be done in one click.
//! - **The settings that held** (`launcher-stable.ini`, `settings-stable.ini`): those a match of five minutes or
//!   more was started with, when it ended well; put back with `repair`.
//! - **What was changed** (`launcher-history.txt`): each choice and each of the game's own settings, from what to
//!   what, when, and by whom (the page, a preset, a repair, the F10 menu).
//! - **The player's own presets** (`presets\<name>.ini`), to keep, export and import. A file from outside is
//!   untrusted: only the choices the launcher knows, each with one of its own values, are taken from it.
//! - **The long works** (`job`), told to the page, and stopped where that is safe.
//! - **Ctrl+F12** while the game runs: the log pack, made at the moment something is seen.
//!
//! All of it is kept in `%LOCALAPPDATA%\hle`, and nothing is written for a photograph (`-Shot`).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Input::KeyboardAndMouse::{MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_F12};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS,
    FileOpenDialog, FileSaveDialog, IFileDialog, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::WM_HOTKEY;
use windows::core::{HSTRING, PCWSTR};

use crate::json_str;
use crate::report::Report;
use crate::window::{args, error, game_runs, game_settings_file, later_run, local_dir, lock, paths, send, take_string, write_whole};

// ---------------------------------------------------------------------------------------------
// The long works

/// The long works under way: id, may be cancelled, asked to stop.
static JOBS: Mutex<Vec<(String, bool, bool)>> = Mutex::new(Vec::new());

/// Tells the page how a long work goes. `done` true ends it.
pub(crate) fn job(id: &str, name: &str, percent: Option<u32>, text: &str, can_cancel: bool, done: bool, ok: bool) {
    {
        let mut jobs = lock(&JOBS);
        let at = jobs.iter().position(|j| j.0 == id);
        match (at, done) {
            (Some(i), true) => {
                jobs.remove(i);
            }
            (Some(i), false) => jobs[i].1 = can_cancel,
            (None, true) => {}
            (None, false) => jobs.push((id.to_owned(), can_cancel, false)),
        }
    }
    send(format!(
        r#"{{"kind":"job","id":{},"name":{},"percent":{},"text":{},"canCancel":{},"done":{done},"ok":{ok}}}"#,
        json_str(id),
        json_str(name),
        percent.map_or("null".to_owned(), |p| p.min(100).to_string()),
        json_str(text),
        can_cancel && !done,
    ));
}

/// Whether a long work is under way.
pub(crate) fn at_work() -> bool {
    !lock(&JOBS).is_empty()
}

/// Whether the page asked to stop this work (the work looks, stops and says `done`).
pub(crate) fn cancelled(id: &str) -> bool {
    lock(&JOBS).iter().any(|j| j.0 == id && j.2)
}

/// Whether a step `launcher.ps1` says is a download alone (`Downloading ...`, `2/5: <file> ... from ...`): only
/// then may it be stopped, before anything of this PC's is replaced.
pub(crate) fn downloading(line: &str) -> bool {
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    line.starts_with("Downloading ")
        || line
            .split_once(": ")
            .and_then(|(n, rest)| n.split_once('/').filter(|(a, b)| number(a) && number(b)).map(|_| rest.contains(" from ")))
            .unwrap_or(false)
}

/// What a download stopped half way leaves behind, taken away (`what`: `ffx`, `dlss`, `anr` or `get`).
pub(crate) fn remove_parts(what: &str) {
    let hle = local_dir().join("hle");
    let parts: &[&str] = match what {
        "ffx" => &["fidelityfx.part"],
        "dlss" => &["dlss.part"],
        "anr" => &["anr.part"],
        "get" => &["downloads\\agility.nupkg.part", "downloads\\agility.part", "downloads\\vc_redist.x64.exe"],
        _ => &[],
    };
    for p in parts.iter().map(|p| hle.join(p)) {
        let _ = if p.is_dir() { fs::remove_dir_all(&p) } else { fs::remove_file(&p) };
    }
}

/// How far an update is, from the state `launcher.ps1` writes: the percentage over all its steps, and the
/// step's title.
pub(crate) fn update_step(state: &str) -> (Option<u32>, String) {
    let Some(j) = Json::read(state) else { return (None, String::new()) };
    let n = |k: &str| j.get(k).and_then(Json::number).unwrap_or(0.0);
    let title = j.get("title").and_then(Json::text).unwrap_or("").to_owned();
    if n("steps") < 1.0 {
        return (None, title);
    }
    let inside = if n("total") > 0.0 { (n("done") / n("total")).clamp(0.0, 1.0) } else { 0.0 };
    let all = ((n("step").max(1.0) - 1.0 + inside) / n("steps")).clamp(0.0, 1.0);
    (Some((all * 100.0) as u32), title)
}

// ---------------------------------------------------------------------------------------------
// A little JSON, read: the page's own list of choices, and what `launcher.ps1` answers

#[derive(Debug, PartialEq)]
pub(crate) enum Json {
    Text(String),
    Number(f64),
    List(Vec<Json>),
    Map(Vec<(String, Json)>),
    /// true, false, null: nothing here asks which.
    Word,
}

impl Json {
    pub(crate) fn read(s: &str) -> Option<Json> {
        let mut rest = s.trim_start_matches('\u{feff}');
        Self::value(&mut rest, 0)
    }

    fn value(s: &mut &str, depth: u32) -> Option<Json> {
        *s = s.trim_start();
        // Nothing of ours goes deeper: a file made to is refused, not followed.
        if depth > 32 {
            return None;
        }
        match s.chars().next()? {
            '"' => Self::quoted(s).map(Json::Text),
            '[' => {
                *s = &s[1..];
                let mut list = Vec::new();
                while !Self::ends(s, ']')? {
                    list.push(Self::value(s, depth + 1)?);
                }
                Some(Json::List(list))
            }
            '{' => {
                *s = &s[1..];
                let mut map = Vec::new();
                while !Self::ends(s, '}')? {
                    let name = Self::quoted(s)?;
                    *s = s.trim_start().strip_prefix(':')?;
                    map.push((name, Self::value(s, depth + 1)?));
                }
                Some(Json::Map(map))
            }
            _ => {
                let end = s.find(|c: char| matches!(c, ',' | ']' | '}') || c.is_whitespace()).unwrap_or(s.len());
                let (word, rest) = s.split_at(end);
                *s = rest;
                match (word, word.parse()) {
                    (_, Ok(n)) => Some(Json::Number(n)),
                    ("true" | "false" | "null", _) => Some(Json::Word),
                    _ => None,
                }
            }
        }
    }

    /// Past a comma, or past `close` (true: the list is over).
    fn ends(s: &mut &str, close: char) -> Option<bool> {
        *s = s.trim_start();
        if let Some(rest) = s.strip_prefix(close) {
            *s = rest;
            return Some(true);
        }
        *s = s.strip_prefix(',').unwrap_or(*s).trim_start();
        (!s.is_empty()).then_some(false)
    }

    fn quoted(s: &mut &str) -> Option<String> {
        let body = s.trim_start().strip_prefix('"')?;
        let mut escaped = false;
        let end = body.char_indices().find_map(|(i, c)| {
            let last = c == '"' && !escaped;
            escaped = c == '\\' && !escaped;
            last.then_some(i)
        })?;
        *s = &body[end + 1..];
        crate::json_unquote(&body[..=end])
    }

    pub(crate) fn get(&self, name: &str) -> Option<&Json> {
        match self {
            Json::Map(m) => m.iter().find(|(k, _)| k == name).map(|(_, v)| v),
            _ => None,
        }
    }

    pub(crate) fn text(&self) -> Option<&str> {
        match self {
            Json::Text(t) => Some(t),
            _ => None,
        }
    }

    pub(crate) fn number(&self) -> Option<f64> {
        match self {
            Json::Number(n) => Some(*n),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// What the launcher keeps of its own

fn hle_dir() -> PathBuf {
    local_dir().join("hle")
}

fn care_file() -> PathBuf {
    hle_dir().join("launcher-care.txt")
}

/// One writer at a time, for the files of this module.
static WRITING: Mutex<()> = Mutex::new(());

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The value of `name` in `NAME=value` lines; an empty one is none.
fn pair(text: &str, name: &str) -> Option<String> {
    crate::setting(text, name).filter(|v| !v.is_empty()).map(str::to_owned)
}

/// The same lines with `name` at `value`; an empty one takes the line away.
fn with_pair(text: &str, name: &str, value: &str) -> String {
    let mut out: String = text
        .lines()
        .filter(|l| !l.split_once('=').is_some_and(|(k, _)| k.trim() == name))
        .map(|l| format!("{l}\r\n"))
        .collect();
    let value = value.replace(['\r', '\n'], " ");
    if !value.trim().is_empty() {
        out.push_str(&format!("{name}={}\r\n", value.trim()));
    }
    out
}

/// Something the launcher keeps for itself (`launcher-care.txt`), if it is there.
pub(crate) fn kept(name: &str) -> Option<String> {
    pair(&fs::read_to_string(care_file()).unwrap_or_default(), name)
}

/// Keeps it; an empty value takes it away. One line, and no `=` in the name.
pub(crate) fn keep(name: &str, value: &str) {
    if args().shot.is_some() {
        return;
    }
    let _one = lock(&WRITING);
    let text = fs::read_to_string(care_file()).unwrap_or_default();
    let _ = write_whole(&care_file(), &with_pair(&text, name, value));
}

// ---------------------------------------------------------------------------------------------
// The choices, as names and values

/// Every choice of the launcher, in the page's order: its name and the values it takes, the first its default
/// (none for a text of the player's: a path, the extra settings).
fn known() -> &'static [(String, Vec<String>)] {
    static KNOWN: OnceLock<Vec<(String, Vec<String>)>> = OnceLock::new();
    KNOWN.get_or_init(|| read_spec(crate::SPEC))
}

fn read_spec(spec: &str) -> Vec<(String, Vec<String>)> {
    let mut out = Vec::new();
    let Some(spec) = Json::read(spec) else { return out };
    if let Some(Json::Map(options)) = spec.get("options") {
        for (key, values) in options {
            let Json::List(values) = values else { continue };
            let values = values.iter().filter_map(|v| match v {
                Json::List(v) => v.first().and_then(Json::text).map(str::to_owned),
                _ => None,
            });
            out.push((key.clone(), values.collect()));
        }
    }
    if let Some(Json::Map(presets)) = spec.get("warmPresets") {
        out.push(("WarmPreset".to_owned(), presets.iter().map(|(k, _)| k.clone()).collect()));
    }
    if let Some(Json::List(texts)) = spec.get("texts") {
        out.extend(texts.iter().filter_map(Json::text).map(|t| (t.to_owned(), Vec::new())));
    }
    out
}

/// What a choice takes beside its list (`launcher.ps1`, `$accepts`): the F10 menu's other values, or any number
/// between two; and the values of an earlier version, each with what it is now (`$renamedValues`).
#[derive(Default)]
struct Beside {
    values: Vec<(String, String)>,
    numbers: Vec<(String, f64, f64, bool)>,
    renamed: Vec<(String, String, String)>,
}

fn beside() -> &'static Beside {
    static BESIDE: OnceLock<Beside> = OnceLock::new();
    BESIDE.get_or_init(|| {
        let mut out = Beside::default();
        let Some(spec) = Json::read(crate::SPEC) else { return out };
        if let Some(Json::Map(accepts)) = spec.get("accepts") {
            for (key, what) in accepts {
                match what {
                    Json::List(list) => out.values.extend(list.iter().filter_map(|v| match v {
                        Json::List(v) => v.first().and_then(Json::text).map(|v| (key.clone(), v.to_owned())),
                        _ => None,
                    })),
                    Json::Map(_) => {
                        let number = |k: &str| match what.get(k) {
                            Some(Json::Number(n)) => *n,
                            _ => f64::NAN,
                        };
                        out.numbers.push((key.clone(), number("min"), number("max"), what.get("whole").is_some()));
                    }
                    _ => {}
                }
            }
        }
        if let Some(Json::Map(renamed)) = spec.get("renamedValues") {
            for (key, values) in renamed {
                let Json::Map(values) = values else { continue };
                out.renamed.extend(values.iter().filter_map(|(old, new)| Some((key.clone(), old.clone(), new.text()?.to_owned()))));
            }
        }
        out
    })
}

/// The value as the launcher writes it, when `key` takes it (as `takenValue` of `ui/taken.js` and `Test-Choice`
/// of `launcher.ps1`): one of its `values`, or of what it takes beside them.
fn allowed(key: &str, values: &[String], value: &str) -> Option<String> {
    let value = value.trim();
    let beside = beside();
    let value = beside.renamed.iter().find(|(k, old, _)| k == key && old == value).map_or(value, |(_, _, new)| new);
    let own = values.iter().chain(beside.values.iter().filter(|(k, _)| k == key).map(|(_, v)| v)).find(|v| v.eq_ignore_ascii_case(value));
    if own.is_some() {
        return own.cloned();
    }
    let (_, min, max, whole) = beside.numbers.iter().find(|(k, ..)| k == key)?;
    let plain = if *whole { value } else { value.strip_prefix(['-', '+']).unwrap_or(value) };
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    let written = match plain.split_once('.') {
        Some((a, b)) => !whole && digits(a) && digits(b),
        None => digits(plain),
    };
    let n: f64 = value.parse().ok().filter(|_| written)?;
    if n < *min || n > *max {
        return None;
    }
    // The same number as one of the list: written as the list has it.
    Some(values.iter().find(|v| v.parse() == Ok(n)).cloned().unwrap_or_else(|| n.to_string()))
}

/// The choices a file has: each one known, at its default when the file does not say it or says a value it
/// does not take (as the page and `launcher.ps1` read it).
fn choices(text: &str) -> Vec<(&'static str, String)> {
    known()
        .iter()
        .map(|(key, values)| {
            let said = crate::window::choice(text, key);
            let value = match values.first() {
                None => said,
                Some(first) => allowed(key, values, &said).unwrap_or_else(|| first.clone()),
            };
            (key.as_str(), value)
        })
        .collect()
}

/// A setting changed: its name, from, to.
type Change = (String, String, String);

fn choices_changed(from: &str, to: &str) -> Vec<Change> {
    choices(from).into_iter().zip(choices(to)).filter(|(a, b)| a.1 != b.1).map(|(a, b)| (a.0.to_owned(), a.1, b.1)).collect()
}

/// `text` with a choice at `value`: its line changed where it is, else one more.
fn with_choice(text: &str, key: &str, value: &str) -> String {
    let is = |l: &str| l.split_once('=').is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case(key));
    let value = value.replace(['\r', '\n'], " ");
    let mut out: Vec<String> = text.lines().map(|l| if is(l) { format!("{key}={value}") } else { l.to_owned() }).collect();
    if !text.lines().any(is) {
        out.push(format!("{key}={value}"));
    }
    out.join("\r\n") + "\r\n"
}

/// The sections of the game's own settings file whose settings are the picture's (not its folders, not its language).
const GAME_SECTIONS: [&str; 2] = [crate::lab::PICTURE_SECTION, "untested"];

/// What differs between two of the game's settings files: section, name, from, to (`default`: not said).
fn game_changed(from: &str, to: &str) -> Vec<(&'static str, Change)> {
    let mut out = Vec::new();
    for section in GAME_SECTIONS {
        let (a, b) = (crate::lab::values_in(from, section), crate::lab::values_in(to, section));
        for key in a.keys().chain(b.keys()).collect::<BTreeSet<_>>() {
            let of = |m: &std::collections::BTreeMap<String, String>| m.get(key).filter(|v| !v.is_empty()).map_or("default", String::as_str).to_owned();
            let (from, to) = (of(&a), of(&b));
            if key != "language" && !from.eq_ignore_ascii_case(&to) {
                out.push((section, (key.clone(), from, to)));
            }
        }
    }
    out
}

fn change_json((key, from, to): &Change) -> String {
    format!(r#"{{"key":{},"from":{},"to":{}}}"#, json_str(key), json_str(from), json_str(to))
}

// ---------------------------------------------------------------------------------------------
// What was changed, and when

/// The most changes kept, and the most the page gets.
const HISTORY_KEPT: usize = 600;
const HISTORY_SHOWN: usize = 300;
/// The same setting changed again so soon is one change (a slider, a word being typed).
const SAME_CHANGE_S: u64 = 20;

#[derive(Debug, Clone, PartialEq)]
struct Past {
    at: u64,
    by: String,
    change: Change,
}

fn history_file() -> PathBuf {
    hle_dir().join("launcher-history.txt")
}

/// One change a line: when, by whom, the name, from, to, with a tab between.
fn read_history(text: &str) -> Vec<Past> {
    text.lines()
        .filter_map(|l| {
            let mut f = l.split('\t');
            let (at, by, key) = (f.next()?.parse().ok()?, f.next()?, f.next().filter(|k| !k.is_empty())?);
            Some(Past { at, by: by.to_owned(), change: (key.to_owned(), f.next()?.to_owned(), f.next()?.to_owned()) })
        })
        .collect()
}

fn history_text(list: &[Past]) -> String {
    let flat = |s: &str| s.replace(['\t', '\r', '\n'], " ");
    list.iter().map(|p| format!("{}\t{}\t{}\t{}\t{}\r\n", p.at, flat(&p.by), flat(&p.change.0), flat(&p.change.1), flat(&p.change.2))).collect()
}

fn history_add(list: &mut Vec<Past>, mut new: Past) {
    let same = |p: &Past| p.change.0 == new.change.0 && p.by == new.by && new.at.saturating_sub(p.at) <= SAME_CHANGE_S;
    if let Some(i) = list.iter().rposition(same) {
        new.change.1 = list.remove(i).change.1;
    }
    if new.change.1 != new.change.2 {
        list.push(new);
    }
    let extra = list.len().saturating_sub(HISTORY_KEPT);
    list.drain(..extra);
}

/// Who changes what is saved next, when the page said so (`by`), and since when.
static BY: Mutex<Option<(&'static str, Instant)>> = Mutex::new(None);

fn by_now() -> &'static str {
    lock(&BY).filter(|(_, since)| since.elapsed() < Duration::from_secs(3)).map_or("page", |(by, _)| by)
}

fn remember(by: &str, changes: impl IntoIterator<Item = Change>) {
    let mut changes = changes.into_iter().peekable();
    if args().shot.is_some() || changes.peek().is_none() {
        return;
    }
    let _one = lock(&WRITING);
    let mut list = read_history(&fs::read_to_string(history_file()).unwrap_or_default());
    let at = now();
    for change in changes {
        history_add(&mut list, Past { at, by: by.to_owned(), change });
    }
    let _ = write_whole(&history_file(), &history_text(&list));
}

fn history_json(list: &[Past]) -> String {
    let items = list.iter().rev().take(HISTORY_SHOWN).map(|p| {
        let c = change_json(&p.change);
        format!(r#"{{"at":{},"by":{},{}"#, p.at, json_str(&p.by), &c[1..])
    });
    format!(r#"{{"kind":"history","items":[{}]}}"#, items.collect::<Vec<_>>().join(","))
}

/// The page saved its choices: `old` is what the file had (None: there was no file).
pub(crate) fn saved(old: Option<&str>, new: &str) {
    if let Some(old) = old {
        remember(by_now(), choices_changed(old, new));
        stable_again();
    }
}

/// The page changed one of the game's own settings: its file before and after.
pub(crate) fn game_saved(old: &str, new: &str) {
    remember(by_now(), game_changed(old, new).into_iter().map(|(_, c)| c));
    stable_again();
}

// ---------------------------------------------------------------------------------------------
// The settings that held

/// A match shorter than this proves nothing.
const HELD_S: f64 = 300.0;
/// Choices that are no part of what holds: this PC's folders, the launcher's own, the records of a start.
const NOT_HELD: [&str; 11] =
    ["Exe", "Config", "FidelityFX", "DataDir", "LauncherLanguage", "Notify", "CheckUpdates", "KeepLogs", "AutoBackup", "LogFile", "FrameTimes"];

/// What the start under way was started with: the choices, and the game's own settings file (None: not there yet).
static STARTED: Mutex<Option<(String, Option<String>)>> = Mutex::new(None);
/// Stop was pressed here: the end that follows is no fault.
static STOPPED: AtomicBool = AtomicBool::new(false);

fn stable_choices() -> PathBuf {
    hle_dir().join("launcher-stable.ini")
}

fn stable_game() -> PathBuf {
    hle_dir().join("settings-stable.ini")
}

/// A start of the game is under way, on these choices.
pub(crate) fn started(settings: &str) {
    STOPPED.store(false, Ordering::Release);
    let game = game_settings_file().ok().and_then(|f| fs::read_to_string(f).ok());
    *lock(&STARTED) = Some((settings.to_owned(), game));
    later_run(|hwnd| pack_key(hwnd, true));
}

/// Stop was pressed.
pub(crate) fn stopping() {
    STOPPED.store(true, Ordering::Release);
}

/// The start ended, however it went.
pub(crate) fn over() {
    later_run(|hwnd| pack_key(hwnd, false));
}

fn keep_stable(choices: &str, game: Option<&str>, minutes: u64) {
    if write_whole(&stable_choices(), choices).is_err() {
        return;
    }
    match game {
        Some(text) => {
            let _ = write_whole(&stable_game(), text);
        }
        None => {
            let _ = fs::remove_file(stable_game());
        }
    }
    keep("StableWhen", &now().to_string());
    keep("StableMinutes", &minutes.to_string());
}

/// What putting the settings that held back would change now.
struct Back {
    choices: Vec<Change>,
    game: Vec<(&'static str, Change)>,
}

fn stable_back() -> Option<Back> {
    let kept = fs::read_to_string(stable_choices()).ok()?;
    let now = fs::read_to_string(&paths().settings).unwrap_or_default();
    let mut back = Back { choices: choices_changed(&now, &kept), game: Vec::new() };
    back.choices.retain(|c| !NOT_HELD.contains(&c.0.as_str()));
    if let (Ok(kept), Some(now)) = (fs::read_to_string(stable_game()), game_settings_file().ok().and_then(|f| fs::read_to_string(f).ok())) {
        back.game = game_changed(&now, &kept);
    }
    Some(back)
}

/// `"when":...,"minutes":...,"changes":[...]` of the settings that held; None when there are none yet.
fn stable_fields() -> Option<String> {
    let when: u64 = kept("StableWhen")?.parse().ok()?;
    let minutes: u64 = kept("StableMinutes").and_then(|m| m.parse().ok()).unwrap_or(0);
    let back = stable_back()?;
    let changes = back.choices.iter().chain(back.game.iter().map(|(_, c)| c)).map(change_json).collect::<Vec<_>>().join(",");
    Some(format!(r#""when":{when},"minutes":{minutes},"changes":[{changes}]"#))
}

/// The last `stable` the page has.
static STABLE_SAID: Mutex<Option<String>> = Mutex::new(None);

/// `stable` for the page's `init`: always there, null when nothing is kept yet.
pub(crate) fn stable_json() -> String {
    let fields = stable_fields();
    let j = fields.as_ref().map_or("null".to_owned(), |f| format!("{{{f}}}"));
    *lock(&STABLE_SAID) = Some(fields.unwrap_or_default());
    j
}

/// Said again when it is not what the page has.
fn stable_again() {
    if args().shot.is_some() {
        return;
    }
    let fields = stable_fields().unwrap_or_default();
    let mut said = lock(&STABLE_SAID);
    if said.as_deref() == Some(fields.as_str()) {
        return;
    }
    send(format!(r#"{{"kind":"stable",{}}}"#, if fields.is_empty() { r#""when":null"# } else { fields.as_str() }));
    *said = Some(fields);
}

/// A match ended (not a preload): what was changed in it goes in the history, its settings are kept when it
/// held, and why it ended goes to the page: a JSON object, or null when there is nothing to say.
pub(crate) fn ended(r: &Report, seconds: u64) -> String {
    let stopped = STOPPED.swap(false, Ordering::AcqRel);
    let with = lock(&STARTED).take();
    remember("F10", r.f10.iter().map(|c| (c.name.clone(), c.from.clone(), c.to.clone())));
    let played = if r.told_apart { r.play_s } else { seconds as f64 };
    let well = !stopped && r.exit == Some(0) && r.fault.is_none() && !r.card_lost;
    if well
        && played >= HELD_S
        && let Some((choices, game)) = &with
    {
        keep_stable(choices, game.as_deref(), (played / 60.0) as u64);
    }
    stable_again();
    if stopped { "null".to_owned() } else { told(r, seconds) }
}

/// Why a match ended badly, for the page ("null" when it did not): also one that no window saw end, read
/// later from its log. Nothing is kept.
pub(crate) fn told(r: &Report, seconds: u64) -> String {
    let differs = stable_back().is_some_and(|b| !b.choices.is_empty() || !b.game.is_empty());
    why(r, seconds, differs, crate::window::nv_heap_low).map_or("null".to_owned(), |w| w.json())
}

// ---------------------------------------------------------------------------------------------
// Why the game ended

/// Why, in words, and what can be done: a button's word and the page's message that does it.
#[derive(Debug, PartialEq)]
struct Why {
    title: String,
    text: String,
    fix: Vec<(&'static str, &'static str)>,
}

impl Why {
    fn json(&self) -> String {
        let fix = self.fix.iter().map(|(label, act)| format!(r#"{{"label":{},"do":{}}}"#, json_str(label), json_str(act)));
        format!(r#"{{"title":{},"text":{},"fix":[{}]}}"#, json_str(&self.title), json_str(&self.text), fix.collect::<Vec<_>>().join(","))
    }
}

const PACK: (&str, &str) = ("Make the log pack", "logPack");
const STABLE: (&str, &str) = ("Put the settings back", "repair\nstable");
const NO_MODS: (&str, &str) = ("Turn mods off", "repair\nnomods");

/// The game's own program, as the engine names its copy of the one version it knows by its addresses.
const TITLE_IMAGE: &str = "hle-image-b99f876b74d4a77f.dll";

/// The places where the game stops itself and the reason is known (docs/troubleshooting-and-crashes.md, and the
/// engine's own table, crates/hle-loader/src/hooks.rs): what happened, and what to do.
const KNOWN_PLACES: &[(&[usize], &str, &str)] = &[
    (
        &[0x3e42541],
        "A file of the game is missing",
        "data\\ttdb\\graphics\\ttdb_graphics.ttpf (34,411,776 bytes) is not in the game's folder. Put it back from a complete copy.",
    ),
    (
        &[0x2237178, 0x2237320],
        "The game could not open its files",
        "appdata0.rpf is missing, damaged or renamed, or the game's program is not in the folder of the .rpf files.",
    ),
    (
        &[0x1ce6e13, 0x29defb1],
        "A file of the game is damaged",
        "One of its .rpf files is cut short or full of zeros, though its size looks right. Copy them again.",
    ),
    (&[0x247af2d], "The game cannot draw at that size", "In Graphics, choose another Resolution from the list."),
    (&[0x2473e88], "The picture asks for too much", "Choose a lower step in Upscaling, or put the Lab back to its defaults."),
    (&[0x2219650], "Too large a picture for the lower World detail", "Choose another step in Upscaling."),
    (
        &[0x4dcbc9d],
        "The game found nowhere to play its sound",
        "In Windows' sound settings, set Spatial sound once on the device you listen with. Then start again.",
    ),
    (
        &[0x2279daa],
        "The room for textures ran out",
        "Put Streaming memory back to Automatic and lower Texture detail. It happens on cards with 6 or 8 GB.",
    ),
    (
        &[0x2215c35, 0x23cf683],
        "The game stood still for 30 seconds",
        "It then closes by itself. Most often shaders were being made for the first time, or the disk is slow. Start again: what was made is kept.",
    ),
];

/// Windows took the card away, or says it hung: the codes a program ends with then.
fn card_code(code: i32) -> bool {
    matches!(code as u32, 0x887A_0005 | 0x887A_0006 | 0x887A_0007 | 0x887A_0020)
}

/// A file of the graphics driver, by its name.
fn driver_module(name: &str) -> bool {
    ["atidx", "atiux", "amdxx", "amdxc", "amdxn", "nvwgf", "nvoglv", "nvgpucomp", "igd", "igc"].iter().any(|p| name.starts_with(p))
}

/// "1 h 5 min", "4 min 50 s", "35 s".
fn span(s: u64) -> String {
    match s {
        0..60 => format!("{s} s"),
        60..3600 => format!("{} min {} s", s / 60, s % 60),
        _ => format!("{} h {} min", s / 3600, s / 60 % 60),
    }
}

/// `s` as a sentence: a capital, and a full stop.
fn sentence(s: &str) -> String {
    let mut c = s.trim().chars();
    let s: String = c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default();
    if s.is_empty() || s.ends_with(['.', '!', '?']) { s } else { s + "." }
}

/// Why this start ended; None when it ended well, or nothing is known. `differs`: putting the settings that held
/// back would change something. `heap_low`: on an NVIDIA card, the driver's shader memory is still too small
/// (asked only when it matters: it takes a moment).
fn why(r: &Report, seconds: u64, differs: bool, heap_low: impl FnOnce() -> bool) -> Option<Why> {
    let say = |title: &str, text: &str, fix: Vec<(&'static str, &'static str)>| Some(Why { title: title.to_owned(), text: text.to_owned(), fix });
    let modded = r.mods.iter().any(|m| m.ok);
    // What may have done it, the likeliest first; the pack for help always last.
    let ways = |mods_first: bool| {
        let mut v = Vec::new();
        if mods_first && modded {
            v.push(NO_MODS);
        }
        if differs {
            v.push(STABLE);
        }
        if !mods_first && modded {
            v.push(NO_MODS);
        }
        v.push(PACK);
        v
    };
    // The engine never ran, or gave up before the game was on: its own words.
    if let Some(e) = &r.refused
        && r.exit != Some(0)
        && r.exit != Some(78)
    {
        return say("The game did not start", &sentence(e), if r.exit.is_some() { vec![PACK] } else { Vec::new() });
    }
    let code = r.exit?;
    if code == 78 {
        return say("This card has no ray tracing", "The game needs DirectX ray tracing. It can start with ray tracing off: not tested.", Vec::new());
    }
    let (module, at) = match r.fault.as_deref().and_then(|f| f.rsplit_once('+')) {
        Some((m, at)) => (m.to_ascii_lowercase(), usize::from_str_radix(at.trim_start_matches("0x"), 16).ok()),
        None => (String::new(), None),
    };
    if r.card_lost || card_code(code) || driver_module(&module) {
        let title = "The graphics driver stopped the game";
        if heap_low() {
            return say(title, "On NVIDIA the first thing to try is the shader memory, still the driver's 512 MB: This PC sets it.", ways(false));
        }
        if r.card_out.is_some_and(|n| n > 0) {
            return say(title, "The card had run out of memory before. Lower Texture detail or World detail first.", ways(false));
        }
        return say(title, "The card stopped answering. Update its driver, and take any overclock off.", ways(false));
    }
    if module == TITLE_IMAGE
        && let Some((_, title, text)) = KNOWN_PLACES.iter().find(|(places, ..)| at.is_some_and(|a| places.contains(&a)))
    {
        return say(title, text, if differs { vec![STABLE] } else { Vec::new() });
    }
    if let Some((cause, helps)) = &r.known {
        return say("The game closed by itself", format!("{} {}", sentence(cause), sentence(helps)).trim_end(), ways(false));
    }
    if code == 0 {
        return None;
    }
    let stem = module.rsplit_once('.').map_or(module.as_str(), |(s, _)| s);
    if let Some(m) = r.mods.iter().find(|m| !stem.is_empty() && m.name.eq_ignore_ascii_case(stem)) {
        return say(&format!("The mod {} stopped the game", m.name), "Turn mods off, or take this one out, and start again.", ways(true));
    }
    // The engine's own stop when it has no memory left for what the game asks.
    if r.ram_out > 0 && code as u32 == 0xC000_0409 {
        return say("Windows ran out of memory", "Close the browser and other large programs, and look at the page file in System.", ways(false));
    }
    if module == "hle.exe" || code == 101 || code as u32 == 0xC000_0409 {
        return say("The engine stopped by itself", "This is a fault of Citrone's own. The log pack says where: send it, please.", {
            let mut v = ways(false);
            v.rotate_right(1);
            v
        });
    }
    // Ended by another program (Task Manager gives 1, PowerShell -1), or with Windows.
    if r.fault.is_none() && matches!(code as u32, 1 | 0xFFFF_FFFF | 0xC000_013A | 0x4001_0004) {
        return say("The game was closed from outside", &format!("After {}, by Windows or by another program, such as Task Manager.", span(seconds)), Vec::new());
    }
    let text = if module.is_empty() || module == TITLE_IMAGE {
        format!("After {}.", span(seconds))
    } else {
        format!("After {}, in {module}.", span(seconds))
    };
    say("The game closed by itself", &text, ways(true))
}

// ---------------------------------------------------------------------------------------------
// The repairs

const NOT_WHILE: &str = "Not while the game runs: close it first.";

/// How a repair went; `settings`: the choices file as it is now, when the repair wrote it. An empty `text` when it
/// went well: the page has its own words.
fn repaired(what: &str, ok: bool, text: &str, settings: Option<&str>) {
    send(format!(
        r#"{{"kind":"repaired","what":{},"ok":{ok},"text":{},"settings":{}}}"#,
        json_str(what),
        json_str(text),
        settings.map_or("null".to_owned(), json_str)
    ));
}

fn repair(what: &str) {
    if !matches!(what, "nomods" | "cache" | "stable") || args().shot.is_some() {
        return;
    }
    if game_runs() {
        return repaired(what, false, NOT_WHILE, None);
    }
    match what {
        "cache" => crate::window::empty_caches(|ok, text| repaired("cache", ok, if ok { "" } else { text }, None)),
        "nomods" => put_back(what, Back { choices: vec![("Mods".to_owned(), String::new(), "off".to_owned())], game: Vec::new() }),
        _ => match stable_back() {
            Some(back) => put_back(what, back),
            None => repaired(what, false, "No settings that held are kept yet: they are after a good match of five minutes or more.", None),
        },
    }
}

/// Writes the changes of a repair in the two files, and says how it went.
fn put_back(what: &str, back: Back) {
    let p = &paths().settings;
    let old = match crate::read_choices(p, paths().settings_given) {
        Ok(t) => t,
        Err(e) => return repaired(what, false, &e, None),
    };
    let new = back.choices.iter().fold(old.clone(), |t, (key, _, to)| with_choice(&t, key, to));
    // The game's own file first: when it cannot be written nothing is changed.
    if !back.game.is_empty() {
        let written = game_settings_file().and_then(|f| {
            let old = fs::read_to_string(&f).map_err(|e| e.to_string())?;
            let new = back.game.iter().fold(old, |t, (section, (key, _, to))| crate::lab::set_in(&t, section, key, to));
            write_whole(&f, &new).map_err(|e| format!("{} not written: {e}", f.display()))
        });
        if let Err(e) = written {
            return repaired(what, false, &e, None);
        }
    }
    if new != old
        && let Err(e) = write_whole(p, &new)
    {
        let half = if back.game.is_empty() { "" } else { " The game's own settings were put back." };
        return repaired(what, false, &format!("The choices could not be kept in {}: {e}.{half}", p.display()), None);
    }
    remember("repair", choices_changed(&old, &new).into_iter().chain(back.game.into_iter().map(|(_, c)| c)));
    stable_again();
    repaired(what, true, "", Some(&new));
}

// ---------------------------------------------------------------------------------------------
// The player's own presets

/// Choices no preset has: the launcher's own, and the records of a start. The texts (folders, the extra settings) are
/// left out as well: they are this PC's.
const NOT_IN_PRESETS: [&str; 8] =
    ["LauncherLanguage", "Notify", "CheckUpdates", "KeepLogs", "AutoBackup", "LogFile", "FrameTimes", "Build"];
/// A file larger than this is no preset.
const PRESET_BYTES: u64 = 64 << 10;
const PRESETS_AT_MOST: usize = 200;
const PRESET_HEAD: &str = "# Citrone preset: ";

fn presets_dir() -> PathBuf {
    hle_dir().join("presets")
}

/// A preset's name as it may name a file: letters, digits and a few signs, at most 40; none of Windows' own names.
fn preset_name(raw: &str) -> Option<String> {
    let n = raw.trim();
    let signs = n.chars().all(|c| c.is_alphanumeric() || " -_.()+&'!".contains(c));
    let device = n.split('.').next().unwrap_or("").trim().to_ascii_uppercase();
    let numbered = |p: &str| device.strip_prefix(p).is_some_and(|d| d.chars().count() == 1);
    let taken = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&device.as_str()) || numbered("COM") || numbered("LPT");
    (signs && !taken && (1..=40).contains(&n.chars().count()) && !n.starts_with('.') && !n.ends_with('.')).then(|| n.to_owned())
}

/// The choices a preset's file has: only those a preset may have, each with a value it takes. The Lab's
/// engine tests only by their own names and values.
fn preset_choices(text: &str) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    // The game's own settings follow in their sections, as in its file.
    let text = text.split("\n[").next().unwrap_or_default();
    for (key, values) in known() {
        let there = text.lines().filter_map(|l| l.split_once('=')).any(|(k, _)| k.trim().eq_ignore_ascii_case(key));
        if !there || NOT_IN_PRESETS.contains(&key.as_str()) {
            continue;
        }
        let said = crate::window::choice(text, key);
        if key == "LabEngine" {
            out.push((key.as_str(), crate::lab::engine_changed(&said).join(";")));
        } else if let Some(v) = allowed(key, values, &said) {
            out.push((key.as_str(), v));
        }
    }
    out
}

/// The game's own settings the page has rows for, as a settings file or a preset's says them: section, name,
/// value; only those it has, or with `all` the others too, as `default`. A value a row does not take is left out.
fn preset_game(text: &str, all: bool) -> Vec<(&'static str, String, String)> {
    let mut out = Vec::new();
    for section in GAME_SECTIONS {
        let said = crate::lab::values_in(text, section);
        let picture = section == crate::lab::PICTURE_SECTION;
        let keys: Vec<String> = if picture {
            crate::lab::PICTURE.iter().map(|row| row.0.to_owned()).collect()
        } else {
            crate::lab::settings().into_iter().map(|(key, _)| key).collect()
        };
        for key in keys {
            let value = match said.get(&key).filter(|v| !v.is_empty()) {
                Some(v) => v.clone(),
                None if all => "default".to_owned(),
                None => continue,
            };
            let fits = if picture { crate::lab::picture_allowed(&key, &value) } else { crate::lab::allowed(&key, &value) };
            if fits {
                out.push((section, key, value));
            }
        }
    }
    out
}

/// A preset's file: the choices, then the game's own settings in their sections.
fn preset_text(name: &str, choices: &[(&str, String)], game: &[(&str, String, String)]) -> String {
    let mut out = format!("{PRESET_HEAD}{name}\r\n");
    out.extend(choices.iter().map(|(k, v)| format!("{k}={v}\r\n")));
    for section in GAME_SECTIONS {
        let mut rows = game.iter().filter(|g| g.0 == section).peekable();
        if rows.peek().is_some() {
            out.push_str(&format!("[{section}]\r\n"));
            out.extend(rows.map(|(_, k, v)| format!("{k}={v}\r\n")));
        }
    }
    out
}

/// A preset's file read whole, when it is small enough to be one.
fn read_preset(file: &Path) -> Option<String> {
    let there = fs::metadata(file).is_ok_and(|m| m.is_file() && m.len() <= PRESET_BYTES);
    there.then(|| fs::read(file).ok()).flatten().map(|b| String::from_utf8_lossy(&b).trim_start_matches('\u{feff}').to_owned())
}

fn presets() -> String {
    let mut items: Vec<(u64, String, String)> = fs::read_dir(presets_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let file = e.path();
            let name = file.file_name()?.to_str()?.strip_suffix(".ini").and_then(preset_name)?;
            let text = read_preset(&file)?;
            let choices = preset_choices(&text).into_iter().map(|(k, v)| (k.to_owned(), v));
            let choices = choices.chain(preset_game(&text, false).into_iter().map(|(_, k, v)| (k, v)));
            let when = e.metadata().ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs();
            let choices = choices.map(|(k, v)| format!("{}:{}", json_str(&k), json_str(&v))).collect::<Vec<_>>().join(",");
            Some((when, name, choices))
        })
        .collect();
    items.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    items.truncate(PRESETS_AT_MOST);
    let items = items.iter().map(|(when, name, c)| format!(r#"{{"name":{},"when":{when},"choices":{{{c}}}}}"#, json_str(name)));
    format!(r#"{{"kind":"ownPresets","items":[{}]}}"#, items.collect::<Vec<_>>().join(","))
}

/// The file of the preset the page names, when the name is a preset's.
fn preset_file(raw: &str) -> Result<(String, PathBuf), String> {
    let name = preset_name(raw).ok_or("A preset's name has letters and digits, and at most 40 of them.")?;
    let file = presets_dir().join(format!("{name}.ini"));
    Ok((name, file))
}

fn preset_save(raw: &str) -> Result<(), String> {
    let (name, file) = preset_file(raw)?;
    let now = crate::read_choices(&paths().settings, paths().settings_given)?;
    // Every choice, those at their default too: applied, the preset gives this and nothing else.
    let all: String = choices(&now).iter().map(|(k, v)| format!("{k}={v}\r\n")).collect();
    let game = game_settings_file().and_then(|f| match fs::read_to_string(f) {
        Ok(text) => Ok(text),
        // Not there before the first start: everything at its default.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("The game's settings could not be read: {e}")),
    })?;
    write_whole(&file, &preset_text(&name, &preset_choices(&all), &preset_game(&game, true))).map_err(|e| format!("The preset could not be kept: {e}"))
}

fn preset_delete(raw: &str) -> Result<(), String> {
    let (_, file) = preset_file(raw)?;
    if !file.is_file() || crate::window::to_recycle_bin(&[file]) { Ok(()) } else { Err("The preset could not be taken away.".to_owned()) }
}

/// Imports a preset's file, under its own name, or that name and a number when one has it.
fn preset_import(from: &Path) -> Result<(), String> {
    let text = read_preset(from).ok_or("That file is not a preset.")?;
    let (choices, game) = (preset_choices(&text), preset_game(&text, false));
    if choices.is_empty() && game.is_empty() {
        return Err("That file has no setting this launcher knows.".to_owned());
    }
    let said = text.lines().find_map(|l| l.strip_prefix(PRESET_HEAD)).and_then(preset_name);
    let base = said.or_else(|| from.file_stem().and_then(|s| s.to_str()).and_then(preset_name)).unwrap_or_else(|| "Imported".to_owned());
    // Room for the number.
    let short: String = base.chars().take(35).collect();
    let mut free = std::iter::once(base).chain((2..PRESETS_AT_MOST).map(|n| format!("{} {n}", short.trim_end())));
    let name = free.find(|n| !presets_dir().join(format!("{n}.ini")).exists()).ok_or("There are too many presets by that name.")?;
    let (name, file) = preset_file(&name)?;
    write_whole(&file, &preset_text(&name, &choices, &game)).map_err(|e| format!("The preset could not be kept: {e}"))
}

/// The list again, or why it did not work.
fn presets_after(done: Result<(), String>) {
    if let Err(e) = done {
        send(error(&e));
    }
    send(presets());
}

/// The kind of a preset's file, for Windows' dialogs.
fn preset_files() -> (&'static str, &'static str) {
    (if crate::window::it() { "Preset (*.ini)" } else { "Presets (*.ini)" }, "*.ini")
}

fn preset_export(raw: String) {
    later_run(move |hwnd| {
        let done = preset_file(&raw).and_then(|(name, file)| {
            let text = read_preset(&file).ok_or("That preset is not there any more.")?;
            let title = if crate::window::it() { "Esporta il preset" } else { "Export the preset" };
            match ask_save(hwnd, title, preset_files().0, preset_files().1, &format!("{name}.ini")) {
                // Written again from its choices: nothing else that may be in the file goes out.
                Some(to) => fs::write(&to, preset_text(&name, &preset_choices(&text), &preset_game(&text, false))).map_err(|e| format!("Not written: {e}")),
                None => Ok(()),
            }
        });
        if let Err(e) = done {
            send(error(&e));
        }
    });
}

// ---------------------------------------------------------------------------------------------
// Windows' own dialogs (called inside `later_run`)

/// A file to open; `name` and `spec` say which: `("Zip files (*.zip)", "*.zip")`.
pub(crate) fn ask_file(hwnd: HWND, title: &str, name: &str, spec: &str) -> Option<PathBuf> {
    ask(hwnd, title, Some((name, spec)), None)
}

/// A folder.
pub(crate) fn ask_folder(hwnd: HWND, title: &str) -> Option<PathBuf> {
    ask(hwnd, title, None, None)
}

/// Where to write a file, `file` its name to begin with; Windows asks before one is replaced.
pub(crate) fn ask_save(hwnd: HWND, title: &str, name: &str, spec: &str, file: &str) -> Option<PathBuf> {
    ask(hwnd, title, Some((name, spec)), Some(file))
}

fn ask(hwnd: HWND, title: &str, filter: Option<(&str, &str)>, save: Option<&str>) -> Option<PathBuf> {
    let title = HSTRING::from(title);
    let filter = filter.map(|(n, s)| (HSTRING::from(n), HSTRING::from(s)));
    let kind = match (&filter, save) {
        (_, Some(_)) => FOS_OVERWRITEPROMPT,
        (Some(_), None) => FOS_FILEMUSTEXIST,
        (None, None) => FOS_PICKFOLDERS,
    };
    // SAFETY: Windows' file dialog, made here, shown modally over this window and read on its thread,
    // with strings that live through the calls.
    unsafe {
        let d: IFileDialog = CoCreateInstance(if save.is_some() { &FileSaveDialog } else { &FileOpenDialog }, None, CLSCTX_INPROC_SERVER).ok()?;
        let options = d.GetOptions().unwrap_or_default() | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR | kind;
        let _ = d.SetOptions(options);
        let _ = d.SetTitle(PCWSTR(title.as_ptr()));
        if let Some((name, spec)) = &filter {
            let _ = d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: PCWSTR(spec.as_ptr()) }]);
        }
        if let Some(file) = save {
            let ending = HSTRING::from(file.rsplit_once('.').map_or("", |(_, e)| e));
            let file = HSTRING::from(file);
            let _ = d.SetFileName(PCWSTR(file.as_ptr()));
            let _ = d.SetDefaultExtension(PCWSTR(ending.as_ptr()));
        }
        d.Show(Some(hwnd)).ok()?;
        let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        Some(PathBuf::from(take_string(p)))
    }
}

// ---------------------------------------------------------------------------------------------
// Ctrl+F12 while the game runs

/// This program's name for the key, to Windows.
const PACK_KEY: i32 = 1;
/// The key is this window's now.
static PACK_KEY_ON: AtomicBool = AtomicBool::new(false);

/// Takes Ctrl+F12 from Windows while a match started here runs, and gives it back after; on the window's
/// thread, whose messages it comes with. When another program has it, the pack is made after the match alone.
fn pack_key(hwnd: HWND, on: bool) {
    if on == PACK_KEY_ON.load(Ordering::Acquire) {
        return;
    }
    // SAFETY: a key of this window's, on its thread.
    let done = unsafe {
        if on {
            RegisterHotKey(Some(hwnd), PACK_KEY, MOD_CONTROL | MOD_NOREPEAT, u32::from(VK_F12.0))
        } else {
            UnregisterHotKey(Some(hwnd), PACK_KEY)
        }
    };
    PACK_KEY_ON.store(on && done.is_ok(), Ordering::Release);
}

/// A message of the window's that is this module's (the key); true when it was.
pub(crate) fn window_message(msg: u32, wparam: usize) -> bool {
    let ours = msg == WM_HOTKEY && wparam == PACK_KEY as usize;
    if ours {
        crate::window::log_pack(true);
    }
    ours
}

// ---------------------------------------------------------------------------------------------
// The log pack, read first

/// The most of each file the page shows.
const PREVIEW_BYTES: usize = 200 << 10;

fn log_preview() {
    static READING: AtomicBool = AtomicBool::new(false);
    if READING.swap(true, Ordering::AcqRel) {
        return;
    }
    thread::spawn(|| {
        let answer = match crate::window::log_preview(PREVIEW_BYTES) {
            Ok(files) => {
                let files = files.iter().map(|(name, bytes, text)| format!(r#"{{"name":{},"bytes":{bytes},"text":{}}}"#, json_str(name), json_str(text)));
                format!(r#"{{"kind":"logPreview","ok":true,"files":[{}],"text":""}}"#, files.collect::<Vec<_>>().join(","))
            }
            Err(e) => format!(r#"{{"kind":"logPreview","ok":false,"files":[],"text":{}}}"#, json_str(&e)),
        };
        READING.store(false, Ordering::Release);
        send(answer);
    });
}

// ---------------------------------------------------------------------------------------------

/// The page's messages that are this module's; true when `name` was one.
pub(crate) fn message(name: &str, data: &[&str]) -> bool {
    let first = data.first().copied().unwrap_or("").trim();
    let shot = args().shot.is_some();
    match name {
        "cancel" => {
            if let Some(j) = lock(&JOBS).iter_mut().find(|j| j.0 == first && j.1) {
                j.2 = true;
            }
        }
        "repair" => repair(first),
        // Who makes the changes the page saves next (a preset's, not the player's own hand).
        "by" => *lock(&BY) = (first == "preset").then(|| ("preset", Instant::now())),
        "history" => send(history_json(&read_history(&fs::read_to_string(history_file()).unwrap_or_default()))),
        "logPreview" => log_preview(),
        "ownPresets" => send(presets()),
        "ownPresetSave" if !shot => presets_after(preset_save(first)),
        "ownPresetDelete" if !shot => presets_after(preset_delete(first)),
        "ownPresetExport" if !shot => preset_export(first.to_owned()),
        "ownPresetImport" if !shot => later_run(|hwnd| {
            let title = if crate::window::it() { "Importa un preset" } else { "Import a preset" };
            if let Some(file) = ask_file(hwnd, title, preset_files().0, preset_files().1) {
                presets_after(preset_import(&file));
            }
        }),
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(log: &str) -> Report {
        crate::report::from_lines(log.lines().map(String::from))
    }

    fn told(log: &str, differs: bool) -> Option<Why> {
        why(&report(log), 754, differs, || false)
    }

    #[test]
    fn a_downloads_steps_are_told_from_the_others() {
        assert!(downloading("Downloading the Agility SDK (33 MB) from NuGet..."));
        assert!(downloading("2/5: some.dll (12.0 MB) from AMD's FidelityFX SDK, v2.4.0..."));
        assert!(downloading("1/1: sdk.zip (67.2 MB) from Apex's own page on GitHub, v0.2.1..."));
        assert!(!downloading("Unpacking it and checking each file..."));
        for no in ["Checking the package against the SHA-512 NuGet publishes...", "Installing it (Windows asks for administrator rights: say yes)...", "Got: 5 files in x", "", "1/x: a from b"] {
            assert!(!downloading(no), "{no}");
        }
    }

    #[test]
    fn json_is_read() {
        let j = Json::read("\u{feff} {\"a\": [1, -2.5, \"x\\\"\\\\\", {}], \"b\":{\"c\":true,\"d\":null}, \"e\":[]} ").unwrap();
        assert_eq!(j.get("a"), Some(&Json::List(vec![Json::Number(1.0), Json::Number(-2.5), Json::Text("x\"\\".into()), Json::Map(Vec::new())])));
        assert_eq!(j.get("b").and_then(|b| b.get("c")), Some(&Json::Word));
        assert_eq!(j.get("e"), Some(&Json::List(Vec::new())));
        for bad in ["", "{", "[1,", "{\"a\"}", "nope", "\"open", &"[".repeat(5000)] {
            assert!(Json::read(bad).is_none(), "{bad:.20}");
        }
    }

    #[test]
    fn an_updates_steps_are_one_percentage() {
        assert_eq!(update_step(r#"{"step":2,"steps":4,"title":"Building","done":50,"total":100}"#), (Some(37), "Building".to_owned()));
        assert_eq!(update_step(r#"{"step":1,"steps":4,"done":0,"total":0}"#), (Some(0), String::new()));
        assert_eq!(update_step("null"), (None, String::new()));
    }

    #[test]
    fn pairs_are_kept_one_a_line() {
        let t = with_pair(&with_pair("", "StableWhen", "12"), "Skipped", "v1\r\nx");
        assert_eq!(t, "StableWhen=12\r\nSkipped=v1  x\r\n");
        assert_eq!(pair(&t, "StableWhen").as_deref(), Some("12"));
        let t = with_pair(&t, "Skipped", "");
        assert_eq!((t.as_str(), pair(&t, "Skipped")), ("StableWhen=12\r\n", None));
    }

    #[test]
    fn choices_are_read_as_the_page_reads_them() {
        let all = choices("textureDETAIL = 1\r\nHdr=perhaps\r\nMore=HLE_X=1\r\nUnknown=2\r\n");
        let of = |k: &str| all.iter().find(|c| c.0 == k).map(|c| c.1.as_str());
        assert_eq!((of("TextureDetail"), of("Hdr"), of("More"), of("Mods"), of("Unknown")), (Some("1"), Some("off"), Some("HLE_X=1"), Some("on"), None));
        assert!(known().iter().any(|(k, v)| k == "WarmPreset" && !v.is_empty()));
        // What a choice takes beside its list, as the page and launcher.ps1 have it.
        let takes = |key: &str, value: &str| known().iter().find(|(k, _)| k == key).and_then(|(_, v)| allowed(key, v, value));
        for (key, value, now) in [
            ("FrameRate", "40", Some("60")), ("FrameRate", "144", Some("144")), ("FrameRate", "90", None), ("Fsr", "Ultra Quality", Some("ultra quality")),
            ("Output", "3440x1440", Some("3440x1440")), ("Output", "1x1", None), ("Exposure", "+0.5", Some("0.5")), ("Exposure", "-0.25", Some("-0.25")),
            ("Exposure", "0.0", Some("0")), ("Exposure", "nan", None), ("Exposure", "1e0", None), ("MouseSens", "1.35", Some("1.35")), ("MouseSens", "2", Some("2.0")),
            ("MouseSens", "11", None), ("StreamBudget", "2300", Some("2300")), ("StreamBudget", "2300.5", None), ("StreamBudget", "auto", Some("auto")),
        ] {
            assert_eq!(takes(key, value).as_deref(), now, "{key}={value}");
        }
        assert_eq!(choices_changed("Mods=on\nExe=a", "Mods=off\nExe=a"), [("Mods".to_owned(), "on".to_owned(), "off".to_owned())]);
        // A file that says nothing of a choice has its default: no change.
        assert!(choices_changed("", "Mods=on\r\nHdr=off\r\n").is_empty());
        // Every choice left out by name is one there is.
        for k in NOT_HELD.iter().chain(&NOT_IN_PRESETS) {
            assert!(known().iter().any(|(n, _)| n == k), "{k}");
        }
    }

    #[test]
    fn a_choice_is_changed_where_it_is() {
        assert_eq!(with_choice("# a\r\nmods=on\r\nHdr=on\r\n", "Mods", "off"), "# a\r\nMods=off\r\nHdr=on\r\n");
        assert_eq!(with_choice("Hdr=on", "Mods", "off"), "Hdr=on\r\nMods=off\r\n");
        assert_eq!(with_choice("", "Mods", "off"), "Mods=off\r\n");
    }

    #[test]
    fn the_games_settings_are_compared_by_name() {
        let a = "[picture]\ntaa = default\nlanguage = it\nmotion_blur = off\n[untested]\ntree_quality = high\n[layer]\npipeline_cache_dir = x\n";
        let b = "[picture]\ntaa = 1\nlanguage = en\n[untested]\ntree_quality = HIGH\nwater_quality = low\n";
        let c = |k: &str, f: &str, t: &str| (k.to_owned(), f.to_owned(), t.to_owned());
        assert_eq!(
            game_changed(a, b),
            [("picture", c("motion_blur", "off", "default")), ("picture", c("taa", "default", "1")), ("untested", c("water_quality", "default", "low"))]
        );
    }

    #[test]
    fn the_history_joins_what_is_one_change() {
        let past = |at, by: &str, key: &str, from: &str, to: &str| Past { at, by: by.into(), change: (key.into(), from.into(), to.into()) };
        let mut list = Vec::new();
        history_add(&mut list, past(100, "page", "More", "", "H"));
        history_add(&mut list, past(101, "page", "Hdr", "off", "on"));
        history_add(&mut list, past(110, "page", "More", "H", "HLE\tX=1"));
        assert_eq!(list, [past(101, "page", "Hdr", "off", "on"), past(110, "page", "More", "", "HLE\tX=1")]);
        // Put back at once: nothing was changed. Later, or by another: a change of its own.
        history_add(&mut list, past(112, "page", "Hdr", "on", "off"));
        history_add(&mut list, past(300, "page", "More", "HLE\tX=1", ""));
        history_add(&mut list, past(301, "repair", "More", "", "a"));
        assert_eq!(list.len(), 3);
        // Kept and read again: a tab in a value is a space.
        let again = read_history(&history_text(&list));
        assert_eq!(again[0], past(110, "page", "More", "", "HLE X=1"));
        assert_eq!(again.len(), 3);
        assert!(read_history("no\nx\ty\n1\tpage\t\ta\tb\n").is_empty());
        assert!(history_json(&again).starts_with(r#"{"kind":"history","items":[{"at":301,"by":"repair","key":"More","from":"","to":"a"},"#));
        for n in 0..1000 {
            history_add(&mut list, past(1000 + n * 100, "page", "Fsr", "a", "b"));
        }
        assert_eq!((list.len(), list[HISTORY_KEPT - 1].at), (HISTORY_KEPT, 100_900));
    }

    #[test]
    fn says_why_the_game_ended() {
        let end = |code: i32| format!("Ended after 00:12:34, the last program's exit code {code}.\n");
        // Well, or not known: nothing.
        assert_eq!(told(&end(0), true), None);
        assert_eq!(told("nothing", true), None);
        // The driver: the settings that held come first, the pack last.
        let w = told(&format!("hle: host GPU failure: x\n{}", end(-2_005_270_523)), true).unwrap();
        assert_eq!(w.title, "The graphics driver stopped the game");
        assert_eq!(w.fix, [STABLE, PACK]);
        let nv = why(&report(&end(-2_005_270_523)), 1, false, || true).unwrap();
        assert!(nv.text.contains("shader memory") && nv.fix == [PACK]);
        assert_eq!(told(&format!("hle: unhandled exception 0xc0000005 at amdxx64.dll+0x12 (read)\n{}", end(-1_073_741_819)), false).unwrap().title, w.title);
        // A place that is known, in plain words, whether or not the log says it.
        let w = told(&format!("hle: unhandled exception 0xc0000005 at hle-image-b99f876b74d4a77f.dll+0x23cf683 (write 0x0)\n{}", end(-1_073_741_819)), false).unwrap();
        assert!(w.title == "The game stood still for 30 seconds" && w.fix.is_empty());
        // Another build of the game has other code there: the engine's own words, or none.
        let w = told(&format!("hle: unhandled exception 0xc0000005 at hle-image-00.dll+0x23cf683 (x)\n  known cause: the disk is full\n  what helps: make room\n{}", end(-1)), false).unwrap();
        assert_eq!(w.text, "The disk is full. Make room.");
        // A mod by its name; closed from outside; no ray tracing; refused.
        let w = told(&format!("Mod Trainer loaded (C:\\x).\nhle: unhandled exception 0xc0000005 at trainer.asi+0x1 (x)\n{}", end(-1_073_741_819)), true).unwrap();
        assert!(w.title == "The mod Trainer stopped the game" && w.fix == [NO_MODS, STABLE, PACK]);
        assert_eq!(told(&end(-1), false).unwrap().text, "After 12 min 34 s, by Windows or by another program, such as Task Manager.");
        assert_eq!(told(&end(78), false).unwrap().title, "This card has no ray tracing");
        assert_eq!(told("Your copy: it is not there. Nothing started.\n", false).unwrap().text, "Your copy: it is not there. Nothing started.");
        assert_eq!(told(&format!("Error: no game folder\n{}", end(1)), false).unwrap().text, "No game folder.");
        let w = told(&format!("hle: unhandled exception 0xc0000005 at ntdll.dll+0x1 (x)\n{}", end(-1_073_741_819)), false).unwrap();
        assert_eq!((w.title.as_str(), w.text.as_str()), ("The game closed by itself", "After 12 min 34 s, in ntdll.dll."));
        assert_eq!(w.json(), r#"{"title":"The game closed by itself","text":"After 12 min 34 s, in ntdll.dll.","fix":[{"label":"Make the log pack","do":"logPack"}]}"#);
        assert_eq!(span(3_900), "1 h 5 min");
    }

    /// Every address of the guide's table is known here, and in no two places.
    #[test]
    fn knows_the_places_the_guide_lists() {
        let guide = include_str!("../../docs/troubleshooting-and-crashes.md");
        let mut seen = Vec::new();
        for a in KNOWN_PLACES.iter().flat_map(|(a, ..)| a.iter()) {
            assert!(!seen.contains(a), "{a:#x}");
            seen.push(*a);
        }
        let rows = guide.lines().filter(|l| l.starts_with("| `0x")).filter_map(|l| l.split('|').nth(1));
        let listed: Vec<usize> = rows.flat_map(|c| c.split('`')).filter_map(|p| usize::from_str_radix(p.strip_prefix("0x")?, 16).ok()).collect();
        assert!(listed.len() >= 9, "{listed:x?}");
        // The first table of the guide has the exit codes too: no address of the game's is that high.
        for a in listed.into_iter().filter(|a| *a < 0x1000_0000) {
            assert!(seen.contains(&a), "{a:#x}");
        }
    }

    #[test]
    fn a_presets_name_is_safe_as_a_files() {
        for ok in ["Mine", "Evening", "60 fps (1440p)", "città", "v1.2", "company"] {
            assert_eq!(preset_name(ok).as_deref(), Some(ok));
        }
        for bad in ["", "  ", "..", "../x", "a\\b", "C:x", "nul", "COM1", "aux.x", ".x", "x.", "a\nb", "a<b", &"x".repeat(41)] {
            assert_eq!(preset_name(bad), None, "{bad}");
        }
        assert_eq!(preset_name(" Mine ").as_deref(), Some("Mine"));
    }

    #[test]
    fn a_preset_takes_only_what_it_may() {
        let text = "# Citrone preset: x\r\nMods=OFF\r\nHdr=perhaps\r\nExe=C:\\evil.exe\r\nMore=HLE_DATA_DIR=C:\\x\r\nDataDir=C:\\y\r\nNotify=off\r\nPATH=x\r\nLabEngine=HLE_NOT_THERE=1;PATH=C:\\z\r\n";
        assert_eq!(preset_choices(text), [("Mods", "off".to_owned()), ("LabEngine", String::new())]);
        let (key, values) = crate::lab::engine_tests().into_iter().find(|(_, v)| !v.is_empty()).unwrap();
        let pair = format!("{key}={}", values[0]);
        assert_eq!(preset_choices(&format!("LabEngine=PATH=x;{pair}\r\n")), [("LabEngine", pair)]);
        // The game's own settings, in their sections: the rows' alone, each with a value it takes.
        let game = "Mods=off\r\n[picture]\r\ntaa=1\r\nmotion_blur=perhaps\r\nupscaler=x\r\n[untested]\r\nnot_there=default\r\n[layer]\r\npipeline_cache_dir=C:\\x\r\nHdr=on\r\n";
        assert_eq!(preset_choices(game), [("Mods", "off".to_owned())]);
        let rows = preset_game(game, false);
        assert_eq!(rows, [("picture", "taa".to_owned(), "1".to_owned())]);
        let text = preset_text("x", &preset_choices(game), &rows);
        assert_eq!(text, "# Citrone preset: x\r\nMods=off\r\n[picture]\r\ntaa=1\r\n");
        assert_eq!((preset_choices(&text).len(), preset_game(&text, false)), (1, rows));
        // Kept from what is set now: every row, the untouched ones as the game has them.
        assert_eq!(preset_game("", true).len(), crate::lab::PICTURE.len() + crate::lab::settings().len());
    }
}
