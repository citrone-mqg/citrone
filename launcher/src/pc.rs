//! What the launcher looks at, and can put right, of the PC the game runs on: the graphics card
//! Windows gives the engine, the programs known to get in the way, the page file and NVIDIA's shader
//! memory in one list (what Windows has, what it becomes, and back), the room on the disk, the game's
//! own files, the caches part by part and on another disk, Windows' Game Mode, and the card's memory
//! the last matches used.
//!
//! Looking changes nothing. Whatever is changed is changed on the player's click only, and what was
//! there before is kept (`launcher-care.txt`) so that it can be put back. Nothing leaves the PC.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, GetLastError, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_ROUTINE_FLAGS, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_MULTI_SZ, RRF_RT_REG_SZ,
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL};
use windows::core::{HSTRING, PCWSTR, w};

use crate::nvheap::Refused;
use crate::window::{args, choice, error, game_runs, later_run, local_dir, lock, paths, send, write_whole};
use crate::{care, json_str, json_unquote};

/// The page's messages that are this module's; true when `name` was one.
pub(crate) fn message(name: &str, data: &[&str]) -> bool {
    let first = data.first().copied().unwrap_or("").trim().to_owned();
    // A photograph (`-Shot`) looks at the PC and changes nothing.
    let shot = args().shot.is_some();
    match name {
        "diskRoom" => in_the_background(|| send(disk_room())),
        "titleFiles" => {
            let remember = first == "remember";
            if !(remember && shot) {
                in_the_background(move || title_files(remember));
            }
        }
        "gpuChoice" => in_the_background(|| send(gpu_choice())),
        "gpuChoiceSet" => {
            if !shot && matches!(first.as_str(), "high" | "auto") {
                in_the_background(move || {
                    if let Err(why) = gpu_change(if first == "high" { Some(FAST) } else { None }) {
                        send(error(&why));
                    }
                    send(gpu_choice());
                    send(fixes(None));
                });
            }
        }
        "noise" => in_the_background(|| send(noise())),
        "fixes" => in_the_background(|| send(fixes(None))),
        "fixDo" | "fixUndo" => {
            let undo = name == "fixUndo";
            if !shot {
                in_the_background(move || fix(&first, undo));
            }
        }
        "cacheMove" => {
            if !shot {
                cache_move();
            }
        }
        "gameMode" => send(format!(r#"{{"kind":"gameMode","on":{}}}"#, game_mode())),
        "gameModeOpen" => {
            if !shot {
                later_run(|_| open_game_mode());
            }
        }
        _ => return false,
    }
    true
}

fn in_the_background(work: impl FnOnce() + Send + 'static) {
    thread::spawn(work);
}

/// Now, in Unix seconds.
fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The choices of the next start, as they are kept.
pub(crate) fn settings() -> String {
    let p = paths();
    crate::read_choices(&p.settings, p.settings_given).unwrap_or_default()
}

/// The last value a list of settings (`A=1;B=2`) gives a name, without its quotes; `None` when it is not
/// there or empty.
fn more_value(more: &str, name: &str) -> Option<String> {
    more.split(';')
        .filter_map(|p| p.split_once('='))
        .filter(|(k, _)| k.trim().eq_ignore_ascii_case(name))
        .map(|(_, v)| v.trim().trim_matches(['"', '\'']).to_owned())
        .next_back()
        .filter(|v| !v.is_empty())
}

// ---------------------------------------------------------------------------------------------
// What the script is told that only the window can read

/// For `launcher.ps1 -Facts`: whether Windows has the screen in HDR (`HLE_LAUNCHER_HDR`) and whether the
/// card's family has ray tracing (`HLE_LAUNCHER_RT`), `1` or `0`; what is not known is not told.
/// (play.ps1 clears both before hle.exe.)
pub(crate) fn tell_script(c: &mut Command) {
    let word = |on: bool| if on { "1" } else { "0" };
    if std::env::var_os("HLE_LAUNCHER_HDR").is_none()
        && let Some((hdr, _)) = crate::sysinfo::hdr_screen()
    {
        c.env("HLE_LAUNCHER_HDR", word(hdr));
    }
    if std::env::var_os("HLE_LAUNCHER_APEX").is_none()
        && let Some(on) = crate::sysinfo::apex_card(crate::sysinfo::card().0, &crate::sysinfo::card_name())
    {
        c.env("HLE_LAUNCHER_APEX", word(on));
    }
    if std::env::var_os("HLE_LAUNCHER_RT").is_none() {
        let (family, rt) = crate::sysinfo::card_family(crate::sysinfo::card().0, &crate::sysinfo::card_name());
        // (A graphics part inside the processor may have it or not: its name does not say.)
        if !family.is_empty() && (rt || !family.ends_with("iGPU")) {
            c.env("HLE_LAUNCHER_RT", word(rt));
        }
    }
}

/// The game's executable as the last `-Facts` said it: `None` before the first, empty when none was found.
static GAME_EXE: Mutex<Option<PathBuf>> = Mutex::new(None);

/// What `launcher.ps1 -Facts` found, looked at as it goes by to the page.
pub(crate) fn facts_came(json: &str) {
    const EXE: &str = r#""exe":{"path":""#;
    let path = json.find(EXE).and_then(|i| json_unquote(&json[i + EXE.len()..])).unwrap_or_default();
    *lock(&GAME_EXE) = Some(PathBuf::from(path));
}

/// The last answer of `launcher.ps1 -Memory`: the page file this PC wants.
static MEMORY_SAID: Mutex<Option<String>> = Mutex::new(None);

/// What `launcher.ps1 -Memory` found, looked at as it goes by to the page.
pub(crate) fn memory_came(json: &str) {
    *lock(&MEMORY_SAID) = Some(json.to_owned());
}

/// A whole number of one of the script's JSON objects.
fn json_number(json: &str, key: &str) -> Option<u64> {
    let name = format!("{}:", json_str(key));
    let rest = &json[json.find(&name)? + name.len()..];
    rest[..rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len())].parse().ok()
}

// ---------------------------------------------------------------------------------------------
// The registry, and Windows' administrator question

/// A text of the registry (`REG_SZ`; of a `REG_MULTI_SZ` its lines with a NUL between them); `None` when
/// it is not there.
fn reg_text(root: HKEY, key: &str, name: &str, kind: REG_ROUTINE_FLAGS) -> Option<String> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let mut bytes = 0u32;
    // SAFETY: the size asked first, then a buffer of ours at least that long.
    unsafe {
        if RegGetValueW(root, &key, &name, kind, None, None, Some(&mut bytes)) != ERROR_SUCCESS {
            return None;
        }
        let mut buf = vec![0u16; bytes as usize / 2 + 2];
        bytes = (buf.len() * 2) as u32;
        if RegGetValueW(root, &key, &name, kind, None, Some(buf.as_mut_ptr().cast()), Some(&mut bytes)) != ERROR_SUCCESS {
            return None;
        }
        buf.truncate(bytes as usize / 2);
        while buf.last() == Some(&0) {
            buf.pop();
        }
        Some(String::from_utf16_lossy(&buf))
    }
}

/// The version written in the installed-apps entry `key` of this user; `None` when there is no entry.
pub(crate) fn installed_version(key: &str) -> Option<String> {
    reg_text(HKEY_CURRENT_USER, key, "DisplayVersion", RRF_RT_REG_SZ)
}

/// A number of the registry (`REG_DWORD`).
fn reg_number(root: HKEY, key: &str, name: &str) -> Option<u32> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let (mut value, mut bytes) = (0u32, 4u32);
    // SAFETY: four bytes of ours for a value that is four bytes long.
    let r = unsafe { RegGetValueW(root, &key, &name, RRF_RT_REG_DWORD, None, Some((&raw mut value).cast()), Some(&mut bytes)) };
    (r == ERROR_SUCCESS).then_some(value)
}

/// Writes a text of the player's own registry, or takes it away when it is empty.
fn reg_write(key: &str, name: &str, text: &str) -> Result<(), String> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    // SAFETY: NUL-ended strings of ours, the text's length in bytes given with it.
    let r = unsafe {
        if text.is_empty() {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, &name)
        } else {
            let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
            RegSetKeyValueW(HKEY_CURRENT_USER, &key, &name, REG_SZ.0, Some(wide.as_ptr().cast()), (wide.len() * 2) as u32)
        }
    };
    if r == ERROR_SUCCESS || (text.is_empty() && r == ERROR_FILE_NOT_FOUND) {
        Ok(())
    } else {
        Err(format!("Windows did not take the change (error {}).", r.0))
    }
}

/// Runs a program of Windows' own as an administrator and waits for it: Windows asks the player first.
fn as_administrator(program: &Path, params: &str) -> Result<(), Refused> {
    const ERROR_CANCELLED: u32 = 1223;
    let (file, params) = (HSTRING::from(program.as_os_str()), HSTRING::from(params));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: the structure and its strings live through the call; the process handle it gives is waited
    // for and closed here.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if ShellExecuteExW(&mut info).is_err() {
            let code = GetLastError().0;
            return Err(if code == ERROR_CANCELLED { Refused::Cancelled } else { Refused::Failed(format!("error {code}")) });
        }
        if info.hProcess.is_invalid() {
            return Err(Refused::Failed("no process to wait for".to_owned()));
        }
        let waited = WaitForSingleObject(info.hProcess, 60_000);
        let mut code = 0u32;
        let got = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        if waited != WAIT_OBJECT_0 || got.is_err() || code != 0 {
            return Err(Refused::Failed(format!("it ended with code {code}")));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The graphics card Windows gives the engine

/// Where Windows keeps each program's graphics card (Settings, System, Display, Graphics): a value for
/// each program, named by its full path, `GpuPreference=2;` for the fast one, beside words of its own.
use crate::window::GPU_KEY;
const GPU_WORD: &str = "GpuPreference=";
/// The high-performance card.
const FAST: u32 = 2;

/// The card a program's value asks for: 0 (or nothing) Windows decides, 1 the one that saves power, 2
/// the fast one.
fn gpu_of(data: &str) -> u32 {
    data.split(';').filter_map(|p| p.trim().strip_prefix(GPU_WORD)).filter_map(|v| v.trim().parse().ok()).next_back().unwrap_or(0)
}

/// The value with the card asked for (`None`: Windows decides), its other words as they were; empty
/// when nothing is left to say.
fn with_gpu(data: &str, card: Option<u32>) -> String {
    let ours = card.filter(|c| *c != 0).map(|c| format!("{GPU_WORD}{c}"));
    let rest = data.split(';').map(str::trim).filter(|p| !p.is_empty() && !p.starts_with(GPU_WORD)).map(str::to_owned);
    ours.into_iter().chain(rest).map(|p| p + ";").collect()
}

fn gpu_words(card: u32) -> &'static str {
    match card {
        1 => "The one that saves power",
        2 => "The fast one",
        _ => "Windows decides",
    }
}

/// The copies of the engine a start can take, by their full paths.
fn engines() -> Vec<PathBuf> {
    let Some(repo) = &paths().repo else { return Vec::new() };
    ["release", "diag", "debug"].iter().map(|b| repo.join("target").join(b).join("hle.exe")).filter(|p| p.is_file()).collect()
}

fn gpu_value(exe: &Path) -> String {
    reg_text(HKEY_CURRENT_USER, GPU_KEY, &exe.to_string_lossy(), RRF_RT_REG_SZ).unwrap_or_default()
}

/// The card Windows has written for the engine: the fast one only when every copy has it.
fn gpu_now() -> u32 {
    engines().iter().map(|e| gpu_of(&gpu_value(e))).reduce(|a, b| if a == b { a } else { 0 }).unwrap_or(0)
}

/// Asks Windows for a card for the engine (`None`: Windows decides), what it had kept first.
fn gpu_change(card: Option<u32>) -> Result<(), String> {
    let engines = engines();
    if engines.is_empty() {
        return Err("Not changed: hle.exe is not in this copy yet.".to_owned());
    }
    if card == Some(FAST) {
        if gpu_now() != FAST {
            care::keep("GpuBefore", &gpu_now().to_string());
        }
    } else {
        care::keep("GpuBefore", "");
    }
    for exe in &engines {
        reg_write(GPU_KEY, &exe.to_string_lossy(), &with_gpu(&gpu_value(exe), card))?;
    }
    Ok(())
}

/// The card Windows has for this copy's engines, given to the same ones of the copy it moves to (`place.rs`): Windows keeps
/// it by the program's full path.
pub(crate) fn card_follows(from: &Path, to: &Path) {
    for exe in engines() {
        let said = gpu_value(&exe);
        let new = crate::place::followed(&exe, from, to);
        if !said.is_empty() && new != exe && reg_write(GPU_KEY, &new.to_string_lossy(), &said).is_ok() {
            let _ = reg_write(GPU_KEY, &exe.to_string_lossy(), "");
        }
    }
}

/// The graphics cards in this PC, the fast one first, each once.
fn cards() -> Vec<String> {
    use windows::Win32::Graphics::Dxgi::*;
    /// Windows' own (the software one, a remote screen's).
    const WINDOWS_OWN: u32 = 0x1414;
    let mut out: Vec<(u32, u32, String)> = Vec::new();
    // SAFETY: plain DXGI calls on objects this function owns.
    unsafe {
        let Ok(factory) = CreateDXGIFactory2::<IDXGIFactory6>(DXGI_CREATE_FACTORY_FLAGS(0)) else { return Vec::new() };
        let mut index = 0u32;
        while let Ok(adapter) = factory.EnumAdapterByGpuPreference::<IDXGIAdapter1>(index, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE) {
            index += 1;
            let Ok(d) = adapter.GetDesc1() else { continue };
            if d.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0 || d.VendorId == WINDOWS_OWN {
                continue;
            }
            let end = d.Description.iter().position(|&c| c == 0).unwrap_or(d.Description.len());
            let name = String::from_utf16_lossy(&d.Description[..end]).trim().to_owned();
            // The same card listed twice (one for each of its screens) is one.
            if !out.iter().any(|(v, i, _)| (*v, *i) == (d.VendorId, d.DeviceId)) {
                out.push((d.VendorId, d.DeviceId, name));
            }
        }
    }
    out.into_iter().map(|c| c.2).collect()
}

fn gpu_choice() -> String {
    let cards = cards();
    format!(
        r#"{{"kind":"gpuChoice","cards":[{}],"now":"{}","ours":{}}}"#,
        json_list(&cards),
        if gpu_now() == FAST { "high" } else { "auto" },
        cards.first().map_or("null".to_owned(), |c| json_str(c)),
    )
}

fn json_list(items: &[String]) -> String {
    items.iter().map(|i| json_str(i)).collect::<Vec<_>>().join(",")
}

// ---------------------------------------------------------------------------------------------
// The programs that get in the way

/// Programs known to get in the way: the file's name, the program's, how much, and what it does.
/// `warn`: known to slow the game, to stop some games, or to take the controller; `note`: good to know.
#[rustfmt::skip]
const NOISE: &[(&str, &str, &str, &str)] = &[
    ("ds4windows.exe", "DS4Windows", "warn", REMAPS),
    ("betterjoyforcemu.exe", "BetterJoy", "warn", REMAPS),
    ("rewasd.exe", "reWASD", "warn", REMAPS),
    ("joytokey.exe", "JoyToKey", "warn", REMAPS),
    ("x360ce.exe", "x360ce", "warn", REMAPS),
    ("inputmapper.exe", "InputMapper", "warn", REMAPS),
    ("antimicrox.exe", "AntiMicroX", "warn", REMAPS),
    ("dsx.exe", "DSX", "warn", REMAPS),
    ("steam.exe", "Steam", "warn", "It can take the controller for itself: if the pad does nothing, or everything twice, close it."),
    ("rtss.exe", "RivaTuner Statistics Server", "warn", "It draws over the game: it costs some fps, and can keep a game from starting."),
    ("fraps.exe", "Fraps", "warn", "It draws over the game: it costs some fps, and can keep a game from starting."),
    ("skif.exe", "Special K", "warn", INJECTS),
    ("skifsvc64.exe", "Special K", "warn", INJECTS),
    ("nahimicservice.exe", "Nahimic", "warn", INJECTS),
    ("nahimicsvc64.exe", "Nahimic", "warn", INJECTS),
    ("nahimicsvc32.exe", "Nahimic", "warn", INJECTS),
    ("overwolf.exe", "Overwolf", "warn", "It draws over the game: it costs some fps, and can keep a game from starting."),
    ("processlasso.exe", "Process Lasso", "warn", "It moves programs between the processor's cores: it can undo what Processor cores does."),
    ("msiafterburner.exe", "MSI Afterburner", "note", "It reads the card while you play. An overclock that holds elsewhere may not hold here."),
    ("discord.exe", "Discord", "note", SHARES),
    ("discordptb.exe", "Discord", "note", SHARES),
    ("discordcanary.exe", "Discord", "note", SHARES),
    ("obs64.exe", "OBS Studio", "note", RECORDS),
    ("medal.exe", "Medal", "note", RECORDS),
    ("nvidia overlay.exe", "NVIDIA overlay", "note", RECORDS),
    ("losslessscaling.exe", "Lossless Scaling", "note", "The frames it adds come later than the game's own: more delay, and it uses the card."),
    ("wallpaper32.exe", "Wallpaper Engine", "note", WALLPAPER),
    ("wallpaper64.exe", "Wallpaper Engine", "note", WALLPAPER),
];
const REMAPS: &str = "It makes a second controller out of yours: the game can see both. No pad needs it here.";
const INJECTS: &str = "It puts code of its own into games: some of them stop because of it.";
const SHARES: &str = "Sharing the screen, or watching someone's, costs some fps.";
const RECORDS: &str = "Recording or streaming costs some fps.";
const WALLPAPER: &str = "A moving wallpaper uses the card, unless it is set to pause while you play.";

/// The names of the programs open now, in small letters.
fn open_programs() -> Vec<String> {
    let mut out = Vec::new();
    // SAFETY: a snapshot of the processes, walked and closed here; the entry is the size it says.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snap, &mut e).is_ok();
        while more {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            out.push(String::from_utf16_lossy(&e.szExeFile[..len]).to_ascii_lowercase());
            more = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}

fn noise() -> String {
    format!(r#"{{"kind":"noise","items":[{}]}}"#, noise_items(&open_programs()))
}

/// The known ones among `open`, each program once, in the table's order (the worst first). Only our own
/// words for them: the list of what else is open goes nowhere.
fn noise_items(open: &[String]) -> String {
    let mut said: Vec<&str> = Vec::new();
    let mut out = Vec::new();
    for (exe, name, level, what) in NOISE {
        if open.iter().any(|o| o == exe) && !said.contains(name) {
            said.push(name);
            out.push(format!(r#"{{"name":{},"what":{},"level":"{level}"}}"#, json_str(name), json_str(what)));
        }
    }
    out.join(",")
}

// ---------------------------------------------------------------------------------------------
// The page file, as Windows keeps it

const PAGE_KEY: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management";

/// The page files as Windows has them written, `|` between one and the next; `None` when not read.
fn page_files() -> Option<String> {
    reg_text(HKEY_LOCAL_MACHINE, PAGE_KEY, "PagingFiles", RRF_RT_REG_MULTI_SZ)
        .map(|t| t.split('\0').map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("|"))
}

/// One page file as Windows writes it, `C:\pagefile.sys 1024 4096`: its drive letter and its sizes in MB
/// (0, 0: sized by Windows). `None` for anything else.
fn page_file(line: &str) -> Option<(char, u64, u64)> {
    let mut words = line.split(' ');
    let path = words.next()?;
    let drive = path.chars().next().filter(|c| *c == '?' || c.is_ascii_alphabetic())?;
    if !path[drive.len_utf8()..].eq_ignore_ascii_case(r":\pagefile.sys") {
        return None;
    }
    let size = |w: Option<&str>| match w {
        None => Some(0),
        Some(n) if !n.is_empty() && n.len() <= 8 && n.bytes().all(|b| b.is_ascii_digit()) => n.parse::<u64>().ok(),
        Some(_) => None,
    };
    let (least, most) = (size(words.next())?, size(words.next())?);
    words.next().is_none().then_some((drive.to_ascii_uppercase(), least, most))
}

/// `1024` MB as `1 GB`, `800` as `800 MB`.
pub(crate) fn megabytes(mb: u64) -> String {
    if mb >= 1024 { format!("{} GB", (mb + 512) / 1024) } else { format!("{mb} MB") }
}

fn page_size_words(least: u64, most: u64) -> String {
    if least >= most { megabytes(least) } else { format!("{}, up to {}", megabytes(least), megabytes(most)) }
}

/// The page files (`page_files`) in a few words.
fn page_words(files: &str) -> String {
    let words: Vec<String> = files
        .split('|')
        .filter_map(page_file)
        .map(|(drive, least, most)| match (drive, most) {
            ('?', _) => "Windows decides".to_owned(),
            (d, 0) => format!("{d}: Windows decides"),
            (d, most) => format!("{d}: {}", page_size_words(least, most)),
        })
        .collect();
    if words.is_empty() { "None".to_owned() } else { words.join("; ") }
}

/// Before the page file is changed (Set it, or its fix): what Windows has, kept once, so that it can be
/// put back.
pub(crate) fn remember_page_file() {
    if care::kept("PagefileBefore").is_none()
        && let Some(now) = page_files()
    {
        care::keep("PagefileBefore", &now);
    }
}

/// Puts back the page files as they were, as an administrator: Windows takes them at the next restart.
fn page_files_back() -> Result<(), String> {
    let before = care::kept("PagefileBefore").ok_or("Nothing to put back.")?;
    let lines: Vec<&str> = before.split('|').filter(|l| !l.is_empty()).collect();
    // Only what Windows itself writes there goes to an administrator's command line.
    if lines.iter().any(|l| page_file(l).is_none()) {
        return Err("Not put back: what was kept of the page file cannot be read.".to_owned());
    }
    let mut buf = [0u16; 300];
    // SAFETY: the buffer is the length its slice says.
    let n = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
    if n == 0 || n >= buf.len() {
        return Err("Not put back: Windows' own folder was not found.".to_owned());
    }
    let reg = PathBuf::from(String::from_utf16_lossy(&buf[..n])).join("reg.exe");
    let params = format!(r#"add "HKLM\{PAGE_KEY}" /v PagingFiles /t REG_MULTI_SZ /d "{}" /f"#, lines.join(r"\0"));
    match as_administrator(&reg, &params) {
        Err(Refused::Cancelled) => Err("Not changed: Windows' administrator question was answered No.".to_owned()),
        Err(Refused::Failed(why)) => Err(format!("Not changed: Windows did not take it ({why}).")),
        Ok(()) if page_files().as_deref() == Some(before.as_str()) => {
            care::keep("PagefileBefore", "");
            Ok(())
        }
        Ok(()) => Err("Not changed: Windows did not keep it.".to_owned()),
    }
}

// ---------------------------------------------------------------------------------------------
// The list of what to put right

/// One line of the list.
struct Fix {
    id: &'static str,
    title: &'static str,
    /// What Windows had (or has, while nothing was changed), what it becomes, and what it says today.
    before: String,
    after: String,
    now: String,
    admin: bool,
    restart: bool,
    can_undo: bool,
    done: bool,
}

/// One change at a time; the list is read once it is over.
static FIXING: Mutex<()> = Mutex::new(());

fn fixes(say: Option<(&str, &str)>) -> String {
    let _one = lock(&FIXING);
    let items: Vec<String> = [gpu_fix(), page_fix(), nv_fix()].iter().flatten().map(fix_json).collect();
    format!(
        r#"{{"kind":"fixes","items":[{}],"say":{}}}"#,
        items.join(","),
        say.map_or("null".to_owned(), |(level, text)| format!(r#"{{"level":{},"text":{}}}"#, json_str(level), json_str(text)))
    )
}

fn fix_json(f: &Fix) -> String {
    format!(
        r#"{{"id":"{}","title":{},"before":{},"after":{},"now":{},"admin":{},"restart":{},"canUndo":{},"done":{}}}"#,
        f.id,
        json_str(f.title),
        json_str(&f.before),
        json_str(&f.after),
        json_str(&f.now),
        f.admin,
        f.restart,
        f.can_undo,
        f.done
    )
}

/// The graphics card, on a PC with more than one.
fn gpu_fix() -> Option<Fix> {
    if cards().len() < 2 || engines().is_empty() {
        return None;
    }
    let now = gpu_now();
    let kept = care::kept("GpuBefore").and_then(|v| v.parse::<u32>().ok());
    Some(Fix {
        id: "gpu",
        title: "Graphics card for the game",
        before: gpu_words(kept.unwrap_or(now)).to_owned(),
        after: gpu_words(FAST).to_owned(),
        now: gpu_words(now).to_owned(),
        admin: false,
        restart: false,
        can_undo: now == FAST && kept.is_some(),
        done: now == FAST,
    })
}

/// The page file, where this PC wants one (`launcher.ps1 -Memory`).
fn page_fix() -> Option<Fix> {
    let kept = lock(&MEMORY_SAID).clone();
    let said = match kept {
        Some(j) => j,
        None => {
            let j = crate::window::engine_json("Memory").ok()?;
            memory_came(&j);
            j
        }
    };
    let (page, most) = (json_number(&said, "pageGB")?, json_number(&said, "maxGB")?);
    let now = page_files()?;
    let mut before = care::kept("PagefileBefore");
    if before.as_deref() == Some(now.as_str()) && !crate::window::pagefile_busy() {
        // Kept for a change that was not made: a later one is not to be put back to it.
        care::keep("PagefileBefore", "");
        before = None;
    }
    if page == 0 && before.is_none() {
        return None;
    }
    let done = page == 0 || !said.contains(r#""canSet":true"#);
    Some(Fix {
        id: "pagefile",
        title: "Page file",
        before: page_words(before.as_deref().unwrap_or(&now)),
        after: if page == 0 { page_words(&now) } else { page_size_words(page * 1024, most * 1024) },
        now: page_words(&now),
        admin: true,
        // (A larger file is taken at once where Windows allows it; pagefile.ps1 says when it is not.)
        restart: false,
        can_undo: before.is_some(),
        done,
    })
}

/// NVIDIA's shader memory for the engine, on an NVIDIA card (`nvheap.rs`).
fn nv_fix() -> Option<Fix> {
    let (nvidia, want, read) = crate::window::nv_heap_read();
    let have = read.ok().filter(|_| nvidia)?.mb;
    let words = |mb: Option<u32>| format!("{} MB", mb.unwrap_or(512));
    Some(Fix {
        id: "nvheap",
        title: "Shader memory of the driver",
        before: words(None),
        after: words(Some(want)),
        now: words(have),
        admin: true,
        restart: false,
        can_undo: have.is_some(),
        done: have.is_some_and(|mb| mb >= crate::nvheap::ENOUGH_MB),
    })
}

/// Does one of the list, or puts it back; then the page gets the list as it stands.
fn fix(id: &str, undo: bool) {
    let how: Result<Option<&str>, String> = if game_runs() {
        Err("Not while the game runs: close it first.".to_owned())
    } else {
        let _one = lock(&FIXING);
        match (id, undo) {
            ("gpu", false) => gpu_change(Some(FAST)).map(|()| None),
            ("gpu", true) => {
                let before = care::kept("GpuBefore").and_then(|v| v.parse::<u32>().ok());
                gpu_change(before.filter(|b| *b != FAST)).map(|()| None)
            }
            ("pagefile", false) => page_file_set().map(|()| None),
            ("pagefile", true) => page_files_back().map(|()| Some("Put back: Windows takes it at the next restart.")),
            // (How it went is said by its own message, nvHeap.)
            ("nvheap", _) => {
                let _ = crate::window::nv_heap_change(!undo).join();
                Ok(None)
            }
            _ => Err("That one is not known here.".to_owned()),
        }
    };
    let say = match &how {
        Ok(said) => *said,
        Err(why) => {
            send(error(why));
            None
        }
    };
    if id == "pagefile" {
        // Asked again: what it said was of the page file before.
        *lock(&MEMORY_SAID) = None;
    }
    send(fixes(say.map(|t| ("ok", t))));
    if id == "gpu" {
        send(gpu_choice());
    }
}

/// The page file at the sizes this PC wants, by the window's own Set it (its words are in `pagefileDone`).
fn page_file_set() -> Result<(), String> {
    let said = lock(&MEMORY_SAID).clone().unwrap_or_default();
    let (Some(page), Some(most)) = (json_number(&said, "pageGB").filter(|p| *p > 0), json_number(&said, "maxGB")) else {
        return Err("Not changed: the size this PC wants is not known yet.".to_owned());
    };
    let before = page_files();
    crate::window::set_pagefile(&format!("{}\n{}", page * 1024, most * 1024));
    while crate::window::pagefile_busy() {
        thread::sleep(Duration::from_millis(250));
    }
    if page_files() == before { Err("The page file was not changed.".to_owned()) } else { Ok(()) }
}

// ---------------------------------------------------------------------------------------------
// Windows' Game Mode

/// Whether Windows' Game Mode is on (`true`, `false`), `null` when it does not say. On unless turned off:
/// Windows writes the value only once its switch was moved.
fn game_mode() -> &'static str {
    match reg_number(HKEY_CURRENT_USER, crate::window::GAME_BAR_KEY, "AutoGameModeEnabled").or_else(|| reg_number(HKEY_CURRENT_USER, crate::window::GAME_BAR_KEY, "AllowAutoGameMode")) {
        Some(0) => "false",
        None | Some(1) => "true",
        Some(_) => "null",
    }
}

/// Windows' own page for it: the switch stays the player's.
fn open_game_mode() {
    // SAFETY: strings of the program's own; nothing is kept.
    let r = unsafe { ShellExecuteW(None, w!("open"), w!("ms-settings:gaming-gamemode"), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    if (r.0 as isize) <= 32 {
        send(error("Windows did not open its Game Mode page: it is in Settings, Gaming."));
    }
}

// ---------------------------------------------------------------------------------------------
// The card's memory the last matches used

/// `cardMemory` for the page: what the engine wrote at the last match (`card-memory.txt`), or `null`.
/// `kind`: whether it goes by itself, or inside `init`.
pub(crate) fn card_memory(kind: bool) -> String {
    let text = fs::read_to_string(local_dir().join("hle").join("card-memory.txt")).unwrap_or_default();
    match card_memory_fields(&text) {
        Some(f) if kind => format!(r#"{{"kind":"cardMemory",{f}}}"#),
        Some(f) => format!("{{{f}}}"),
        None if kind => r#"{"kind":"cardMemory","peakMb":null}"#.to_owned(),
        None => "null".to_owned(),
    }
}

fn card_memory_fields(text: &str) -> Option<String> {
    let value = |name: &str| text.lines().filter_map(|l| l.split_once('=')).find(|(k, _)| k.trim() == name).map(|(_, v)| v.trim());
    let number = |name: &str| value(name).and_then(|v| v.parse::<u64>().ok()).filter(|n| *n > 0);
    let (peak, budget) = (number("peak_mb")?, number("budget_mb")?);
    let word = |name: &str| value(name).filter(|v| !v.is_empty() && v.len() <= 32).map_or("null".to_owned(), json_str);
    Some(format!(
        r#""peakMb":{peak},"budgetMb":{budget},"when":{},"settings":{{"Upscaler":{},"Resolution":{},"TextureDetail":{}}}"#,
        number("when").map_or("null".to_owned(), |w| w.to_string()),
        word("upscaler"),
        word("resolution"),
        word("texture_detail")
    ))
}

/// After a start of the game (the thread that waited for it): the card's memory as it is now, and, the
/// first time one goes well, the list of the game's files.
pub(crate) fn after_run(log: &Path, preload: bool) {
    if preload {
        return;
    }
    send(card_memory(true));
    if went_well(&end_of(log)) && keep_list_for_the_first_time() {
        title_files(false);
    }
}

/// The last 4 KB of a file.
fn end_of(path: &Path) -> String {
    let mut bytes = Vec::new();
    if let Ok(mut f) = File::open(path) {
        let len = f.metadata().map_or(0, |m| m.len());
        let _ = f.seek(SeekFrom::Start(len.saturating_sub(4096)));
        let _ = f.read_to_end(&mut bytes);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Whether a start's last line says the game ran five minutes or more and closed by itself:
/// `Ended after 00:12:03, the last program's exit code 0.`
fn went_well(end: &str) -> bool {
    let Some(rest) = end.lines().rev().find_map(|l| l.trim().strip_prefix("Ended after ")) else { return false };
    let Some((time, code)) = rest.split_once(", the last program's exit code ") else { return false };
    let minutes = time.split(':').take(2).try_fold(0u64, |sum, n| n.parse::<u64>().ok().map(|n| sum * 60 + n));
    minutes.is_some_and(|m| m >= 5) && code.trim_end_matches('.') == "0"
}

// ---------------------------------------------------------------------------------------------
// The game's files

/// The game's files as they were at a start that went well: names and sizes, never what is in them.
#[derive(Debug, Default, PartialEq)]
struct FileList {
    dir: String,
    when: u64,
    files: Vec<(String, u64)>,
}

impl FileList {
    fn read(text: &str) -> Option<FileList> {
        let mut l = FileList::default();
        for line in text.lines() {
            if let Some((size, name)) = line.split_once('\t') {
                l.files.push((name.to_owned(), size.parse().ok()?));
            } else if let Some(d) = line.strip_prefix("dir=") {
                l.dir = d.to_owned();
            } else if let Some(w) = line.strip_prefix("when=") {
                l.when = w.parse().ok()?;
            }
        }
        (!l.dir.is_empty() && !l.files.is_empty()).then_some(l)
    }

    fn text(&self) -> String {
        let mut t = format!("# The game's files at a start that went well: size and name (hle-launcher.exe).\ndir={}\nwhen={}\n", self.dir, self.when);
        for (name, size) in &self.files {
            t += &format!("{size}\t{name}\n");
        }
        t
    }

    /// The files of this list that are gone, and those of another size, among the ones there are `now`.
    fn against(&self, now: &[(String, u64)]) -> (Vec<String>, Vec<String>) {
        let there: HashMap<String, u64> = now.iter().map(|(n, s)| (n.to_lowercase(), *s)).collect();
        let (mut missing, mut changed) = (Vec::new(), Vec::new());
        for (name, size) in &self.files {
            match there.get(&name.to_lowercase()) {
                None => missing.push(name.clone()),
                Some(s) if s != size => changed.push(name.clone()),
                Some(_) => {}
            }
        }
        (missing, changed)
    }
}

fn list_file() -> PathBuf {
    local_dir().join("hle").join("title-files.txt")
}

/// The folder of the game the next start takes: its executable's, or the one above that holds the
/// game's manifest. `wait`: the first `-Facts` of this window may still be on its way.
pub(crate) fn game_dir(wait: Duration) -> Option<PathBuf> {
    let asked = Instant::now();
    let exe = loop {
        if let Some(exe) = lock(&GAME_EXE).clone() {
            break exe;
        }
        if asked.elapsed() >= wait {
            // Not said: the one picked by hand, if there is one.
            break PathBuf::from(choice(&settings(), "Exe"));
        }
        thread::sleep(Duration::from_millis(200));
    };
    if !exe.is_file() {
        return None;
    }
    let dir = exe.parent()?;
    let manifest = |d: &Path| d.join("MicrosoftGame.config").is_file();
    match dir.parent() {
        Some(above) if !manifest(dir) && manifest(above) => Some(above.to_path_buf()),
        _ => Some(dir.to_path_buf()),
    }
}

/// Every file under `dir`, by its name from there, and its size; not the mods, which the player changes.
/// An error when a folder cannot be read: half a list would call the rest missing.
fn files_in(dir: &Path) -> io::Result<Vec<(String, u64)>> {
    let mut out = Vec::new();
    let mut left = vec![(dir.to_path_buf(), String::new())];
    while let Some((at, name)) = left.pop() {
        for e in fs::read_dir(&at)? {
            let e = e?;
            let kind = e.file_type()?;
            let full = format!("{name}{}", e.file_name().to_string_lossy());
            if kind.is_dir() {
                if !full.eq_ignore_ascii_case("mods") {
                    left.push((e.path(), full + "\\"));
                }
            } else if kind.is_file() {
                out.push((full, e.metadata()?.len()));
            }
        }
    }
    out.sort();
    Ok(out)
}

/// One look at the files at a time.
static LOOKING: Mutex<()> = Mutex::new(());

/// Looks at the game's files against the list kept (`remember`: keeps a new list first), and tells the
/// page. Read only in the game's folder.
fn title_files(remember: bool) {
    let _one = lock(&LOOKING);
    let unknown = r#"{"kind":"titleFiles","known":false,"when":null,"missing":[],"changed":[],"count":0}"#;
    let Some(dir) = game_dir(Duration::from_secs(20)) else {
        if remember {
            send(error("The game was not found: show the launcher where it is first."));
        }
        return send(unknown.to_owned());
    };
    let files = match files_in(&dir) {
        Ok(f) => f,
        Err(e) => {
            send(error(&format!("The game's folder could not be read: {e}")));
            return send(unknown.to_owned());
        }
    };
    if remember && let Err(why) = keep_list(&dir, files.clone()) {
        send(error(&why));
    }
    let kept = fs::read_to_string(list_file()).ok().as_deref().and_then(FileList::read);
    // A list of another copy of the game says nothing of this one.
    let Some(kept) = kept.filter(|k| Path::new(&k.dir).as_os_str().eq_ignore_ascii_case(dir.as_os_str())) else {
        return send(unknown.to_owned());
    };
    let (missing, changed) = kept.against(&files);
    send(format!(
        r#"{{"kind":"titleFiles","known":true,"when":{},"missing":[{}],"changed":[{}],"count":{}}}"#,
        kept.when,
        json_list(&missing),
        json_list(&changed),
        kept.files.len()
    ));
}

fn keep_list(dir: &Path, files: Vec<(String, u64)>) -> Result<(), String> {
    if files.is_empty() {
        return Err("The game's folder is empty.".to_owned());
    }
    let list = FileList { dir: dir.to_string_lossy().into_owned(), when: now(), files };
    write_whole(&list_file(), &list.text()).map_err(|e| format!("The list of the game's files was not written: {e}"))
}

/// Keeps the list when there is none for this copy of the game; whether it did.
fn keep_list_for_the_first_time() -> bool {
    let Some(dir) = game_dir(Duration::ZERO) else { return false };
    let known = fs::read_to_string(list_file())
        .ok()
        .as_deref()
        .and_then(FileList::read)
        .is_some_and(|k| Path::new(&k.dir).as_os_str().eq_ignore_ascii_case(dir.as_os_str()));
    !known && files_in(&dir).is_ok_and(|f| keep_list(&dir, f).is_ok())
}

// ---------------------------------------------------------------------------------------------
// The caches: where they are, their room on the disk, the driver's part, another disk

/// What a first start writes, in MB on the disk, as measured on an RX 7900 XTX: the shaders' translations,
/// the pipelines (hundreds of thousands of small files, each taking 4 KB), and what AMD's driver keeps of
/// its own. The unpacked textures are not counted: the engine stops keeping them by itself when the
/// drive gets short.
const SHADERS_MB: u64 = 3300;
const PIPELINES_MB: u64 = 1000;
const DRIVER_MB: u64 = 3300;

/// Who says where the cache folder is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CacheBy {
    /// `HLE_CACHE_DIR`, in the extra settings: not moved from here.
    Named,
    /// Moved here by the player.
    Moved,
    /// The settings file, or nobody.
    Usual,
}

/// The cache folder as `launcher.ps1` finds it (`Get-CacheDir`): the extra settings', the one the player moved it
/// to (when its drive is here), the settings file's (a relative one from the file's own folder), else the usual
/// one. (Not `HLE_CACHE_DIR` in Windows' own environment: a start has none of it, `play.ps1`.)
fn pick_cache_dir(
    more: Option<String>,
    moved: Option<String>,
    file: Option<String>,
    usual: PathBuf,
    drive_there: impl Fn(&Path) -> bool,
) -> (PathBuf, CacheBy) {
    if let Some(d) = more {
        return (PathBuf::from(d), CacheBy::Named);
    }
    if let Some(d) = moved.map(PathBuf::from).filter(|d| drive_there(d)) {
        return (d, CacheBy::Moved);
    }
    (file.map_or(usual, PathBuf::from), CacheBy::Usual)
}

fn usual_cache_dir() -> PathBuf {
    local_dir().join("hle").join("cache")
}

fn cache_dir() -> (PathBuf, CacheBy) {
    let s = settings();
    // A relative one is in the settings file's own folder, as `play.ps1` takes it.
    let file = crate::window::config_file(&choice(&s, "Config")).and_then(|c| {
        let dir = crate::saves::toml_text(&fs::read_to_string(&c).ok()?, "cache_dir")?;
        Some(c.parent()?.join(dir).to_string_lossy().into_owned())
    });
    let more = more_value(&choice(&s, "More"), "HLE_CACHE_DIR").or_else(|| more_value(&choice(&s, "LabEngine"), "HLE_CACHE_DIR"));
    pick_cache_dir(more, care::kept("CacheDir"), file, usual_cache_dir(), drive_there)
}

/// Whether the drive of `path` is here now.
pub(crate) fn drive_there(path: &Path) -> bool {
    root_of(path).is_some_and(|r| r.exists())
}

/// The root of a path's drive (`D:\`).
fn root_of(path: &Path) -> Option<&Path> {
    path.ancestors().last().filter(|r| r.has_root())
}

/// The drive as Windows names it (`D:`), '' for a path that has none.
fn drive_of(path: &Path) -> String {
    root_of(path).map(|r| r.to_string_lossy().trim_end_matches('\\').to_ascii_uppercase()).unwrap_or_default()
}

/// The bytes free where `path` is, or will be (its nearest folder that is there).
pub(crate) fn free_bytes(path: &Path) -> Option<u64> {
    let there = path.ancestors().find(|p| p.is_dir())?;
    let dir = HSTRING::from(there.as_os_str());
    let mut free = 0u64;
    // SAFETY: a NUL-ended path and a number of ours.
    unsafe { GetDiskFreeSpaceExW(&dir, Some(&mut free), None, None) }.ok()?;
    Some(free)
}

/// The files AMD's driver keeps for the engine, and only those: they are named by the program
/// (`drivercache.rs`).
fn driver_files() -> Vec<(PathBuf, u64)> {
    let dir = local_dir().join("AMD").join("DxcCache");
    crate::drivercache::plan(&dir, &crate::drivercache::prefixes(crate::drivercache::ENGINE_EXE), u64::MAX).0
}

/// What the driver keeps for the engine, in bytes: on an AMD card its files; on an NVIDIA one the folder
/// Set it gave the engine. `None` where the driver keeps every program's together.
fn driver_bytes() -> Option<u64> {
    match crate::sysinfo::card().0 {
        0x1002 => Some(driver_files().iter().map(|f| f.1).sum()),
        crate::nvheap::NVIDIA => files_in(&crate::nvheap::cache_dir(&local_dir())).ok().map(|f| f.iter().map(|f| f.1).sum()),
        _ => None,
    }
}

/// `-DriverBytes <n>` for `launcher.ps1 -Caches` and `-EmptyCaches`, nothing when it is not known.
pub(crate) fn driver_args() -> Vec<String> {
    driver_bytes().map_or_else(Vec::new, |n| vec!["-DriverBytes".to_owned(), n.to_string()])
}

/// The part of the caches a message names, as the script knows it. Nothing said: the pipelines and the
/// shaders, as the button of before.
pub(crate) fn cache_part(said: &str) -> &'static str {
    match said.trim() {
        "pipelines" => "pipelines",
        "shaders" => "shaders",
        "textures" => "textures",
        "driver" => "driver",
        "all" => "all",
        _ => "",
    }
}

/// Empties what the driver keeps for the engine, when `part` says so (`driver`, or `all` where it can be
/// told apart): its files alone, never another program's.
pub(crate) fn empty_driver(part: &str) -> Result<(), String> {
    if !matches!(part, "driver" | "all") || (part == "all" && driver_bytes().is_none()) {
        return Ok(());
    }
    // (Also one an earlier window started: it is writing them.)
    if game_runs() {
        return Err("Not while the game runs: close it first.".to_owned());
    }
    crate::drivercache::stop();
    let failed = match crate::sysinfo::card().0 {
        0x1002 => driver_files().iter().filter(|(f, _)| fs::remove_file(f).is_err()).count(),
        crate::nvheap::NVIDIA => {
            let dir = crate::nvheap::cache_dir(&local_dir());
            if dir.is_dir() {
                let gone = fs::remove_dir_all(&dir).is_ok();
                // The driver writes in it as the player: it is made here again.
                let _ = fs::create_dir_all(&dir);
                usize::from(!gone)
            } else {
                0
            }
        }
        _ => return Err("This card's driver keeps every program's shaders together: they are not emptied from here.".to_owned()),
    };
    if failed == 0 { Ok(()) } else { Err("Not all of the driver's own was emptied: a program has it open.".to_owned()) }
}

/// What the next start still has to write, in MB.
fn needed_mb(pipelines: bool, shaders: bool, driver: bool) -> u64 {
    let part = |there: bool, mb: u64| if there { 0 } else { mb };
    // Without the library everything is asked of the driver again; with it, nothing is made.
    if pipelines { 0 } else { PIPELINES_MB + part(shaders, SHADERS_MB) + part(driver, DRIVER_MB) }
}

fn disk_room() -> String {
    let (dir, _) = cache_dir();
    let names = |d: PathBuf| fs::read_dir(d).into_iter().flatten().flatten();
    let pipelines = names(dir.join("pipelines")).any(|e| {
        e.file_name().to_string_lossy().starts_with("blobs-") && names(e.path()).next().is_some()
    });
    // (The translations are spread over 256 folders, all there once they are made.)
    let shaders = names(dir.join("shaders")).count() >= 200;
    // The driver's part counts only on the same drive, and only where its size is known (AMD's).
    let elsewhere = drive_of(&local_dir()) != drive_of(&dir) || crate::sysinfo::card().0 != 0x1002;
    let need = needed_mb(pipelines, shaders, elsewhere || !driver_files().is_empty());
    // Not known: nothing is asked of the player, and no number is shown.
    let free = free_bytes(&dir).map(|b| b >> 20);
    format!(
        r#"{{"kind":"diskRoom","drive":{},"freeMb":{},"needMb":{need},"enough":{}}}"#,
        json_str(&drive_of(&dir)),
        free.map_or("-1".to_owned(), |f| f.to_string()),
        free.is_none_or(|f| f >= need)
    )
}

/// The caches are on their way to another disk.
static MOVING: AtomicBool = AtomicBool::new(false);

/// They are there, and the old ones are being taken away: closed now, the rest goes at the next opening ([`tidy`]).
static CLEANING: AtomicBool = AtomicBool::new(false);

pub(crate) fn cleaning() -> bool {
    CLEANING.load(Ordering::Acquire)
}

/// What a move cut off half way left, of the caches or of Citrone, is being taken away ([`tidy`], `place::tidy`): a new
/// move would fill the same folder.
static TIDYING: AtomicBool = AtomicBool::new(false);

/// Why a move has to wait for that.
pub(crate) fn tidying() -> Option<&'static str> {
    TIDYING.load(Ordering::Acquire).then_some("Not now: what a move cut off half way left is being taken away. Try again in a moment.")
}

/// At the opening, once: the half copies the last moves left, and a backup of the saves cut off half way, are taken
/// away in the background, once the page is up with its words in its language.
pub(crate) fn tidy_all() {
    static DONE: AtomicBool = AtomicBool::new(false);
    // (The page may be loaded again while a move runs: what is there then is that move's.)
    if DONE.swap(true, Ordering::AcqRel) {
        return;
    }
    struct Done;
    impl Drop for Done {
        fn drop(&mut self) {
            TIDYING.store(false, Ordering::Release);
        }
    }
    let half = noted(HALF).is_some() || noted(OLD).is_some() || crate::place::half();
    TIDYING.store(half, Ordering::Release);
    thread::spawn(|| {
        let _done = Done;
        thread::sleep(Duration::from_secs(2));
        crate::saves::tidy(&crate::saves::backups(&local_dir()));
        crate::place::tidy();
        tidy();
    });
}

/// Why a start, an update or emptying the caches has to wait for this module's work; `None` when it has not.
pub(crate) fn holds() -> Option<&'static str> {
    if crate::place::moving() {
        return Some("Citrone is being moved: wait for it, or cancel it.");
    }
    MOVING.load(Ordering::Acquire).then_some("The caches are being moved: wait for it, or cancel it.")
}

/// The parts of the cache folder that are the engine's: nothing else in it is touched.
const CACHE_PARTS: [&str; 4] = ["pipelines", "shaders", "images", "dstorage"];
/// The folder a move of the caches is filling, and the one the last move took them from: kept until what is to go from
/// there is gone.
const HALF: &str = "CacheMoving";
const OLD: &str = "CacheOld";

fn noted(key: &str) -> Option<PathBuf> {
    care::kept(key).filter(|k| !k.is_empty()).map(PathBuf::from)
}

fn parts_in(dir: &Path) -> bool {
    CACHE_PARTS.iter().any(|p| fs::symlink_metadata(dir.join(p)).is_ok())
}

/// Takes the engine's parts out of a cache folder that is not in use, and the folder with nothing else in it; whether
/// none is left.
fn take_out(dir: &Path) -> bool {
    for part in CACHE_PARTS {
        let _ = fs::remove_dir_all(dir.join(part));
    }
    let _ = fs::remove_dir(dir);
    !parts_in(dir)
}
/// The folder made in the one the player picks.
const CACHE_NAME: &str = "citrone-cache";

/// Move to another disk: the player picks the folder, in Windows' own dialog.
fn cache_move() {
    if let Some(why) = move_waits() {
        return send(error(why));
    }
    if cache_dir().1 == CacheBy::Named {
        return send(error("The cache folder is set by HLE_CACHE_DIR: change it there."));
    }
    later_run(|hwnd| {
        if let Some(to) = care::ask_folder(hwnd, if crate::window::it() { "Dove tenere le cache" } else { "Where to keep the caches" }) {
            in_the_background(move || move_caches(&to));
        }
    });
}

fn move_waits() -> Option<&'static str> {
    if game_runs() {
        Some("Not while the game runs: close it first.")
    } else if crate::window::files_busy() {
        Some("Not now: the caches are being emptied, or an update is running.")
    } else {
        tidying().or_else(holds)
    }
}

/// Where the caches go for the folder picked, or why they cannot.
fn move_to(picked: &Path, from: &Path) -> Result<PathBuf, String> {
    let usual = usual_cache_dir();
    let to = if usual.parent().is_some_and(|p| same_path(p, picked)) { usual } else { picked.join(CACHE_NAME) };
    if same_path(&to, from) {
        return Err("The caches are there already.".to_owned());
    }
    if drive_of(&to) == drive_of(from) {
        return Err("That folder is on the disk where the caches are now: pick one on another disk.".to_owned());
    }
    if !stays(&to) {
        return Err("Pick a folder on a disk of this PC: not a USB stick, nor a network folder.".to_owned());
    }
    // The engine refuses a cache inside a copy of itself; and the game's folder is not ours to fill.
    if to.ancestors().any(|d| d.join(".hle-root").is_file()) {
        return Err("Not inside this program's own folder: pick another one.".to_owned());
    }
    if game_dir(Duration::ZERO).is_some_and(|g| to.ancestors().any(|d| same_path(d, &g))) {
        return Err("Not inside the game's folder: pick another one.".to_owned());
    }
    // What a move cut off half way (the PC turned off) left there is ours, as is the usual folder.
    let ours = same_path(&to, &usual_cache_dir()) || [HALF, OLD].iter().any(|k| noted(k).is_some_and(|d| same_path(&d, &to)));
    if !ours && fs::read_dir(&to).is_ok_and(|mut d| d.next().is_some()) {
        return Err(format!("There is already a folder named {CACHE_NAME} there with something in it: pick another one."));
    }
    Ok(to)
}

/// Whether `path` is on a disk that is always there: a stick or a network folder would be missing at some start.
pub(crate) fn stays(path: &Path) -> bool {
    let root = HSTRING::from(root_of(path).map(Path::as_os_str).unwrap_or_default());
    // SAFETY: a NUL-ended root path. 3: a fixed disk.
    unsafe { GetDriveTypeW(&root) == 3 }
}

pub(crate) fn same_path(a: &Path, b: &Path) -> bool {
    let plain = |p: &Path| p.to_string_lossy().trim_end_matches('\\').to_lowercase();
    plain(a) == plain(b)
}

const MOVE_JOB: &str = "cacheMove";
const MOVE_NAME: &str = "Moving the caches";

/// Copies the caches, checks the copy, has the next starts use it, and only then removes the old ones.
fn move_caches(picked: &Path) {
    let from = cache_dir().0;
    let to = match move_to(picked, &from) {
        Ok(to) => to,
        Err(why) => return send(error(&why)),
    };
    if MOVING.swap(true, Ordering::AcqRel) {
        return;
    }
    // Asked again with the mark up: a start looks at it before it begins. (`holds` says yes now.)
    let waits = if game_runs() {
        Some("Not while the game runs: close it first.")
    } else if crate::window::files_busy() {
        Some("Not now: the caches are being emptied, or an update is running.")
    } else {
        None
    };
    let how = match waits {
        Some(why) => Err(why.to_owned()),
        None => {
            care::job(MOVE_JOB, MOVE_NAME, None, "Counting what there is to move", true, false, false);
            care::keep(HALF, &to.to_string_lossy());
            if noted(OLD).is_some_and(|d| same_path(&d, &to)) {
                care::keep(OLD, "");
            }
            let mut said = Instant::now();
            let tell = |done: u64, all: u64, bytes: u64| {
                if said.elapsed() >= Duration::from_millis(300) {
                    said = Instant::now();
                    let percent = (done.saturating_mul(100) / all.max(1)).min(99) as u32;
                    care::job(MOVE_JOB, MOVE_NAME, Some(percent), &format!("{} copied", megabytes(bytes >> 20)), true, false, false);
                }
            };
            copy_caches(&from, &to, &|| care::cancelled(MOVE_JOB), tell)
        }
    };
    // (What could not be taken away again, its disk gone off or a file of it open, stays written down: `tidy`.)
    if how.is_ok() || (waits.is_none() && !parts_in(&to) && drive_there(&to)) {
        care::keep(HALF, "");
    }
    let (ok, text) = match how {
        Ok(copied) => {
            care::keep("CacheDir", &if same_path(&to, &usual_cache_dir()) { String::new() } else { to.to_string_lossy().into_owned() });
            // Used from there only if the next look finds it there: else the old ones are what counts.
            if same_path(&cache_dir().0, &to) {
                care::keep(OLD, &from.to_string_lossy());
                CLEANING.store(true, Ordering::Release);
                care::job(MOVE_JOB, MOVE_NAME, Some(99), "Removing the old ones", false, false, false);
                let all = copied.remove(&from);
                CLEANING.store(false, Ordering::Release);
                if all {
                    care::keep(OLD, "");
                    (true, "Moved: the next start uses them from there.")
                } else {
                    (true, "Moved. Some of the old files are still there: a program had them open.")
                }
            } else {
                copied.remove(&to);
                care::keep("CacheDir", &if same_path(&from, &usual_cache_dir()) { String::new() } else { from.to_string_lossy().into_owned() });
                (false, "Not moved: the new folder could not be kept.")
            }
        }
        Err(why) => {
            MOVING.store(false, Ordering::Release);
            care::job(MOVE_JOB, MOVE_NAME, None, &why, false, true, false);
            return;
        }
    };
    MOVING.store(false, Ordering::Release);
    care::job(MOVE_JOB, MOVE_NAME, ok.then_some(100), text, false, true, ok);
    send(crate::window::caches_now());
    send(disk_room());
}

/// What a move of the caches cut off (the window closed, the PC turned off) left: half of them in the new folder, the
/// caches being where they were; or, once they were moved, the rest of the old ones. Taken away at the next opening, or
/// at a later one while its disk is not here or a program has a file open.
fn tidy() {
    let used = cache_dir().0;
    if let Some(half) = noted(HALF) {
        // Never the folder in use, nor a folder that is not the one a move makes.
        let ours = half.file_name().is_some_and(|n| n == CACHE_NAME) && !same_path(&half, &used) && half.is_dir();
        let went = ours && take_out(&half);
        if went {
            send(error("The move of the caches was cut off: they are where they were, and its half copy was taken away."));
        }
        if drive_there(&half) && (went || !ours) {
            care::keep(HALF, "");
        }
    }
    // (In use again while the disk they were moved to is not here: they stay.)
    if let Some(old) = noted(OLD)
        && !same_path(&old, &used)
        && drive_there(&old)
        && !game_runs()
        && take_out(&old)
    {
        care::keep(OLD, "");
    }
}

/// What a move copied, by the names from the cache folder: the files, and the folders with their times.
#[derive(Default)]
struct Copied {
    files: Vec<(PathBuf, u64)>,
    dirs: Vec<(PathBuf, Option<SystemTime>)>,
}

impl Copied {
    /// What there is under `from`, the engine's parts only. A link is never followed, nor copied.
    fn list(from: &Path) -> io::Result<Copied> {
        let mut l = Copied::default();
        let mut left: Vec<PathBuf> = Vec::new();
        for p in CACHE_PARTS {
            if fs::symlink_metadata(from.join(p)).is_ok_and(|m| m.is_dir()) {
                left.push(PathBuf::from(p));
            }
        }
        while let Some(at) = left.pop() {
            l.dirs.push((at.clone(), fs::metadata(from.join(&at)).and_then(|m| m.modified()).ok()));
            for e in fs::read_dir(from.join(&at))? {
                let e = e?;
                let kind = e.file_type()?;
                if kind.is_dir() {
                    left.push(at.join(e.file_name()));
                } else if kind.is_file() {
                    l.files.push((at.join(e.file_name()), e.metadata()?.len()));
                }
            }
        }
        Ok(l)
    }

    /// Removes these files under `root`, then the folders left empty, and `root` when nothing is left in
    /// it; whether all went.
    fn remove(&self, root: &Path) -> bool {
        let mut all = true;
        for (f, _) in &self.files {
            all &= fs::remove_file(root.join(f)).is_ok() || !root.join(f).exists();
        }
        // The deepest first: a folder comes before the ones in it.
        for (d, _) in self.dirs.iter().rev() {
            all &= fs::remove_dir(root.join(d)).is_ok() || !root.join(d).exists();
        }
        let _ = fs::remove_dir(root);
        all
    }
}

/// Copies the engine's parts of `from` into `to`. On an error, or when `stop` says so, what was copied is
/// taken away again and `from` is as it was. `tell`: how far it is (done, all, bytes).
fn copy_caches(from: &Path, to: &Path, stop: &dyn Fn() -> bool, mut tell: impl FnMut(u64, u64, u64)) -> Result<Copied, String> {
    /// What a file costs beside its bytes: with hundreds of thousands of small ones, most of the time.
    const EACH: u64 = 64 << 10;
    let all = Copied::list(from).map_err(|e| format!("Not moved: the caches could not be read ({e})."))?;
    if all.dirs.is_empty() {
        return Err("There are no caches to move yet: the first start makes them.".to_owned());
    }
    let bytes: u64 = all.files.iter().map(|f| f.1).sum();
    // On the disk each file takes whole blocks of 4 KB; and a GB is left free.
    let room = bytes + all.files.len() as u64 * 4096 + (1 << 30);
    if free_bytes(to).is_some_and(|free| free < room) {
        return Err(format!("Not enough room there: the caches need {}.", megabytes(room >> 20)));
    }
    // An older copy there would be mixed with this one: it goes first (the caller made sure it is ours).
    for p in CACHE_PARTS {
        let old = to.join(p);
        if fs::symlink_metadata(&old).is_ok_and(|m| m.is_dir()) {
            fs::remove_dir_all(&old).map_err(|e| format!("Not moved: what is there already could not be removed ({e})."))?;
        }
    }
    let weight = bytes + all.files.len() as u64 * EACH;
    let (mut done, mut moved) = (0u64, 0u64);
    let mut copy = || -> io::Result<bool> {
        for (d, _) in &all.dirs {
            fs::create_dir_all(to.join(d))?;
        }
        let mut buf = vec![0u8; 4 << 20];
        for (f, len) in &all.files {
            let mut read = File::open(from.join(f))?;
            let mut write = OpenOptions::new().write(true).create_new(true).open(to.join(f))?;
            let mut wrote = 0u64;
            loop {
                if stop() {
                    return Ok(false);
                }
                let n = read.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                write.write_all(&buf[..n])?;
                wrote += n as u64;
                moved += n as u64;
                tell(done + wrote, weight, moved);
            }
            if wrote != *len {
                return Err(io::Error::other("a file changed while it was copied"));
            }
            if let Ok(t) = read.metadata().and_then(|m| m.modified()) {
                let _ = write.set_modified(t);
            }
            done += len + EACH;
        }
        // Which library is the newest is told by its folder's time: kept, the deepest first.
        for (d, time) in all.dirs.iter().rev() {
            if let Some(t) = time {
                /// `FILE_FLAG_BACKUP_SEMANTICS`: what opens a folder.
                const FOLDER: u32 = 0x0200_0000;
                let _ = OpenOptions::new().write(true).custom_flags(FOLDER).open(to.join(d)).and_then(|f| f.set_modified(*t));
            }
        }
        Ok(true)
    };
    let how = copy();
    match how {
        Ok(true) => Ok(all),
        Ok(false) => {
            all.remove(to);
            Err("Stopped: the caches are where they were.".to_owned())
        }
        Err(e) => {
            all.remove(to);
            Err(format!("Not moved, the caches are where they were: {e}."))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hle-launcher-pc-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_card_is_one_word_among_windows_own() {
        assert_eq!(with_gpu("", Some(2)), "GpuPreference=2;");
        assert_eq!(with_gpu("SwapEffectUpgradeEnable=1;", Some(2)), "GpuPreference=2;SwapEffectUpgradeEnable=1;");
        assert_eq!(with_gpu("GpuPreference=1;AppStatus=4;", Some(2)), "GpuPreference=2;AppStatus=4;");
        assert_eq!(with_gpu("GpuPreference=2;AppStatus=4;", None), "AppStatus=4;");
        assert_eq!(with_gpu("GpuPreference=2;", None), "");
        assert_eq!(with_gpu("GpuPreference=2;", Some(0)), "");
        assert_eq!([gpu_of(""), gpu_of("AppStatus=4;"), gpu_of("GpuPreference=1;"), gpu_of("A=1;GpuPreference=2;")], [0, 0, 1, 2]);
    }

    #[test]
    fn programs_in_the_way_are_said_once_and_the_rest_never() {
        let open: Vec<String> = ["explorer.exe", "discord.exe", "steam.exe", "nahimicsvc64.exe", "nahimicservice.exe", "secret.exe"].map(String::from).to_vec();
        let said = noise_items(&open);
        assert_eq!(said.matches("Nahimic").count(), 1);
        assert!(said.find("Steam").unwrap() < said.find("Discord").unwrap());
        assert!(!said.contains("explorer") && !said.contains("secret"));
        assert_eq!(noise_items(&[]), "");
        for (exe, _, level, what) in NOISE {
            assert_eq!(*exe, exe.to_ascii_lowercase());
            assert!(matches!(*level, "warn" | "note") && what.ends_with('.'), "{exe}");
        }
    }

    #[test]
    fn the_page_file_is_read_as_windows_writes_it() {
        assert_eq!(page_words(r"?:\pagefile.sys"), "Windows decides");
        assert_eq!(page_words(r"C:\pagefile.sys 0 0"), "C: Windows decides");
        assert_eq!(page_words(r"c:\pagefile.sys 0 0|D:\pagefile.sys 32768 49152"), "C: Windows decides; D: 32 GB, up to 48 GB");
        assert_eq!(page_words(r"D:\pagefile.sys 800 800"), "D: 800 MB");
        assert_eq!(page_words(""), "None");
        // Nothing else reaches an administrator's command line.
        for bad in [r#"C:\pagefile.sys" /f & calc"#, r"C:\pagefile.sys 1 2 3", r"C:\other.sys 0 0", r"C:\pagefile.sys a b", "", "è"] {
            assert_eq!(page_file(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_scripts_answers_are_read() {
        let j = r#"{"ram":"32 GB","pageGB":32,"maxGB":48,"canSet":true,"dir":"D:\\x"}"#;
        assert_eq!((json_number(j, "pageGB"), json_number(j, "maxGB"), json_number(j, "ram"), json_number(j, "no")), (Some(32), Some(48), None, None));
        facts_came(r#"{"pc":{"cards":["x"]},"exe":{"path":"D:\\Games\\A \"b\"\\game.exe","from":"x"}}"#);
        assert_eq!(lock(&GAME_EXE).clone(), Some(PathBuf::from("D:\\Games\\A \"b\"\\game.exe")));
        assert_eq!(more_value("A=1;hle_cache_dir = \"D:\\c\" ;B=2", "HLE_CACHE_DIR").as_deref(), Some(r"D:\c"));
        assert_eq!(more_value("HLE_CACHE_DIR=;B=2", "HLE_CACHE_DIR"), None);
    }

    #[test]
    fn the_cards_memory_is_said_with_its_choices() {
        let text = "peak_mb=11264\nbudget_mb=23552\nwhen=1798718880\nupscaler=native\nresolution=screen\ntexture_detail=full\n";
        assert_eq!(
            card_memory_fields(text).as_deref(),
            Some(r#""peakMb":11264,"budgetMb":23552,"when":1798718880,"settings":{"Upscaler":"native","Resolution":"screen","TextureDetail":"full"}"#)
        );
        assert!(card_memory_fields("peak_mb=5\nbudget_mb=9\n").unwrap().contains(r#""when":null,"settings":{"Upscaler":null"#));
        for bad in ["", "peak_mb=0\nbudget_mb=9\n", "peak_mb=x\nbudget_mb=9\n", "budget_mb=9\n"] {
            assert_eq!(card_memory_fields(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_match_that_went_well_ends_by_itself_after_five_minutes() {
        assert!(went_well("x\n\nEnded after 00:12:03, the last program's exit code 0.\n"));
        assert!(went_well("Ended after 01:00:03, the last program's exit code 0."));
        assert!(!went_well("Ended after 00:04:59, the last program's exit code 0."));
        assert!(!went_well("Ended after 00:12:03, the last program's exit code -1073741819."));
        assert!(!went_well("Ended after 00:12:03."));
        assert!(!went_well(""));
    }

    #[test]
    fn the_games_files_are_compared_by_name_and_size() {
        let dir = temp("files");
        fs::create_dir_all(dir.join("data").join("one")).unwrap();
        fs::create_dir_all(dir.join("mods")).unwrap();
        fs::write(dir.join("game.exe"), b"12345").unwrap();
        fs::write(dir.join("data").join("one").join("a.pak"), b"123").unwrap();
        fs::write(dir.join("mods").join("x.dll"), b"1").unwrap();
        let files = files_in(&dir).unwrap();
        assert_eq!(files, [(r"data\one\a.pak".to_owned(), 3), ("game.exe".to_owned(), 5)]);
        let list = FileList { dir: r"D:\Games\It".into(), when: 7, files };
        assert_eq!(FileList::read(&list.text()).as_ref(), Some(&list));
        assert_eq!(list.against(&list.files), (vec![], vec![]));
        assert_eq!(list.against(&[("GAME.EXE".to_owned(), 6)]), (vec![r"data\one\a.pak".to_owned()], vec!["game.exe".to_owned()]));
        assert_eq!(FileList::read(""), None);
        assert_eq!(FileList::read("dir=D:\\x\nwhen=1\nbig\ta\n"), None);
        assert!(files_in(&dir.join("gone")).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_cache_folder_is_found_as_the_script_finds_it() {
        let s = |v: &str| Some(v.to_owned());
        let usual = || PathBuf::from(r"C:\local\hle\cache");
        let pick = |more, moved, file| pick_cache_dir(more, moved, file, usual(), |d| !d.starts_with(r"X:\"));
        assert_eq!(pick(None, None, None), (usual(), CacheBy::Usual));
        assert_eq!(pick(None, None, s(r"E:\f")), (PathBuf::from(r"E:\f"), CacheBy::Usual));
        assert_eq!(pick(None, s(r"D:\m"), s(r"E:\f")), (PathBuf::from(r"D:\m"), CacheBy::Moved));
        // Its disk is not here now: as before it was moved.
        assert_eq!(pick(None, s(r"X:\m"), None), (usual(), CacheBy::Usual));
        assert_eq!(pick(s(r"X:\t"), s(r"D:\m"), None), (PathBuf::from(r"X:\t"), CacheBy::Named));
        assert_eq!(drive_of(Path::new(r"d:\a\b")), "D:");
        assert!(same_path(Path::new(r"D:\A\"), Path::new(r"d:\a")));
    }

    #[test]
    fn a_start_with_its_library_needs_no_more_room() {
        assert_eq!(needed_mb(true, true, true), 0);
        assert_eq!(needed_mb(true, false, false), 0);
        assert_eq!(needed_mb(false, true, true), PIPELINES_MB);
        assert_eq!(needed_mb(false, false, false), PIPELINES_MB + SHADERS_MB + DRIVER_MB);
    }

    #[test]
    fn the_caches_are_copied_whole_or_not_at_all() {
        let root = temp("move");
        let (from, to) = (root.join("from"), root.join("to").join(CACHE_NAME));
        let blobs = from.join("pipelines").join("blobs-1");
        fs::create_dir_all(&blobs).unwrap();
        fs::create_dir_all(from.join("shaders").join("00")).unwrap();
        fs::write(blobs.join("a"), b"one").unwrap();
        fs::write(from.join("shaders").join("00").join("b"), vec![7u8; 9000]).unwrap();
        fs::write(from.join("somebody-elses.txt"), b"x").unwrap();
        // Stopped: nothing of it stays there, the caches are untouched.
        assert!(copy_caches(&from, &to, &|| true, |_, _, _| {}).is_err());
        assert!(!to.exists() && blobs.join("a").is_file());
        let mut last = (0, 0, 0);
        let copied = copy_caches(&from, &to, &|| false, |d, a, b| last = (d, a, b)).unwrap_or_else(|e| panic!("{e}"));
        assert!(last.0 <= last.1 && last.2 == 9003, "{last:?}");
        assert_eq!(fs::read(to.join("pipelines").join("blobs-1").join("a")).unwrap(), b"one");
        assert_eq!(fs::read(to.join("shaders").join("00").join("b")).unwrap().len(), 9000);
        assert!(!to.join("somebody-elses.txt").exists());
        // The old ones go; what is not the engine's stays.
        assert!(copied.remove(&from));
        assert!(!from.join("pipelines").exists() && !from.join("shaders").exists());
        assert!(from.join("somebody-elses.txt").is_file());
        assert!(copy_caches(&from, &root.join("other"), &|| false, |_, _, _| {}).is_err(), "no caches there");
        // What a cut off move left goes whole, and nothing that is not the engine's.
        assert!(parts_in(&to) && take_out(&to) && !to.exists());
        assert!(take_out(&from) && from.join("somebody-elses.txt").is_file());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn only_the_parts_there_are_can_be_emptied() {
        assert_eq!([cache_part("driver"), cache_part(" pipelines "), cache_part("all"), cache_part(""), cache_part("x; y")], ["driver", "pipelines", "all", "", ""]);
    }

    /// `launcher.ps1 -Facts` says which choices another setting decides, and what the ones that need
    /// something come to; the folder the caches were moved to and their weights are in `-Caches`.
    #[test]
    fn the_script_says_what_is_forced_and_what_comes_of_it() {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("scripts").join("launcher.ps1");
        let root = temp("facts");
        let (local, moved) = (root.join("local"), root.join("moved"));
        fs::create_dir_all(local.join("hle")).unwrap();
        fs::create_dir_all(moved.join("shaders")).unwrap();
        fs::write(moved.join("shaders").join("a"), b"12345").unwrap();
        fs::write(local.join("hle").join("launcher-care.txt"), format!("CacheDir={}\r\n", moved.display())).unwrap();
        let run = |choices: &str, switches: &[&str]| -> Option<String> {
            let file = root.join("choices.ini");
            fs::write(&file, choices).unwrap();
            let mut c = crate::powershell();
            c.arg("-File").arg(&script).arg("-Settings").arg(&file).args(switches);
            for v in ["HLE_FSR_VERSION", "HLE_CACHE_DIR", "HLE_DLSS_PATH", "HLE_DRIVER_CACHE_WARM"] {
                c.env_remove(v);
            }
            c.env("LOCALAPPDATA", &local).env("HLE_LAUNCHER_VENDOR", "0x10de").env("HLE_LAUNCHER_RTX", "0");
            c.env("HLE_LAUNCHER_HDR", "0").env("HLE_LAUNCHER_RT", "1");
            let out = c.output().ok()?;
            assert!(out.status.success(), "{switches:?}: {}", String::from_utf8_lossy(&out.stderr));
            Some(String::from_utf8_lossy(&out.stdout).into_owned())
        };
        let Some(facts) = run("Fsr=off\r\nHdr=on\r\nAntiLag=on\r\nFrameGen=2x\r\nLabEngine=HLE_SHARPENING=0.5\r\nMore=hle_hud_scale=50%\r\n", &["-Facts"]) else {
            eprintln!("no powershell.exe here: not checked");
            return;
        };
        for want in [
            r#""HudScale":{"by":"HLE_HUD_SCALE","value":"50%"}"#,
            r#""Sharpening":{"by":"HLE_SHARPENING","value":"0.5"}"#,
            r#""Fsr":{"state":"off""#,
            r#""FrameGen":{"state":"blocked""#,
            r#""AntiLag":{"state":"blocked""#,
            r#""Hdr":{"state":"blocked""#,
            r#""Sharpening":{"state":"blocked""#,
            r#""NoRayTracing":{"state":"off""#,
        ] {
            assert!(facts.contains(want), "{want} not in {facts}");
        }
        let plain = run("", &["-Facts"]).expect("ran");
        assert!(plain.contains(r#""forced":{}"#), "{plain}");
        let caches = run("", &["-Caches", "-DriverBytes", "42"]).expect("ran");
        assert!(caches.contains(&format!(r#""dir":{}"#, crate::json_path(&moved))), "{caches}");
        assert!(caches.contains(r#""bytes":{"pipelines":0,"shaders":5,"driver":42,"textures":0},"canMove":true"#), "{caches}");
        let named = run("More=HLE_CACHE_DIR=D:\\named\r\n", &["-Caches"]).expect("ran");
        assert!(named.contains(r#""driver":null"#) && named.contains(r#""canMove":false"#) && named.contains(r"D:\\named"), "{named}");
        // What a start is given beside its choices, not in the line the window shows.
        let list = run("Fsr=quality\r\n", &["-ListSettings"]).expect("ran");
        assert!(list.contains(&format!("CACHE_DIR={}", moved.display())), "{list}");
        assert!(list.contains("CARD_MEMORY_NOTE=upscaler=quality;resolution=title;texture_detail=full"), "{list}");
        assert!(!run("Fsr=quality\r\n", &["-PrintArgs"]).expect("ran").contains("CARD_MEMORY_NOTE"));
        let _ = fs::remove_dir_all(&root);
    }
}
