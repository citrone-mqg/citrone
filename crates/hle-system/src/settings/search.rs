//! The settings menu's search by name: what is written, from the keyboard or letter by letter on a
//! grid with a pad, and which names answer it. The rows found are `super::look::compact`'s to show
//! (`finding` there).

use super::menu::{DOWN, LEFT, RIGHT, UP};

/// Opens the search and closes it: Ctrl+F, the left stick pressed. An action of the menu's, beside
/// those of `super::menu`.
pub(super) const SEARCH: u32 = 0x1000;
/// Takes the last letter out (Backspace).
pub(super) const ERASE: u32 = 0x2000;

/// The pad's button of [`SEARCH`]: the left stick pressed.
const BUTTON: u32 = 0x1000;

const F_KEY: u8 = 0x46;
const BACKSPACE: u8 = 0x08;
/// The keys that write a letter in the search and are actions of the menu's out of it: Q, E, F and
/// the space.
const WRITE_TOO: [(u8, u32); 4] =
    [(0x51, super::PREV_PAGE), (0x45, super::NEXT_PAGE), (F_KEY, super::RESET_ALL), (0x20, super::RESET)];

/// The longest that can be written.
const LONGEST: usize = 24;

/// A search under way.
#[derive(Debug, Default)]
pub(super) struct Search {
    pub(super) query: String,
    /// The letter in hand on the grid, by its place in [`GRID`]; none while the rows are in hand.
    pub(super) letter: Option<usize>,
    /// The keys down at the last look; none before the first, so that those that opened the search
    /// write nothing.
    down: Option<Vec<u8>>,
}

fn ctrl(vks: &[u8]) -> bool {
    vks.iter().any(|vk| matches!(vk, 0x11 | 0xA2 | 0xA3))
}

fn alt(vks: &[u8]) -> bool {
    vks.iter().any(|vk| matches!(vk, 0x12 | 0xA4 | 0xA5))
}

/// The actions `held` with [`SEARCH`] among them and, while a search is `on`, without those of the
/// keys that write.
pub(super) fn actions(on: bool, mut held: u32, pad_buttons: u32, vks: &[u8]) -> u32 {
    let asked = ctrl(vks) && vks.contains(&F_KEY);
    if on || asked {
        for (_, act) in WRITE_TOO.iter().filter(|(vk, _)| vks.contains(vk)) {
            held &= !act;
        }
    }
    if asked || pad_buttons & BUTTON != 0 {
        held |= SEARCH;
    }
    held
}

impl Search {
    /// One that begins, at the grid's `letter` or at the rows.
    pub(super) fn at(letter: Option<usize>) -> Search {
        Search { letter, ..Search::default() }
    }

    /// The keys down at a poll: true if one of them wrote or took out a letter. `read` is false
    /// while they are not for the search.
    pub(super) fn keys(&mut self, vks: &[u8], read: bool) -> bool {
        let Some(before) = self.down.replace(vks.to_vec()) else { return false };
        if !read || ctrl(vks) || alt(vks) {
            return false;
        }
        let mut changed = false;
        for &vk in vks.iter().filter(|vk| !before.contains(vk)) {
            changed |= if vk == BACKSPACE { self.erase() } else { letter_of(vk).is_some_and(|c| self.write(c)) };
        }
        changed
    }

    /// Writes a letter, a digit or a space; false if there is no place for it.
    pub(super) fn write(&mut self, c: char) -> bool {
        let fits = self.query.chars().count() < LONGEST;
        // (A space only between two words.)
        let wanted = if c == ' ' { !self.query.is_empty() && !self.query.ends_with(' ') } else { c.is_alphanumeric() };
        if fits && wanted {
            self.query.extend(c.to_lowercase());
        }
        fits && wanted
    }

    pub(super) fn erase(&mut self) -> bool {
        self.query.pop().is_some()
    }

    /// The letter in hand pressed: true if what is written changed.
    pub(super) fn press(&mut self) -> bool {
        match self.letter.and_then(|at| GRID.get(at)) {
            Some(&BACK_CELL) => self.erase(),
            Some(&c) => self.write(c),
            None => false,
        }
    }
}

/// The letter a key writes with the keyboard as the player has it laid out. The menu is given keys,
/// not letters: the game's window makes none of them.
fn letter_of(vk: u8) -> Option<char> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, ToUnicodeEx};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    /// The keyboard's own state (a dead key waiting for its letter) stays as it is.
    const LEAVE_STATE: u32 = 4;
    let state = [0u8; 256];
    let mut out = [0u16; 4];
    // SAFETY: plain queries, the state and the room for the letters ours, their size given.
    let n = unsafe {
        let layout = GetKeyboardLayout(GetWindowThreadProcessId(GetForegroundWindow(), std::ptr::null_mut()));
        ToUnicodeEx(u32::from(vk), 0, state.as_ptr(), out.as_mut_ptr(), out.len() as i32, LEAVE_STATE, layout)
    };
    if n == 1 { char::from_u32(u32::from(out[0])) } else { None }
}

// ---------------------------------------------------------------- the names

/// `text` as it is compared: in small letters, without their accents, anything else a space.
fn plain(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        // (The dot a Turkish capital leaves behind.)
        .filter(|&c| c != '\u{307}')
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ą' => 'a',
            'ç' | 'ć' | 'č' => 'c',
            'è' | 'é' | 'ê' | 'ë' | 'ę' => 'e',
            'ğ' => 'g',
            'ì' | 'í' | 'î' | 'ï' | 'ı' => 'i',
            'ł' => 'l',
            'ñ' | 'ń' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
            'ś' | 'ş' | 'š' => 's',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            'ý' => 'y',
            'ź' | 'ż' | 'ž' => 'z',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        })
        .collect()
}

/// Whether a row that goes by `names` answers `query`: every word written is in one of them. Nothing
/// written is answered by all.
pub(super) fn answers(query: &str, names: &[&str]) -> bool {
    let names: Vec<String> = names.iter().map(|n| plain(n)).collect();
    plain(query).split_whitespace().all(|word| names.iter().any(|n| n.contains(word)))
}

// ---------------------------------------------------------------- the grid

/// The cells across the grid.
pub(super) const ACROSS: usize = 10;
pub(super) const DOWN_THE_GRID: usize = 4;
/// Takes the last letter out.
pub(super) const BACK_CELL: char = '\u{8}';

/// What a pad writes with, row by row. The last two, the space and [`BACK_CELL`], are two cells wide.
pub(super) const GRID: [char; 38] = [
    'a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i', 'j', //
    'k', 'l', 'm', 'n', 'o', 'p', 'q', 'r', 's', 't', //
    'u', 'v', 'w', 'x', 'y', 'z', '0', '1', '2', '3', //
    '4', '5', '6', '7', '8', '9', ' ', BACK_CELL,
];
/// The first of the two wide ones.
const WIDE: usize = 36;

/// The place of `GRID[at]`: its row, its first cell across and how many it takes.
pub(super) fn cell(at: usize) -> (usize, usize, usize) {
    if at < WIDE { (at / ACROSS, at % ACROSS, 1) } else { (DOWN_THE_GRID - 1, 6 + 2 * (at - WIDE), 2) }
}

/// The letter whose cell is at `row` and `across`.
fn letter_at(row: usize, across: usize) -> usize {
    (0..GRID.len())
        .find(|&at| {
            let (r, from, wide) = cell(at);
            r == row && (from..from + wide).contains(&across)
        })
        .unwrap_or(0)
}

/// The letter a direction goes to from `at`, round the edges.
pub(super) fn go(at: usize, act: u32) -> usize {
    let (row, across, wide) = cell(at.min(GRID.len() - 1));
    if act & UP != 0 {
        letter_at((row + DOWN_THE_GRID - 1) % DOWN_THE_GRID, across)
    } else if act & DOWN != 0 {
        letter_at((row + 1) % DOWN_THE_GRID, across)
    } else if act & LEFT != 0 {
        letter_at(row, (across + ACROSS - 1) % ACROSS)
    } else if act & RIGHT != 0 {
        letter_at(row, (across + wide) % ACROSS)
    } else {
        at
    }
}

#[cfg(test)]
mod tests {
    use super::super::{CONFIRM, NEXT_PAGE, PREV_PAGE, RESET, RESET_ALL};
    use super::*;

    #[test]
    fn the_keys_that_write_are_no_actions_in_the_search() {
        let held = PREV_PAGE | NEXT_PAGE | RESET_ALL | RESET | CONFIRM;
        let keys = [0x51, 0x45, 0x46, 0x20, 0x0D];
        assert_eq!(actions(true, held, 0, &keys), CONFIRM);
        assert_eq!(actions(false, held, 0, &keys), held);
        // The same actions from the pad stay.
        assert_eq!(actions(true, PREV_PAGE | RESET, 0x410, &[]), PREV_PAGE | RESET);
        // Ctrl+F asks for the search and not for the defaults.
        assert_eq!(actions(false, RESET_ALL, 0, &[0xA2, 0x46]), SEARCH);
        assert_eq!(actions(false, 0, BUTTON, &[]), SEARCH);
    }

    #[test]
    fn its_actions_are_nobody_elses() {
        use super::super::{BACK, FIRST_PERSON, TOGGLE};
        let menu = UP | DOWN | LEFT | RIGHT | CONFIRM | BACK | PREV_PAGE | NEXT_PAGE | TOGGLE | FIRST_PERSON | RESET | RESET_ALL;
        assert_eq!((SEARCH | ERASE) & menu, 0);
        assert_eq!(SEARCH & ERASE, 0);
    }

    #[test]
    fn a_name_is_found_by_any_part_of_its_words() {
        let names = ["Qualità delle ombre", "shadow_quality"];
        for query in ["", "omb", "qualita", "QUALITÀ omb", "ombre qual", "shadow", "shadow qual"] {
            assert!(answers(query, &names), "{query}");
        }
        for query in ["luce", "ombre luce", "qualitaombre"] {
            assert!(!answers(query, &names), "{query}");
        }
    }

    #[test]
    fn what_is_written_has_no_stray_spaces_and_an_end() {
        let mut s = Search::default();
        assert!(!s.write(' ') && !s.write('\r') && !s.erase());
        assert!(s.write('F') && s.write(' ') && !s.write(' ') && s.write('4'));
        assert_eq!(s.query, "f 4");
        assert!(s.erase());
        assert_eq!(s.query, "f ");
        (0..100).for_each(|_| _ = s.write('x'));
        assert_eq!(s.query.chars().count(), LONGEST);
    }

    #[test]
    fn a_key_writes_once_and_not_the_one_that_opened_the_search() {
        let mut s = Search { query: "ab".into(), ..Search::default() };
        assert!(!s.keys(&[0xA2, F_KEY, BACKSPACE], true));
        assert!(!s.keys(&[BACKSPACE], true), "still down");
        assert!(!s.keys(&[], true));
        assert!(s.keys(&[BACKSPACE], true));
        assert!(!s.keys(&[BACKSPACE], true));
        assert_eq!(s.query, "a");
        // Down while a value is being chosen, it writes neither then nor after.
        assert!(!s.keys(&[], false));
        assert!(!s.keys(&[BACKSPACE], false));
        assert!(!s.keys(&[BACKSPACE], true));
        assert_eq!(s.query, "a");
    }

    #[test]
    fn the_grid_is_full_and_every_letter_is_reached() {
        for row in 0..DOWN_THE_GRID {
            for across in 0..ACROSS {
                let (r, from, wide) = cell(letter_at(row, across));
                assert!(r == row && (from..from + wide).contains(&across), "{row} {across}");
            }
        }
        for at in 0..GRID.len() {
            assert_eq!(go(go(at, RIGHT), LEFT), at, "{at}");
        }
        assert_eq!(GRID[go(0, UP)], '4');
        assert_eq!(GRID[go(0, LEFT)], 'j');
        // Over the wide ones and round.
        let space = WIDE;
        assert_eq!(GRID[go(space, RIGHT)], BACK_CELL);
        assert_eq!(GRID[go(space + 1, RIGHT)], '4');
        assert_eq!(GRID[go(space, UP)], '0');
    }

    #[test]
    fn a_letter_pressed_on_the_grid_is_written() {
        let mut s = Search { letter: Some(5), ..Search::default() };
        assert!(s.press());
        s.letter = Some(WIDE + 1);
        assert_eq!(s.query, "f");
        assert!(s.press());
        assert!(s.query.is_empty() && !s.press());
    }
}
