//! Per-build addresses in known title builds.
//!
//! Only per-build offsets live here (nothing of the title
//! itself). Every lookup checks the build's hash first.

/// First 16 hex digits of the BLAKE3 of the Series X 1.0.2.1 executable.
const BUILD_1_0_2_1: &str = "b99f876b74d4a77f";

/// The watchdog's heartbeat (title+0x71b6338): a time three of the title's
/// functions store there as it advances. The watchdog thread looks at it
/// once a second and ends the process when it has not changed for 30 looks
/// in a row, or when a section the title marked as GPU work has been open
/// for 300 s (the loop's first form only). The handler it calls decodes
/// "GPU Loc Sig" and writes 0x4d8bd421 to address 0: the kill the crash
/// reports show. Only the watchdog reads the heartbeat, and only to see
/// whether it changed, so a value written to it from outside counts as
/// the title advancing.
const HEARTBEAT: usize = 0x71b6338;

/// The address of the title's watchdog heartbeat ([`HEARTBEAT`]) in the
/// image at `base` whose original BLAKE3 is `hash`; `None` for another build.
pub fn watchdog_heartbeat(base: usize, hash: &blake3::Hash) -> Option<usize> {
    hash.to_hex().starts_with(BUILD_1_0_2_1).then_some(base + HEARTBEAT)
}

/// The watchdog's quit flag (bit 0 of the byte at title+0x71b6340): set,
/// its thread leaves before it counts.
const WATCHDOG_QUIT: usize = 0x71b6340;

/// Where the watchdog kills the process (title+0x23cf683):
/// `mov dword ptr [0], 0x4d8bd421`.
const WATCHDOG_TRAP: usize = 0x23cf683;
const WATCHDOG_TRAP_BYTES: [u8; 11] = [0xc7, 0x04, 0x25, 0x00, 0x00, 0x00, 0x00, 0x21, 0xd4, 0x8b, 0x4d];

/// The address of the title's watchdog quit flag ([`WATCHDOG_QUIT`]) in the
/// image at `base` whose original BLAKE3 is `hash`, when the watchdog's trap
/// is where it was found; `None` for another build.
pub fn watchdog_quit_flag(base: usize, hash: &blake3::Hash) -> Option<usize> {
    if !hash.to_hex().starts_with(BUILD_1_0_2_1) {
        return None;
    }
    // SAFETY: inside the mapped image of the build the offsets were read
    // from; code is readable.
    let found = unsafe {
        std::slice::from_raw_parts((base + WATCHDOG_TRAP) as *const u8, WATCHDOG_TRAP_BYTES.len())
    };
    (found == WATCHDOG_TRAP_BYTES).then_some(base + WATCHDOG_QUIT)
}

/// A place where the title ends itself, with what is known of why and what
/// the user can do about it.
pub(crate) struct KnownEnd {
    /// Where in the title: `title+rva`, as the crash report's first line
    /// has it.
    pub rvas: &'static [usize],
    pub cause: &'static str,
    pub what_helps: &'static str,
}

/// The ends of 1.0.2.1 whose cause is known: the table of
/// `docs/troubleshooting-and-crashes.md` ("Crash addresses"), one entry per
/// row there, so the crash report can say it where the user reads the address.
/// A test holds the two to the same addresses.
const KNOWN_ENDS: &[KnownEnd] = &[
    KnownEnd {
        rvas: &[0x3e42541],
        cause: "the game folder has no data\\ttdb\\graphics\\ttdb_graphics.ttpf (34,411,776 bytes), so the title's lookup in the graphics texture database fails as it enters the world",
        what_helps: "put that file back from a complete copy of the game, and check in the launcher that the game folder is the complete one",
    },
    KnownEnd {
        rvas: &[0x247af2d],
        cause: "the title's check of its UI render-target pool, after `resolution` was set to an output size this build has no pool for",
        what_helps: "choose another Resolution from the list, in the launcher or with F10",
    },
    KnownEnd {
        rvas: &[0x2473e88],
        cause: "the title's render-target alias pool is full: the render targets it needs at one step (rax) are more than the pool holds (rcx)",
        what_helps: "choose a lower step in Upscaling, or put the launcher's Lab back to its defaults",
    },
    KnownEnd {
        rvas: &[0x2219650],
        cause: "when rdx and rdi are 0x882000: the Series S profile has no room for native 1920x1080 DLAA (`upscaler_mode = native`)",
        what_helps: "choose another step in Upscaling, or the higher World detail",
    },
    KnownEnd {
        rvas: &[0x2237178, 0x2237320],
        cause: "the title could not mount its packages: appdata0.rpf is missing, damaged or renamed, or game_scarlett_master.exe is not in the folder of the .rpf files",
        what_helps: "keep game_scarlett_master.exe in the same folder as appdata0.rpf and the other .rpf files, then show the launcher that folder again",
    },
    KnownEnd {
        rvas: &[0x1ce6e13, 0x29defb1],
        cause: "an .rpf file of the game is cut short or filled with zeros (an interrupted copy or extraction can leave one at its full size)",
        what_helps: "check the game's files in the launcher and copy the damaged .rpf files anew from your backup",
    },
    KnownEnd {
        rvas: &[0x4dcbc9d],
        cause: "the title could not set up the default playback device, went on without an audio output, and one of its audio command buffers filled",
        what_helps: "set Spatial sound on the playback device once (Windows Settings, System, Sound, the device), then start again; say so in a report if the log has `hook: audio mix lock not patched`",
    },
    KnownEnd {
        rvas: &[0x2279daa],
        cause: "the title's own streaming deadlock check: it was paused for a scripted prestream while its stream pool was full, which happens when the pool's budget is far below what the title is sized for (6 GB and 8 GB cards, or a low `stream_budget`)",
        what_helps: "put Streaming memory back to automatic (`stream_budget = default`); on 6 GB and 8 GB cards choose the lower World detail and lower Texture detail instead",
    },
    KnownEnd {
        rvas: &[0x2215c35, WATCHDOG_TRAP],
        cause: "the title's 30-second watchdog ended the run because its main loop stood still (usually pipelines compiling for the first time, or a slow disk)",
        what_helps: "start again: the pipelines compiled so far are kept. HLE_STACKS_AT_KILL=1 shows what stood still; HLE_TITLE_WATCHDOG=0 tells the watchdog to quit",
    },
];

/// What is known of an end at `rva` in the image named `image` (the name
/// `PreparedImage::file_name` gives the title's copy, which carries its
/// build); `None` for another module, another build, or a place not in
/// [`KNOWN_ENDS`].
pub(crate) fn known_end(image: &str, rva: usize) -> Option<&'static KnownEnd> {
    let build = image
        .to_ascii_lowercase()
        .strip_prefix("hle-image-")?
        .strip_suffix(".dll")?
        .to_owned();
    if build != BUILD_1_0_2_1 {
        return None;
    }
    KNOWN_ENDS.iter().find(|end| end.rvas.contains(&rva))
}

#[cfg(test)]
mod tests {
    use super::*;

    const IMAGE: &str = "hle-image-b99f876b74d4a77f.dll";

    #[test]
    fn a_known_end_is_found_by_the_title_image_and_address() {
        let end = known_end(IMAGE, 0x2279daa).expect("the streaming deadlock check");
        assert!(end.cause.contains("streaming deadlock check"));
        assert!(end.what_helps.contains("stream_budget"));
        // Both addresses of one heading give the same entry.
        let boot = known_end(IMAGE, 0x1ce6e13).unwrap();
        assert!(std::ptr::eq(boot, known_end(IMAGE, 0x29defb1).unwrap()));
        // Windows hands the file name back as the disk has it.
        assert!(known_end("HLE-IMAGE-B99F876B74D4A77F.DLL", WATCHDOG_TRAP).is_some());
    }

    #[test]
    fn another_module_build_or_address_is_not_known() {
        // The same number in a module of ours, or in the host's, is not the title's.
        assert!(known_end("hle.exe", 0x2279daa).is_none());
        assert!(known_end("ntdll.dll", 0x2279daa).is_none());
        // Another build of the title has other code there.
        assert!(known_end("hle-image-0000000000000000.dll", 0x2279daa).is_none());
        assert!(known_end("hle-image-b99f876b74d4a77f.dll.bak", 0x2279daa).is_none());
        // An address beside a known one.
        assert!(known_end(IMAGE, 0x2279dab).is_none());
        assert!(known_end(IMAGE, 0).is_none());
    }

    #[test]
    fn every_entry_says_a_cause_and_what_helps_once_per_address() {
        let mut seen = Vec::new();
        for end in KNOWN_ENDS {
            assert!(!end.rvas.is_empty());
            assert!(!end.cause.is_empty() && !end.what_helps.is_empty());
            for rva in end.rvas {
                assert!(!seen.contains(rva), "{rva:#x} is listed twice");
                seen.push(*rva);
            }
        }
    }

    /// The addresses under "Crash addresses" on the troubleshooting page: the
    /// first cell of each row of its table, with one address or more.
    fn documented() -> Vec<usize> {
        let page = include_str!("../../../docs/troubleshooting-and-crashes.md");
        let (_, section) = page
            .split_once("\n## Crash addresses")
            .expect("the page has the section");
        section
            .lines()
            .skip(1)
            .take_while(|line| !line.starts_with("## "))
            .filter(|line| line.starts_with("| `0x"))
            .filter_map(|row| row.split('|').nth(1))
            .flat_map(|cell| cell.split('`'))
            .filter_map(|part| part.strip_prefix("0x"))
            .map(|hex| usize::from_str_radix(hex, 16).expect(hex))
            .collect()
    }

    #[test]
    fn the_table_and_the_troubleshooting_page_name_the_same_addresses() {
        let mut documented = documented();
        let mut known: Vec<usize> = KNOWN_ENDS
            .iter()
            .flat_map(|end| end.rvas.iter().copied())
            .collect();
        documented.sort_unstable();
        known.sort_unstable();
        assert!(
            documented.len() >= 12,
            "the page's table was not read: {documented:x?}"
        );
        assert_eq!(
            known, documented,
            "an address is in KNOWN_ENDS or in docs/troubleshooting-and-crashes.md (Crash addresses) but not in both"
        );
    }
}
