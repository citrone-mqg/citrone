//! What the player changed in the game (the F10 menu, Alt+Enter), handed to the page, which takes it for
//! the launcher's own choices (`ui/taken.js`): the last change counts, wherever it was made.
//!
//! The engine writes each change beside the choices file (`HLE_MENU_CHANGES`, `launcher.ps1` Add-RunOnly); the
//! file goes once the page has it. What the game's own files hold and no start passed (set there before the
//! launcher took changes, or in a start by hand) is said too, once: what was seen is kept (`MenuSeen`).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::json_str;
use crate::window::{controls_files, game_runs, game_settings_file, lock, paths, send};

/// The options a start passes only away from their default (`launcher.ps1`, `$menuPassed`), by the file of the
/// game's that keeps them: settings.ini, menu_style.ini, controls.ini.
const PICTURE: [&str; 5] = ["language", "resolution", "skip_empty_lists", "upscaler", "upscaler_mode"];
const MENU: [&str; 9] =
    ["console", "controls", "ds_haptics", "ds_triggers", "fsr_version", "perf_overlay", "prompts", "stream_budget", "stretch"];
const CONTROLS: [&str; 2] = ["invert_y", "sensitivity"];

/// The file the engine writes the changes of a run started with the choices file `settings` to.
fn changes_file(settings: &Path) -> PathBuf {
    let mut name = settings.as_os_str().to_owned();
    name.push(".changes");
    name.into()
}

/// Those of the options that the three files have at a value of their own.
fn away(settings: &str, menu: &str, controls: &str) -> BTreeMap<String, String> {
    let picture = crate::lab::values_in(settings, crate::lab::PICTURE_SECTION);
    let mut out: BTreeMap<String, String> = picture.into_iter().filter(|(k, _)| PICTURE.contains(&k.as_str())).collect();
    for (text, keys) in [(menu, &MENU[..]), (controls, &CONTROLS[..])] {
        let own = |v: String| v.split([';', '#']).next().unwrap_or("").trim().to_owned();
        out.extend(crate::sysinfo::key_values(text).into_iter().filter(|(k, _)| keys.contains(&k.as_str())).map(|(k, v)| (k, own(v))));
    }
    out.retain(|_, v| !v.is_empty() && v != "default");
    out
}

fn away_now() -> BTreeMap<String, String> {
    let text = |p: &Path| fs::read(p).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let file = game_settings_file().ok();
    let settings = file.as_deref().map(text).unwrap_or_default();
    let menu = file.map(|f| text(&f.with_file_name("menu_style.ini"))).unwrap_or_default();
    // (The first of them that is there, as the engine reads them.)
    let controls = controls_files().iter().find(|p| p.is_file()).map(|p| text(p)).unwrap_or_default();
    away(&settings, &menu, &controls)
}

/// One line for all of them, as it is kept (`MenuSeen`).
fn line(all: &BTreeMap<String, String>) -> String {
    all.iter().map(|(k, v)| format!("{k}:{v}")).collect::<Vec<_>>().join(";")
}

/// Those of `all` that the line kept has not.
fn unseen(all: &BTreeMap<String, String>, seen: &str) -> Vec<(String, String)> {
    let seen: Vec<&str> = seen.split(';').collect();
    all.iter().filter(|(k, v)| !seen.contains(&format!("{k}:{v}").as_str())).map(|(k, v)| (k.clone(), v.clone())).collect()
}

/// The page asks for them (at its opening, and when a game closes), or has taken them. Whether it was this.
pub(crate) fn message(what: &str, rest: &str) -> bool {
    match what {
        "menuGet" => {
            // While a game runs the engine still reads its file (a restart from its menu).
            if game_runs() {
                return true;
            }
            let changes = fs::read_to_string(changes_file(&paths().settings)).unwrap_or_default();
            let all = away_now();
            let seen = crate::care::kept("MenuSeen").unwrap_or_default();
            let found: Vec<String> = unseen(&all, &seen).iter().map(|(k, v)| format!("[{},{}]", json_str(k), json_str(v))).collect();
            send(format!(
                r#"{{"kind":"menu","changes":{},"found":[{}],"unseen":{}}}"#,
                json_str(&changes),
                found.join(","),
                line(&all) != seen
            ));
        }
        "menuTaken" => {
            if let Some(record) = lock(&OWED).taken(rest) {
                gone(&record);
            }
        }
        _ => return false,
    }
    true
}

/// What the page has taken stands in its choices: the engine's record of it goes only once they are written.
static OWED: Mutex<Owed> = Mutex::new(Owed { unwritten: false, record: None });

struct Owed {
    /// The choices the page gave last could not be written.
    unwritten: bool,
    /// The record it took meanwhile.
    record: Option<String>,
}

impl Owed {
    /// The page took this record; the one that can go now.
    fn taken(&mut self, record: &str) -> Option<String> {
        self.record = Some(record.to_owned());
        if self.unwritten { None } else { self.record.take() }
    }

    /// The page's choices were written, or could not be; the record that can go now.
    fn written(&mut self, ok: bool) -> Option<String> {
        self.unwritten = !ok;
        if ok { self.record.take() } else { None }
    }
}

/// The page's choices were written, or could not be.
pub(crate) fn choices_written(ok: bool) {
    let record = lock(&OWED).written(ok);
    if let Some(record) = record {
        gone(&record);
    }
}

/// The engine's record goes, if it still is the one the page was given (a change made since stays for the next
/// time), and what the game's own files have counts as seen.
fn gone(record: &str) {
    let file = changes_file(&paths().settings);
    let plain = |t: &str| t.replace('\r', "").trim_end().to_owned();
    if fs::read_to_string(&file).is_ok_and(|t| plain(&t) == plain(record)) {
        let _ = fs::remove_file(&file);
    }
    crate::care::keep("MenuSeen", &line(&away_now()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_record_of_a_change_goes_only_once_the_choices_are_written() {
        let mut owed = Owed { unwritten: false, record: None };
        assert_eq!(owed.written(true), None);
        assert_eq!(owed.taken("a"), Some("a".to_owned()));
        // A full disk: it stays, and goes with the next save that works.
        assert_eq!(owed.written(false), None);
        assert_eq!(owed.taken("b"), None);
        assert_eq!(owed.written(false), None);
        assert_eq!(owed.written(true), Some("b".to_owned()));
        assert_eq!(owed.written(true), None);
        assert_eq!(owed.taken(""), Some(String::new()));
    }

    #[test]
    fn only_values_of_their_own_are_found_and_each_once() {
        let settings = "; a word\r\n[picture]\r\nupscaler = fsr\r\nupscaler_mode = quality ; why\r\nresolution = default\r\nframe_rate = 60\r\n[untested]\r\nlanguage = it\r\n";
        let all = away(settings, "style = classic\nstretch=1\ncontrols =\nperf_overlay = mini\n", "[mouse]\nsensitivity = 1.35 ; mine\ninvert_y=0\n");
        let said: Vec<(&str, &str)> = all.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        // (frame_rate is passed at every start: what the file says of it never counted.)
        assert_eq!(said, [("invert_y", "0"), ("perf_overlay", "mini"), ("sensitivity", "1.35"), ("stretch", "1"), ("upscaler", "fsr"), ("upscaler_mode", "quality")]);
        assert_eq!(unseen(&all, "").len(), 6);
        assert!(unseen(&all, &line(&all)).is_empty());
        let mut later = all.clone();
        later.insert("stretch".to_owned(), "0".to_owned());
        assert_eq!(unseen(&later, &line(&all)), [("stretch".to_owned(), "0".to_owned())]);
    }

    #[test]
    fn the_options_looked_for_are_the_ones_a_start_names_as_default() {
        let script = include_str!("../../scripts/launcher.ps1").replace("\r\n", "\n");
        let table = script.split_once("$menuPassed = [ordered]@{").and_then(|(_, t)| t.split_once("\n}")).expect("the table").0;
        let mut there: Vec<&str> = table.split([';', '\n']).filter_map(|p| p.split_once(" = @(")).map(|(k, _)| k.trim()).collect();
        let mut here: Vec<&str> = PICTURE.iter().chain(&MENU).chain(&CONTROLS).copied().collect();
        there.sort_unstable();
        here.sort_unstable();
        assert_eq!(there, here);
    }

    #[test]
    fn the_changes_are_beside_the_choices_file() {
        assert_eq!(changes_file(Path::new(r"C:\a [b]\launcher.ini")), Path::new(r"C:\a [b]\launcher.ini.changes"));
    }
}
