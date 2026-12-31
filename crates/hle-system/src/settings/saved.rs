//! How long ago the title last wrote one of its save slots, said beside the question of Quit and of
//! Restart: what was done since is what would be lost. Read from the saves' own files when the
//! question is asked; the title is not asked for anything.

use std::path::Path;
use std::time::{Duration, SystemTime};

use hle_core::i18n::{format, text};

use super::notes;
use crate::modules::xuser;

/// The name the title gives its save slots, before their number. (It keeps the player's profile and
/// the settings as saves too, and writes them at other times.)
const SLOT: &str = "SARC";
/// The file in each version of a save (`crate::modules::xgamesave`), written last.
const MANIFEST: &str = "manifest";

/// `note`, with the age of the last save after it if it is one of the two questions and there is one.
pub(super) fn beside(note: &str) -> String {
    if !notes::asks_again(note) {
        return note.to_owned();
    }
    let saves = crate::runtime::title().saves();
    // (No data folder: no title was loaded.)
    if saves.parent().is_none_or(|p| p.as_os_str().is_empty()) {
        return note.to_owned();
    }
    match last(&saves.join(format!("{:016X}", xuser::XUID))) {
        Some(at) => {
            let (key, n) = age(SystemTime::now().duration_since(at).unwrap_or_default());
            format!("{note} {}", if n == 0 { text(key).to_owned() } else { format(key, &[&n]) })
        }
        None => note.to_owned(),
    }
}

/// The message key of an age, and the number in it (0: none).
fn age(over: Duration) -> (&'static str, u64) {
    match over.as_secs() / 60 {
        0 => ("saved.now", 0),
        minutes @ 1..=119 => ("saved.minutes", minutes),
        minutes @ 120..=2879 => ("saved.hours", minutes / 60),
        minutes => ("saved.days", minutes / 1440),
    }
}

/// When the newest version of any slot under the user's saves was written.
fn last(user: &Path) -> Option<SystemTime> {
    let inside = |dir: &Path| std::fs::read_dir(dir).into_iter().flatten().flatten();
    let name = |entry: &std::fs::DirEntry| entry.file_name().to_string_lossy().into_owned();
    inside(user)
        .flat_map(|config| inside(&config.path()))
        .filter(|container| name(container).starts_with(SLOT))
        .flat_map(|container| inside(&container.path()))
        // (One still being written has a dot in its name.)
        .filter(|version| !name(version).contains('.'))
        .filter_map(|version| std::fs::metadata(version.path().join(MANIFEST)).ok()?.modified().ok())
        .max()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_age_is_said_in_the_unit_that_fits() {
        let age = |minutes: u64| age(Duration::from_secs(minutes * 60 + 59));
        assert_eq!(age(0), ("saved.now", 0));
        assert_eq!(age(1), ("saved.minutes", 1));
        assert_eq!(age(119), ("saved.minutes", 119));
        assert_eq!(age(120), ("saved.hours", 2));
        assert_eq!(age(2879), ("saved.hours", 47));
        assert_eq!(age(2880), ("saved.days", 2));
    }

    #[test]
    fn the_newest_slot_counts_and_nothing_else() {
        let user = std::env::temp_dir().join(format!("hle-last-save-{}", std::process::id()));
        let start = SystemTime::now() - Duration::from_secs(100_000);
        let write = |container: &str, version: &str, at: u64| {
            let dir = user.join("config").join(container).join(version);
            std::fs::create_dir_all(&dir).expect("a scratch folder");
            let file = std::fs::File::create(dir.join(MANIFEST)).expect("a manifest");
            file.set_modified(start + Duration::from_secs(at)).expect("its time");
        };
        write("SettingsProfileSettings~1", "v3", 900);
        assert_eq!(last(&user), None);
        write("SARC0000~2", "v7", 200);
        write("SARC0015~3", "v1", 500);
        write("SARC0015~3", "v2", 600);
        write("SARC0015~3", "v3.new", 950);
        let found = last(&user).map(|at| at.duration_since(start).unwrap_or_default().as_secs());
        let _ = std::fs::remove_dir_all(&user);
        assert_eq!(found, Some(600));
    }
}
