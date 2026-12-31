//! What the player changed in the game (the F10 menu, Alt+Enter), for the launcher that started it.
//!
//! The launcher passes its choices as variables, and a variable goes over the menu's own files. A
//! change made in the game is newer than the variable, so it has to go over it at the next start,
//! and the launcher has to show it: the last change counts, wherever it was made.
//!
//! `HLE_MENU_CHANGES=<file>`, passed by a launcher that takes changes back, names the file they go
//! to: one line an option, its key, the variable or command line option of it, its value as the menu's
//! files have it, and when it was changed (milliseconds since 1970: the launcher may have been used
//! meanwhile too), with tabs between. The launcher makes them its own choices and removes the file. Until it has, a start leaves out what the launcher passes for them ([`at_start`]) and the
//! menu's files decide, so a launcher that was closed or ended loses nothing.
//!
//! `HLE_MENU_DEFAULTS=<key>,<key>...`: the options the launcher has at their default. The menu's
//! files are given the default for them, or a value of an earlier time would stand in its place.
//!
//! Without the first of the two (a start by hand) a variable fixes its option as it always did.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use super::{SETTINGS, State, extra, menu};
use crate::modules::gameinput::mouse;

/// The variable that names the file.
pub const FILE: &str = "HLE_MENU_CHANGES";
/// The variable with the options at their default.
pub const DEFAULTS: &str = "HLE_MENU_DEFAULTS";

const HEADER: &str = "# Changed in the game: the launcher takes these as its choices and removes this file.\n";

/// The file of this run, if the launcher takes changes back.
fn file() -> Option<&'static Path> {
    static FILE_OF_RUN: OnceLock<Option<PathBuf>> = OnceLock::new();
    FILE_OF_RUN.get_or_init(|| std::env::var_os(FILE).filter(|v| !v.is_empty()).map(PathBuf::from)).as_deref()
}

/// Whether what is changed in the game goes back to the launcher, so that no variable of the
/// launcher's fixes a row (`HLE_ENV_LOCKS=1` still does).
pub(super) fn taken() -> bool {
    file().is_some() && !super::env_locks()
}

/// One change of the file: the option's key, its variable (or command line option), its value and when.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Change {
    key: String,
    var: String,
    value: String,
    at: u128,
}

fn parse(text: &str) -> Vec<Change> {
    let mut list: Vec<Change> = Vec::new();
    for line in text.lines().filter(|l| !l.starts_with('#')) {
        let mut parts = line.splitn(4, '\t').map(str::trim);
        if let (Some(key), Some(var), Some(value)) = (parts.next(), parts.next(), parts.next())
            && !key.is_empty()
        {
            let at = parts.next().and_then(|t| t.parse().ok()).unwrap_or(0);
            put(&mut list, Change { key: key.to_owned(), var: var.to_owned(), value: value.to_owned(), at });
        }
    }
    list
}

/// `new` in the list, in the place of what was there for its option.
fn put(list: &mut Vec<Change>, new: Change) {
    match list.iter_mut().find(|c| c.key == new.key) {
        Some(c) => *c = new,
        None => list.push(new),
    }
}

fn read(path: &Path) -> Vec<Change> {
    std::fs::read_to_string(path).map(|t| parse(&t)).unwrap_or_default()
}

fn write(path: &Path, list: &[Change]) -> std::io::Result<()> {
    let lines: String = list.iter().map(|c| format!("{}\t{}\t{}\t{}\n", c.key, c.var, c.value, c.at)).collect();
    super::save(path, &format!("{HEADER}{lines}"))
}

/// The variable (or command line option) of an option of the menu; none for one the launcher
/// cannot pass, whose value is in the menu's files alone.
fn var_of(key: &str) -> Option<&'static str> {
    match key {
        "console" => return Some("--console"),
        "keyboard_driving" => return Some("HLE_KEYBOARD_DRIVING"),
        _ => {}
    }
    SETTINGS.iter().find(|s| s.key == key).map(|s| s.env).unwrap_or_else(|| extra::start(key).and_then(|i| extra::STARTS[i].first))
}

/// The option `key` was given `value` in the game and keeps it (`default`, or empty: its default).
pub(super) fn note(key: &str, value: &str) {
    let (Some(path), Some(var)) = (file(), var_of(key)) else { return };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    note_in(path, key, var, value, now);
}

fn note_in(path: &Path, key: &str, var: &str, value: &str, at: u128) {
    let mut list = read(path);
    let value = if value.is_empty() { "default" } else { value };
    put(&mut list, Change { key: key.to_owned(), var: var.to_owned(), value: value.to_owned(), at });
    if let Err(e) = write(path, &list) {
        println!("settings       menu: {key} not told to the launcher ({}: {e})", path.display());
    }
}

/// What a start takes from the two variables: the keys whose variable is left out, as the file has a
/// newer value for them, and those that go back to their default.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Start {
    pub newer: Vec<String>,
    pub defaults: Vec<String>,
}

impl Start {
    pub fn newer(&self, key: &str) -> bool {
        self.newer.iter().any(|k| k == key)
    }

    pub fn default(&self, key: &str) -> bool {
        self.defaults.iter().any(|k| k == key)
    }
}

static START: OnceLock<Start> = OnceLock::new();

/// What [`at_start`] found (nothing before it, and in a start by hand).
pub fn start() -> &'static Start {
    static NONE: Start = Start { newer: Vec::new(), defaults: Vec::new() };
    START.get().unwrap_or(&NONE)
}

/// Every variable by which `key` can be given.
fn vars_of(key: &str) -> Vec<&'static str> {
    let own = var_of(key).filter(|v| v.starts_with("HLE_"));
    // The output's size has two more, which go first (`super::env`).
    let more: &[&str] = if key == "resolution" { &["HLE_NATIVE_OUTPUT", "HLE_NATIVE_SIZE"] } else { &[] };
    own.into_iter().chain(more.iter().copied()).collect()
}

fn start_from(changes: &[Change], defaults: &str) -> Start {
    let newer: Vec<String> = changes.iter().map(|c| c.key.clone()).collect();
    let defaults = defaults
        .split(',')
        .map(str::trim)
        .filter(|k| !k.is_empty() && !newer.iter().any(|n| n == k))
        .map(str::to_owned)
        .collect();
    Start { newer, defaults }
}

/// The first thing of a run, before any variable of an option is read: the launcher's variables that
/// a change made in the game is newer than are taken out of the environment.
pub fn at_start() -> &'static Start {
    let Some(path) = file().filter(|_| taken()) else { return start() };
    let start = start_from(&read(path), &std::env::var(DEFAULTS).unwrap_or_default());
    for var in start.newer.iter().flat_map(|k| vars_of(k)) {
        // SAFETY: at the start, before any thread of ours reads the environment.
        unsafe { std::env::remove_var(var) };
    }
    if !start.newer.is_empty() {
        println!(
            "settings       changed in the game and not taken by the launcher yet, so they go over its choices: {}",
            start.newer.join(", ")
        );
    }
    START.get_or_init(|| start)
}

/// The options of the settings file that are at their default in the launcher ([`DEFAULTS`]) are at
/// it in the file too: the keys of those that were not. ([`give_defaults`] writes the file.)
pub(super) fn defaults_of(opts: &mut [super::Opt], file: &mut super::file::File) -> Vec<&'static str> {
    let mut back = Vec::new();
    for o in opts.iter_mut().filter(|o| o.env.is_none() && start().default(o.def.key)) {
        if o.wanted.take().is_some() {
            file.set(o.def.key, "default", o.def.page);
            back.push(o.def.key);
        }
    }
    back
}

/// As [`defaults_of`], of what is kept elsewhere; `back` is what that found.
pub(super) fn give_defaults(s: &mut State, mut back: Vec<&'static str>) {
    let saved = if back.is_empty() { Ok(()) } else { super::save(&s.path, &s.file.text()) };
    for key in &start().defaults {
        if let Some(i) = extra::start(key) {
            if extra::back_to_default(s, i) {
                back.push(extra::STARTS[i].key);
            }
        } else if key == "keyboard_driving" {
            if mouse::back_to_default(key) {
                back.push("keyboard_driving");
            }
        } else if key == "console" && menu::value(s, key).is_some() {
            menu::set_value(s, key, None);
            back.push("console");
        }
    }
    if !back.is_empty() {
        println!(
            "settings       at their default in the launcher, so in the menu's files too: {}{}",
            back.join(", "),
            saved.err().map_or(String::new(), |e| format!(" (not written: {e})"))
        );
    }
}

/// The environment and the command line of a restart from the menu: what the launcher passed for an
/// option changed since is left out, and the option is no longer among the defaults.
pub(super) fn for_restart(cmd: &mut std::process::Command, args: Vec<std::ffi::OsString>) {
    let Some(path) = file() else {
        cmd.args(args);
        return;
    };
    let start = start_from(&read(path), &std::env::var(DEFAULTS).unwrap_or_default());
    for var in start.newer.iter().flat_map(|k| vars_of(k)) {
        cmd.env_remove(var);
    }
    cmd.env(DEFAULTS, start.defaults.join(","));
    let out: Vec<&str> = start.newer.iter().filter_map(|k| var_of(k)).filter(|v| v.starts_with("--")).collect();
    cmd.args(without(args, &out));
}

/// `args` without the options `out` and their values (`--console series-x`, `--console=series-x`).
/// What comes after a lone `--` is the title's.
fn without(args: Vec<std::ffi::OsString>, out: &[&str]) -> Vec<std::ffi::OsString> {
    let mut kept = Vec::new();
    let mut args = args.into_iter();
    while let Some(a) = args.next() {
        let text = a.to_string_lossy();
        if text == "--" {
            kept.push(a);
            break;
        }
        if out.contains(&text.as_ref()) {
            args.next();
        } else if !out.iter().any(|o| text.strip_prefix(o).is_some_and(|rest| rest.starts_with('='))) {
            kept.push(a);
        }
    }
    kept.extend(args);
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(key: &str, var: &str, value: &str) -> Change {
        changed_at(key, var, value, 0)
    }

    fn changed_at(key: &str, var: &str, value: &str, at: u128) -> Change {
        Change { key: key.to_owned(), var: var.to_owned(), value: value.to_owned(), at }
    }

    #[test]
    fn the_file_has_the_last_value_of_each_option_with_its_variable() {
        let dir = std::env::temp_dir().join(format!("hle-changes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("menu-changes.txt");
        let _ = std::fs::remove_file(&path);
        note_in(&path, "frame_rate", "HLE_FRAME_RATE", "240", 1);
        note_in(&path, "display_mode", "HLE_DISPLAY_MODE", "borderless", 2);
        note_in(&path, "frame_rate", "HLE_FRAME_RATE", "120", 3);
        note_in(&path, "stream_budget", "--stream-budget", "", 1_798_736_400_123);
        let list = read(&path);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            list,
            [
                changed_at("frame_rate", "HLE_FRAME_RATE", "120", 3),
                changed_at("display_mode", "HLE_DISPLAY_MODE", "borderless", 2),
                changed_at("stream_budget", "--stream-budget", "default", 1_798_736_400_123),
            ]
        );
    }

    /// Each option the launcher can pass names what it is passed as; the others are in the menu's
    /// files alone and nothing is told of them.
    #[test]
    fn every_option_with_a_variable_is_told_and_no_other() {
        assert_eq!(var_of("frame_rate"), Some("HLE_FRAME_RATE"));
        assert_eq!(var_of("display_mode"), Some("HLE_DISPLAY_MODE"));
        assert_eq!(var_of("console"), Some("--console"));
        assert_eq!(var_of("card_budget"), Some("--card-budget"));
        assert_eq!(var_of("keyboard_driving"), Some("HLE_KEYBOARD_DRIVING"));
        assert_eq!(var_of("stick_left"), None);
        assert_eq!(var_of("no_such_option"), None);
        for s in SETTINGS {
            assert_eq!(var_of(s.key), s.env, "{}", s.key);
        }
        assert_eq!(vars_of("resolution").len(), 3);
        assert!(vars_of("console").is_empty());
    }

    /// An option changed in the game is not at the launcher's default any more.
    #[test]
    fn a_change_goes_over_the_launcher_s_default() {
        let start = start_from(&[change("stretch", "HLE_STRETCH", "1")], "controls, stretch,,language");
        assert_eq!(start.newer, ["stretch"]);
        assert_eq!(start.defaults, ["controls", "language"]);
        assert!(start.newer("stretch") && !start.default("stretch") && start.default("language"));
    }

    #[test]
    fn a_restart_leaves_out_the_command_line_options_changed_since() {
        let args = |list: &[&str]| list.iter().map(std::ffi::OsString::from).collect::<Vec<_>>();
        let all = args(&["run", "C:/a game/x.exe", "--console", "series-x", "--stream-budget=3000", "--execute", "--", "--console", "1"]);
        assert_eq!(without(all.clone(), &[]), all);
        assert_eq!(
            without(all.clone(), &["--console"]),
            args(&["run", "C:/a game/x.exe", "--stream-budget=3000", "--execute", "--", "--console", "1"])
        );
        assert_eq!(
            without(all, &["--stream-budget"]),
            args(&["run", "C:/a game/x.exe", "--console", "series-x", "--execute", "--", "--console", "1"])
        );
    }

    #[test]
    fn a_line_that_is_none_is_left_out() {
        assert_eq!(parse("# told\nframe_rate\tHLE_FRAME_RATE\t120\r\n\n\tx\ty\nhalf\tHLE_X\n"), [change("frame_rate", "HLE_FRAME_RATE", "120")]);
    }
}
