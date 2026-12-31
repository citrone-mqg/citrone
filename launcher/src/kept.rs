//! What the page keeps for itself from one opening to the next: the locks, the sections closed, what was put
//! away or already seen, what was changed in the game.
//!
//! The page is a text given to WebView2 (`NavigateToString`): it has no address of its own, and the browser's
//! storage (`localStorage`) is refused to it. So the launcher keeps these, in `launcher-page.json` beside its
//! other files: they are in the page when it opens ([`for_page`]), and it says each change ([`keep`]; `store` in
//! `ui/index.html`).

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use crate::care::Json;
use crate::json_str;
use crate::window::{args, local_dir, lock, write_whole};

/// The most one of them may hold, and how many there may be: all of them go into the page at each opening.
const LONGEST: usize = 32 << 10;
const MOST: usize = 64;

type All = BTreeMap<String, String>;

fn file() -> PathBuf {
    local_dir().join("hle").join("launcher-page.json")
}

/// A name the page gives them: `hle-locks`.
fn named(name: &str) -> bool {
    name.len() <= 40 && name.starts_with("hle-") && name.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-'))
}

/// Those a file has; none for a file that is not one of these.
fn read(text: &str) -> All {
    let Some(Json::Map(all)) = Json::read(text) else { return All::new() };
    let one = |(name, value): (String, Json)| match value {
        Json::Text(v) if named(&name) && v.len() <= LONGEST => Some((name, v)),
        _ => None,
    };
    all.into_iter().filter_map(one).take(MOST).collect()
}

/// As the file and the page's script have them: JSON with no `<` in it, which could close the script.
fn written(all: &All) -> String {
    let each: Vec<String> = all.iter().map(|(name, v)| format!("{}:{}", json_str(name), json_str(v).replace('<', "\\u003c"))).collect();
    format!("{{{}}}", each.join(",\r\n"))
}

/// One of them as the page says it: its name, and on the next lines its value (none, or one too long: it goes).
/// Whether anything changed.
fn change(all: &mut All, said: &str) -> bool {
    let (name, value) = said.split_once('\n').unwrap_or((said, ""));
    if value.is_empty() || value.len() > LONGEST {
        return all.remove(name).is_some();
    }
    if !named(name) || (all.len() >= MOST && !all.contains_key(name)) {
        return false;
    }
    all.insert(name.to_owned(), value.to_owned()).as_deref() != Some(value)
}

fn now() -> All {
    read(&fs::read_to_string(file()).unwrap_or_default())
}

/// What the page opens with.
pub(crate) fn for_page() -> String {
    written(&now())
}

/// The page changed one of them. Written at once: the window can close right after. Not for a photograph (`-Shot`).
pub(crate) fn keep(said: &str) {
    static WRITING: Mutex<()> = Mutex::new(());
    if args().shot.is_some() {
        return;
    }
    let _one = lock(&WRITING);
    let mut all = now();
    if change(&mut all, said) {
        let _ = write_whole(&file(), &written(&all));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_page_keeps_comes_back_as_it_was() {
        let mut all = All::new();
        assert!(change(&mut all, "hle-locks\n[\"Fsr\",\"pic:crowd_density\"]"));
        assert!(!change(&mut all, "hle-locks\n[\"Fsr\",\"pic:crowd_density\"]"), "the same again: nothing to write");
        assert!(change(&mut all, "hle-crash-seen\nC:\\hle\\logs\\run 1.log"));
        assert!(change(&mut all, "hle-news-seen\n2026-12-31 è </script><script>alert(1)</script>\nmore"));
        let text = written(&all);
        assert!(!text.contains('<'), "nothing in it may close the page's script: {text}");
        assert_eq!(read(&text), all);
        assert_eq!(all["hle-news-seen"], "2026-12-31 è </script><script>alert(1)</script>\nmore");
        // An empty value takes it away, as a missing one does.
        assert!(change(&mut all, "hle-locks\n") && change(&mut all, "hle-crash-seen"));
        assert_eq!(all.keys().collect::<Vec<_>>(), ["hle-news-seen"]);
        assert!(!change(&mut all, "hle-locks"));
        assert_eq!(written(&All::new()), "{}");
    }

    #[test]
    fn only_what_the_page_names_is_taken_and_not_without_end() {
        for text in ["", "[]", "not json", "{\"hle-a\":1,\"other\":\"x\",\"hle-B\":\"x\"}"] {
            assert_eq!(read(text), All::new(), "{text}");
        }
        let mut all = All::new();
        assert!(!change(&mut all, "../launcher.ini\nx") && !change(&mut all, "hle-A b\nx"));
        for n in 0..MOST {
            assert!(change(&mut all, &format!("hle-{n}\nx")));
        }
        assert!(!change(&mut all, "hle-one-more\nx") && change(&mut all, "hle-1\ny"));
        // One that has grown too long goes: the old value would say something no longer so.
        assert!(change(&mut all, &format!("hle-1\n{}", "x".repeat(LONGEST + 1))));
        assert!(!all.contains_key("hle-1"));
    }
}
