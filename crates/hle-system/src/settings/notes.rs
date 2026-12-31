//! The menu's short notes, one at a time at its foot. A note is not covered by the next: it shows
//! at least long enough to be read, an important one longer, and the others wait their turn. The
//! questions of a second press (quit, restart) are not here: they stand until the next press
//! (`Menu::note`).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use hle_core::i18n::text;

use super::State;

/// What of `Menu::note` is a question, and stays there.
const QUESTIONS: [&str; 2] = ["look.quit.again", "look.restart.again"];
/// Those of it that say something went wrong.
const IMPORTANT: [&str; 1] = ["look.restart.failed"];

/// The notes kept at most, the one that shows among them.
const MOST: usize = 4;

struct Note {
    text: String,
    important: bool,
}

impl Note {
    /// How long it shows; less where `another` waits.
    fn lasts(&self, another: bool) -> Duration {
        Duration::from_millis(match (self.important, another) {
            (false, true) => 1500,
            (false, false) => 5000,
            (true, true) => 5000,
            (true, false) => 9000,
        })
    }
}

/// The notes, the one that shows first.
#[derive(Default)]
pub(super) struct Notes {
    line: VecDeque<Note>,
    /// Since when the first shows; none until the menu does.
    since: Option<Instant>,
}

impl Notes {
    /// Adds a note at its place: an important one before the short ones that wait. One that is there
    /// already is not said twice. With too many a short one that waits gives way.
    pub(super) fn push(&mut self, text: String, important: bool, now: Instant) {
        if let Some(i) = self.line.iter().position(|n| n.text == text) {
            self.line[i].important |= important;
            if i == 0 {
                self.since = Some(now);
            }
            return;
        }
        let first_short = |line: &VecDeque<Note>| line.iter().skip(1).position(|n| !n.important).map(|i| i + 1);
        if self.line.len() >= MOST {
            match first_short(&self.line) {
                Some(i) => self.line.remove(i),
                None if important => self.line.remove(1),
                None => return,
            };
        }
        let at = first_short(&self.line).filter(|_| important).unwrap_or(self.line.len());
        self.line.insert(at, Note { text, important });
        if self.line.len() == 1 {
            self.since = Some(now);
        }
    }

    /// The note that shows goes when its time is over. True if another shows, or none.
    pub(super) fn tick(&mut self, now: Instant) -> bool {
        let Some(first) = self.line.front() else { return false };
        // (Kept from before the menu closed: its time begins now.)
        let since = *self.since.get_or_insert(now);
        if now.duration_since(since) < first.lasts(self.line.len() > 1) {
            return false;
        }
        self.line.pop_front();
        self.since = Some(now);
        true
    }

    pub(super) fn shown(&self) -> Option<&str> {
        self.line.front().map(|n| n.text.as_str())
    }

    /// The menu closes: the important ones are said when it opens again.
    pub(super) fn closed(&mut self) {
        self.line.retain(|n| n.important);
        self.since = None;
    }
}

/// Whether `note` is one of the questions of a second press.
pub(super) fn asks_again(note: &str) -> bool {
    QUESTIONS.iter().any(|key| note == text(key))
}

/// Takes what the last press left to say (`Menu::note`) into the line, unless it is a question.
/// True if there was something.
pub(super) fn gather(s: &mut State) -> bool {
    let Some(note) = s.menu.note.take_if(|note| !asks_again(note.as_str())) else { return false };
    let important = IMPORTANT.iter().any(|key| note == text(key));
    s.menu.notes.push(note, important, Instant::now());
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn waiting(notes: &Notes) -> Vec<&str> {
        notes.line.iter().map(|n| n.text.as_str()).collect()
    }

    #[test]
    fn notes_show_one_at_a_time() {
        let t = Instant::now();
        let mut n = Notes::default();
        n.push("a".into(), false, t);
        // Alone it stays; with another behind it, only as long as it takes to read.
        assert!(!n.tick(t + 3 * SECOND));
        n.push("b".into(), false, t + 3 * SECOND);
        assert!(n.tick(t + 3 * SECOND));
        assert_eq!(n.shown(), Some("b"));
        assert!(!n.tick(t + 7 * SECOND));
        assert!(n.tick(t + 8 * SECOND));
        assert_eq!(n.shown(), None);
        assert!(!n.tick(t + 9 * SECOND));
    }

    #[test]
    fn an_important_note_goes_first_and_stays_longer() {
        let t = Instant::now();
        let mut n = Notes::default();
        n.push("a".into(), false, t);
        n.push("b".into(), false, t);
        n.push("back".into(), true, t);
        assert_eq!(waiting(&n), ["a", "back", "b"]);
        assert!(n.tick(t + 2 * SECOND));
        assert!(!n.tick(t + 6 * SECOND), "covered too soon");
        assert!(n.tick(t + 7 * SECOND));
        assert_eq!(n.shown(), Some("b"));
    }

    #[test]
    fn the_same_note_is_said_once_and_the_line_is_short() {
        let t = Instant::now();
        let mut n = Notes::default();
        for text in ["a", "a", "b", "a", "c", "d", "e"] {
            n.push(text.into(), false, t);
        }
        assert_eq!(waiting(&n), ["a", "c", "d", "e"]);
        n.push("back".into(), true, t);
        assert_eq!(waiting(&n), ["a", "back", "d", "e"]);
    }

    #[test]
    fn what_matters_is_still_said_when_the_menu_opens_again() {
        let t = Instant::now();
        let mut n = Notes::default();
        n.push("a".into(), false, t);
        n.push("back".into(), true, t);
        n.closed();
        assert_eq!(n.shown(), Some("back"));
        // Its time begins when it is seen.
        assert!(!n.tick(t + 60 * SECOND));
        assert!(n.tick(t + 69 * SECOND));
    }
}
