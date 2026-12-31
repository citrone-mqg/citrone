//! The title's life cycle. A console title is never told it is closing:
//! quitting it or launching a new game first suspends it (its suspend
//! routines run, and it has a second to save) and then ends the process.
//! Closing the title's window does the same here; a new launch then starts
//! `hle` again, which waits for this process to be gone.
#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]
#![allow(clippy::too_many_arguments)]

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, LazyLock, Mutex};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, RECT, SetLastError, WPARAM,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
use windows_sys::Win32::UI::WindowsAndMessaging::{self as wm, HMENU};
use windows_sys::core::{PCSTR, PCWSTR};

use crate::{HleModule, hle_export};

type Routine = extern "system" fn(quiesced: u8, context: *mut c_void);

// Port of the constrained-before-quiesced delivery. A desktop host
// does not deliver the constrained notification on a title window close.
type Registration = (usize, Routine, usize);
struct Subscribers {
    entries: Vec<Registration>,
    running: Vec<(usize, ThreadId)>,
}
struct Notifications {
    subscribers: Mutex<Subscribers>,
    done: Condvar,
}
impl Notifications {
    const fn new() -> Self {
        Self { subscribers: Mutex::new(Subscribers { entries: Vec::new(), running: Vec::new() }), done: Condvar::new() }
    }

    fn register(&self, routine: Option<Routine>, context: *mut c_void, out: *mut usize) -> u32 {
        let Some(routine) = routine else { return ERROR_INVALID_PARAMETER };
        if out.is_null() { return ERROR_INVALID_PARAMETER; }
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut state = self.subscribers.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: the title provides room for its token; publish it before the callback can run.
        unsafe { out.write(id) };
        state.entries.push((id, routine, context as usize));
        0
    }

    fn unregister(&self, id: usize) {
        let me = std::thread::current().id();
        let mut state = self.subscribers.lock().unwrap_or_else(|e| e.into_inner());
        state.entries.retain(|entry| entry.0 != id);
        while state.running.iter().any(|t| t.0 == id && t.1 != me) {
            state = self.done.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn notify(&self) {
        let ids: Vec<_> = self.subscribers.lock().unwrap_or_else(|e| e.into_inner()).entries.iter().map(|e| e.0).collect();
        let me = std::thread::current().id();
        for id in ids {
            let mut state = self.subscribers.lock().unwrap_or_else(|e| e.into_inner());
            let Some((_, routine, context)) = state.entries.iter().find(|e| e.0 == id).copied() else { continue };
            state.running.push((id, me));
            drop(state);
            routine(1, context as *mut c_void);
            let mut state = self.subscribers.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(i) = state.running.iter().rposition(|v| *v == (id, me)) { state.running.swap_remove(i); }
            drop(state);
            self.done.notify_all();
        }
    }
}

static CONSTRAINED: Notifications = Notifications::new();
static ROUTINES: Notifications = Notifications::new();

fn constrain_then_suspend(constrained: &Notifications, suspend: &Notifications) {
    constrained.notify();
    suspend.notify();
}

#[cfg(test)]
mod suspend_tests {
    use super::*;

    #[test]
    fn constrain_precedes_quiesce_and_can_cancel_a_later_callback() {
        struct State { suspend: Notifications, cancel: usize, calls: Mutex<Vec<u8>> }
        extern "system" fn prepare(flag: u8, ctx: *mut c_void) {
            // SAFETY: these callbacks run on this test's thread while the state lives.
            let s = unsafe { &*ctx.cast::<State>() };
            s.calls.lock().unwrap().push(flag);
            s.suspend.unregister(s.cancel);
        }
        extern "system" fn save(flag: u8, ctx: *mut c_void) {
            // SAFETY: same caller-owned test context as `prepare`.
            unsafe { &*ctx.cast::<State>() }.calls.lock().unwrap().push(1 + flag);
        }
        let mut s = State { suspend: Notifications::new(), cancel: 0, calls: Default::default() };
        let ctx = std::ptr::from_mut(&mut s).cast();
        let constrained = Notifications::new();
        let mut id = 0;
        assert_eq!(constrained.register(Some(prepare), ctx, &mut id), 0);
        assert_eq!(s.suspend.register(Some(save), ctx, &mut s.cancel), 0);
        assert_eq!(s.suspend.register(Some(save), ctx, &mut id), 0);
        constrain_then_suspend(&constrained, &s.suspend);
        assert_eq!(*s.calls.lock().unwrap(), [1, 2]);
    }
}

/// How long the console lets suspend routines run before it ends the title.
const SUSPEND_DEADLINE: Duration = Duration::from_secs(1);

const ERROR_INVALID_PARAMETER: u32 = 87;

pub extern "system" fn RegisterAppStateChangeNotification(
    routine: Option<Routine>,
    context: *mut c_void,
    registration: *mut usize,
) -> u32 {
    ROUTINES.register(routine, context, registration)
}

pub extern "system" fn UnregisterAppStateChangeNotification(registration: usize) {
    ROUTINES.unregister(registration);
}

pub extern "system" fn RegisterAppConstrainedChangeNotification(
    routine: Option<Routine>, context: *mut c_void, registration: *mut usize,
) -> u32 {
    CONSTRAINED.register(routine, context, registration)
}

pub extern "system" fn UnregisterAppConstrainedChangeNotification(registration: usize) {
    CONSTRAINED.unregister(registration);
}

/// The window procedure each subclassed title window had before ours, keyed by
/// `hwnd as usize`. Kept in process-local storage rather than a Win32 window
/// property (`SetPropW`), because `SetPropW` allocates a global atom and fails
/// with `ERROR_NOT_ENOUGH_MEMORY` when the session's global atom table is
/// exhausted (#2155).
static TITLE_PROCS: LazyLock<Mutex<HashMap<usize, isize>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub extern "system" fn CreateWindowExW(
    ex_style: u32,
    class: PCWSTR,
    name: PCWSTR,
    style: u32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    parent: HWND,
    menu: HMENU,
    instance: HINSTANCE,
    param: *const c_void,
) -> HWND {
    let (x, y, width, height) = fit(parent, x, y, width, height);
    // SAFETY: the title's own arguments, forwarded (the size fitted).
    let hwnd = unsafe {
        wm::CreateWindowExW(
            ex_style, class, name, style, x, y, width, height, parent, menu, instance, param,
        )
    };
    hook(hwnd);
    name_window(hwnd, parent);
    hwnd
}

/// See [`CreateWindowExW`].
pub extern "system" fn CreateWindowExA(
    ex_style: u32,
    class: PCSTR,
    name: PCSTR,
    style: u32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    parent: HWND,
    menu: HMENU,
    instance: HINSTANCE,
    param: *const c_void,
) -> HWND {
    let (x, y, width, height) = fit(parent, x, y, width, height);
    // SAFETY: the title's own arguments, forwarded (the size fitted).
    let hwnd = unsafe {
        wm::CreateWindowExA(
            ex_style, class, name, style, x, y, width, height, parent, menu, instance, param,
        )
    };
    hook(hwnd);
    name_window(hwnd, parent);
    hwnd
}

/// A console title sizes its window to its render target (
/// the title: 3840x2160 on a Series X), which can exceed the host's screen.
/// A top-level window larger than the work area is shrunk to fit, keeping
/// its proportions, and centred; what it shows is scaled to it (the swap
/// chain stretches).
fn fit(parent: HWND, x: i32, y: i32, width: i32, height: i32) -> (i32, i32, i32, i32) {
    let mut area = RECT::default();
    // SAFETY: `area` receives the primary monitor's work area.
    let known =
        unsafe { wm::SystemParametersInfoW(wm::SPI_GETWORKAREA, 0, (&raw mut area).cast(), 0) };
    let fitted = fit_into(&area, width, height);
    if !parent.is_null() || known == 0 || fitted == (width, height) {
        return (x, y, width, height);
    }
    tracing::debug!(width, height, to = ?fitted, "title window: fitted to the screen");
    let (w, h) = fitted;
    let left = area.left + (area.right - area.left - w) / 2;
    let top = area.top + (area.bottom - area.top - h) / 2;
    (left, top, w, h)
}

/// `width` x `height` scaled down to fit `area`, or unchanged if it fits
/// (or is `CW_USEDEFAULT`).
fn fit_into(area: &RECT, width: i32, height: i32) -> (i32, i32) {
    let (aw, ah) = (area.right - area.left, area.bottom - area.top);
    if width <= 0 || height <= 0 || aw <= 0 || ah <= 0 || (width <= aw && height <= ah) {
        return (width, height);
    }
    let scale = f64::min(
        f64::from(aw) / f64::from(width),
        f64::from(ah) / f64::from(height),
    );
    (
        (f64::from(width) * scale) as i32,
        (f64::from(height) * scale) as i32,
    )
}

/// The title's own window goes by the program's name, not by the text the title gave it. Only a
/// top-level window that has a text: children and unnamed helper windows stay as they are.
fn name_window(hwnd: HWND, parent: HWND) {
    // SAFETY: a window this thread just created (or null, looked at first), and a constant text.
    unsafe {
        if !hwnd.is_null() && parent.is_null() && wm::GetWindowTextLengthW(hwnd) > 0 {
            wm::SetWindowTextW(hwnd, windows_sys::core::w!("Citrone"));
        }
    }
}

/// Puts our procedure in front of the title's.
fn hook(hwnd: HWND) {
    #[cfg(windows)]
    {
        hle_gpu::on_presenter_message(Some(super::gameinput::mouse::handle_window_message));
    }
    if hwnd.is_null() {
        return;
    }
    let ours = window_proc as *const () as isize;
    // SAFETY: a window this thread just created. The title's procedure is
    // recorded before installing `window_proc`, so every forwarded message
    // reaches it without relying on Win32 window properties (`SetPropW`).
    unsafe {
        let previous = wm::GetWindowLongPtrW(hwnd, wm::GWLP_WNDPROC);
        if previous == 0 || previous == ours {
            return;
        }
        TITLE_PROCS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(hwnd as usize, previous);
        SetLastError(0);
        let replaced = wm::SetWindowLongPtrW(hwnd, wm::GWLP_WNDPROC, ours);
        if replaced == 0 && GetLastError() != 0 {
            TITLE_PROCS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&(hwnd as usize));
            tracing::warn!(
                hwnd = hwnd as usize,
                error = %std::io::Error::last_os_error(),
                "title window: failed to install window procedure; leaving original intact"
            );
            return;
        }
        if replaced != 0 && replaced != previous && replaced != ours {
            TITLE_PROCS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(hwnd as usize, replaced);
        }
    }
    super::theme::apply(hwnd);
    detach_ime(hwnd);
}

/// Detaches the Windows IME from `hwnd` so CJK input methods (MS Pinyin,
/// Sogou, etc.) never pop up candidate boxes or intercept WASD/Shift keys
/// during gameplay. Opt out with `HLE_IME_DETACH=0`.
fn detach_ime(hwnd: HWND) {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let enabled = *ENABLED.get_or_init(|| {
        std::env::var("HLE_IME_DETACH").ok().as_deref().map(str::trim) != Some("0")
    });
    if !enabled || hwnd.is_null() {
        return;
    }
    #[link(name = "imm32")]
    unsafe extern "system" {
        fn ImmAssociateContextEx(hwnd: HWND, himc: *mut c_void, flags: u32) -> i32;
    }
    // SAFETY: `hwnd` is a valid window handle on this thread; passing a null
    // HIMC with flags=0 detaches the IME only from this window.
    unsafe {
        let _ = ImmAssociateContextEx(hwnd, std::ptr::null_mut(), 0);
    }
}

extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // A user close (close button, Alt+F4, window or taskbar menu); a
    // console title never sees one, nor a WM_CLOSE from it.
    if message == wm::WM_SYSCOMMAND && wparam & 0xFFF0 == wm::SC_CLOSE as usize {
        end_title("window closed", Box::new(|| {}));
        return 0;
    }
    // Alt or F10 puts a window into menu mode: the system runs a modal menu
    // loop on the thread that owns the window, which is the title's. The
    // title then stops (no frames, no input) until a key ends the loop, and
    // nothing shows it, since the window has no menu bar;
    // the title aborts itself about half a minute later. A console has no window
    // menu. The mouse still opens it from the title bar.
    if message == wm::WM_SYSCOMMAND && wparam & 0xFFF0 == wm::SC_KEYMENU as usize {
        return 0;
    }
    // Alt+Enter is the layer's (a console title has no such key): the
    // window the picture is shown in becomes a borderless one over its
    // monitor, or goes back.
    if message == wm::WM_SETTINGCHANGE {
        super::theme::apply_for_setting(hwnd, lparam);
    }
    if message == wm::WM_SETFOCUS {
        detach_ime(hwnd);
    }
    if hle_gpu::alt_enter(hwnd, message, wparam, lparam) {
        return 0;
    }
    if super::gameinput::mouse::handle_window_message(hwnd, message, wparam, lparam) {
        // DefWindowProc asks the parent first and honors its cursor only on TRUE.
        return isize::from(message == wm::WM_SETCURSOR);
    }
    let title = {
        let mut procs = TITLE_PROCS.lock().unwrap_or_else(|e| e.into_inner());
        if message == wm::WM_NCDESTROY {
            procs.remove(&(hwnd as usize))
        } else {
            procs.get(&(hwnd as usize)).copied()
        }
    };
    // SAFETY: `title` is the procedure or Win32 ANSI/Unicode call-proc token
    // saved by `hook`. Fall back to `DefWindowProcW` if absent rather than
    // calling `CallWindowProcW(NULL, ...)`.
    unsafe {
        match title.filter(|&p| p != 0) {
            Some(proc) => {
                let proc = std::mem::transmute::<isize, wm::WNDPROC>(proc);
                wm::CallWindowProcW(proc, hwnd, message, wparam, lparam)
            }
            None => wm::DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
}

static ENDING: AtomicBool = AtomicBool::new(false);

/// Whether final shutdown has started, including the title's suspend callbacks.
pub fn title_ending() -> bool {
    #[cfg(test)]
    if ENDING_HERE.get() {
        return true;
    }
    ENDING.load(Ordering::Acquire)
}

#[cfg(test)]
thread_local! {
    /// [`title_ending`] as a test has it on its own thread: the others run beside it.
    pub(crate) static ENDING_HERE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the end writes the compiled pipelines still queued ([`end`]), the card in the middle of
/// the picture saying so.
static SAVING: AtomicBool = AtomicBool::new(false);

/// How long the card has said what Alt+F4 does before a press is taken at its word
/// ([`Asked::again`]): the time to read it.
const READ_IN: Duration = Duration::from_secs(2);

/// Presses closer to one another than this are keys hammered, not one more.
const APART: Duration = Duration::from_millis(600);

/// The requests to end after the first ([`end_title`]).
static ASKED: Mutex<Asked> = Mutex::new(Asked { last: None, said: None });

struct Asked {
    /// When the last one [`hear_alt_f4`] heard came.
    last: Option<Instant>,
    /// Since when the card says what Alt+F4 does now.
    said: Option<Instant>,
}

/// What one more request to end does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Again {
    Nothing,
    /// The card says what Alt+F4 does now.
    Say,
    /// The end waits no longer for what is still to be written.
    End,
}

impl Asked {
    /// A request at `now` with the end begun; `saving`: it writes the pipelines still queued;
    /// `keys`: Alt+F4 as [`hear_alt_f4`] hears it.
    ///
    /// The first of these loses nothing: a game that does not close at once is asked again, before
    /// a word of the card is read (2026-12-30: 3.2 s after the first, with 44,114 left to write).
    /// It makes the card say what Alt+F4 does now. That ends it, once the card has said so for
    /// [`READ_IN`] and unless it comes with the press before it ([`APART`]). What the window
    /// passes on never does, nor counts as a press: its thread may stand in the title's suspend
    /// routine and hand on seconds later what was asked before the card said a word.
    fn again(&mut self, now: Instant, saving: bool, keys: bool) -> Again {
        let since = |at: Instant| now.saturating_duration_since(at);
        let apart = self.last.is_none_or(|at| since(at) >= APART);
        if keys {
            self.last = Some(now);
        }
        match self.said {
            _ if !saving => Again::Nothing,
            None => {
                self.said = Some(now);
                Again::Say
            }
            Some(at) if keys && apart && since(at) >= READ_IN => Again::End,
            Some(_) => Again::Nothing,
        }
    }
}

/// One more request to end, with the end begun: what [`Asked::again`] answers.
fn asked_again(why: &'static str, keys: bool) {
    let again =
        ASKED.lock().unwrap_or_else(|e| e.into_inner()).again(Instant::now(), SAVING.load(Ordering::Acquire), keys);
    match again {
        Again::Nothing => {}
        Again::Say => {
            tracing::info!("title: asked to end once more ({why}): nothing is left out, the card says what Alt+F4 does now");
            hle_gpu::pipeline::say_end_now();
        }
        Again::End => {
            tracing::info!("title: asked to end once more ({why}): what is still to be written is left");
            hle_gpu::pipeline::end_now();
        }
    }
}

/// Suspends the title as the console does when it ends it, runs `then`
/// (once), then ends the process. Returns at once; what a later call does
/// while the pipelines are written: [`Asked::again`].
pub(crate) fn end_title(why: &'static str, then: Box<dyn FnOnce() + Send>) {
    if ENDING.swap(true, Ordering::SeqCst) {
        return asked_again(why, false);
    }
    tracing::info!("title: constraining then suspending ({why})");
    // Whoever comes first (the routines or the deadline) runs `then`; the
    // other waits for it, so the process never ends halfway through.
    let then = std::sync::Arc::new(Mutex::new(Some(then)));
    let finish = move |how: &str| {
        let mut then = then.lock().unwrap_or_else(|e| e.into_inner());
        tracing::info!("title: ending ({how})");
        if let Some(then) = then.take() {
            then();
        }
        end();
    };
    let late = finish.clone();
    // Not on the calling thread: titles hand the suspend to their window
    // thread and wait for it inside the routine.
    std::thread::spawn(move || {
        hle_tracy::thread_name("hle: title suspend routines");
        super::placement::title_thread();
        constrain_then_suspend(&CONSTRAINED, &ROUTINES);
        finish("suspended");
    });
    std::thread::spawn(move || {
        std::thread::sleep(SUSPEND_DEADLINE);
        late("did not finish suspending in time");
    });
}

/// Set in the environment of a relaunched `hle`: an inherited handle
/// of the process it replaces.
const RELAUNCHED_FROM: &str = "HLE_RELAUNCHED_FROM";

/// Starts `hle` again with `args` (after the title has suspended); the
/// new process waits until this one has ended.
pub(crate) fn relaunch(args: Vec<std::ffi::OsString>) {
    let spawned = std::env::current_exe().and_then(|exe| {
        let mut command = std::process::Command::new(exe);
        command.args(&args);
        spawn_after_us(command)
    });
    match spawned {
        Ok(child) => {
            RELAUNCHED.store(true, Ordering::Release);
            tracing::info!(pid = child.id(), ?args, "relaunch: started");
        }
        Err(e) => tracing::warn!(%e, "relaunch: failed, the title just ends"),
    }
}

/// Starts `command`, a `hle` that waits (30 s at most,
/// [`wait_for_previous`]) until this process has ended before it reads
/// anything of the title's or the layer's. Nothing is started if the
/// handle it would wait on cannot be made: a new run that did not wait
/// could read the files this one is still writing.
pub(crate) fn spawn_after_us(command: std::process::Command) -> std::io::Result<std::process::Child> {
    use windows_sys::Win32::Foundation::{CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE};
    let own = || {
        let mut me: HANDLE = std::ptr::null_mut();
        // SAFETY: an inheritable duplicate of our own process handle.
        let made = unsafe {
            DuplicateHandle(GetCurrentProcess(), GetCurrentProcess(), GetCurrentProcess(), &mut me, 0, 1, DUPLICATE_SAME_ACCESS)
        };
        if made == 0 { Err(std::io::Error::last_os_error()) } else { Ok(me as usize) }
    };
    // SAFETY: the duplicate made above, which no child holds.
    spawn_after(command, own, |me| unsafe {
        CloseHandle(me as HANDLE);
    })
}

/// [`spawn_after_us`] with the handle's making (`own`) and closing
/// (`close`, for a child that could not be started) given. A
/// [`RELAUNCHED_FROM`] this process inherited is not passed on: it names a
/// handle of the run before this one.
fn spawn_after(
    mut command: std::process::Command,
    own: impl FnOnce() -> std::io::Result<usize>,
    close: impl FnOnce(usize),
) -> std::io::Result<std::process::Child> {
    command.env_remove(RELAUNCHED_FROM);
    let me = own()?;
    command.env(RELAUNCHED_FROM, me.to_string());
    let child = command.spawn();
    if child.is_err() {
        close(me);
    }
    child
}

#[cfg(test)]
mod spawn_tests {
    use super::{RELAUNCHED_FROM, spawn_after};

    /// A command that leaves `marker` behind if it runs, with what it saw
    /// of [`RELAUNCHED_FROM`].
    fn marking(marker: &std::path::Path) -> std::process::Command {
        let mut command = std::process::Command::new("cmd");
        // Raw: cmd reads its own quoting, not the escapes `arg` writes.
        std::os::windows::process::CommandExt::raw_arg(&mut command, format!("/c echo [%{RELAUNCHED_FROM}%]> \"{}\"", marker.display()));
        command
    }

    fn marker(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("hle-spawn-{name}-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    #[test]
    fn no_run_is_started_when_the_handle_it_waits_on_cannot_be_made() {
        let path = marker("refused");
        let mut closed = false;
        let spawned = spawn_after(marking(&path), || Err(std::io::Error::from_raw_os_error(8)), |_| closed = true);
        assert_eq!(spawned.err().and_then(|e| e.raw_os_error()), Some(8));
        assert!(!closed, "nothing was made, so nothing is closed");
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(!path.exists(), "a child ran without the handle");
    }

    #[test]
    fn a_started_run_is_given_this_run_s_handle_and_not_an_inherited_one() {
        let path = marker("started");
        let mut command = marking(&path);
        command.env(RELAUNCHED_FROM, "999");
        let mut child = spawn_after(command, || Ok(1234), |_| panic!("the child started")).expect("spawn");
        assert!(child.wait().expect("wait").success());
        let seen = std::fs::read_to_string(&path).expect("marker");
        let _ = std::fs::remove_file(&path);
        assert_eq!(seen.trim(), "[1234]");
    }

    #[test]
    fn the_handle_is_closed_when_the_run_cannot_be_started() {
        let mut closed = None;
        let command = std::process::Command::new("hle-no-such-program-to-start");
        assert!(spawn_after(command, || Ok(77), |me| closed = Some(me)).is_err());
        assert_eq!(closed, Some(77));
    }
}

/// In a relaunched `hle`: waits (30 s at most) for the process it
/// replaces to be gone, so the two never share the title's files.
pub fn wait_for_previous() {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::Threading::WaitForSingleObject;
    let Some(handle) = std::env::var(RELAUNCHED_FROM)
        .ok()
        .and_then(|h| h.parse::<usize>().ok())
    else {
        return;
    };
    // SAFETY: removing our own variable before any other thread reads it.
    unsafe { std::env::remove_var(RELAUNCHED_FROM) };
    let handle = handle as HANDLE;
    // SAFETY: the inherited process handle the previous process gave us.
    unsafe {
        WaitForSingleObject(handle, 30_000);
        CloseHandle(handle);
    }
}

/// Whether a new run waits for this one's end ([`relaunch`]).
static RELAUNCHED: AtomicBool = AtomicBool::new(false);

/// How long the end of a run waits at most for the compiled pipelines still to be written
/// (`hle_gpu::pipeline::save_pipeline_cache_at_close`): `HLE_CLOSE_SAVE_S` in seconds (120 unless
/// set, 600 at most), and never over 20 with a new run waiting for this one, which it does for 30
/// ([`wait_for_previous`]).
fn close_save(value: Option<&str>, relaunched: bool) -> Duration {
    let asked = value.and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(120).min(600);
    Duration::from_secs(if relaunched { asked.min(20) } else { asked })
}

#[cfg(test)]
mod close_save_tests {
    use super::*;

    #[test]
    fn a_game_asked_to_close_again_loses_nothing_before_the_card_has_said_so() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut asked = Asked { last: None, said: None };
        // While the title is still being suspended nothing is written yet.
        assert_eq!(asked.again(at(50), false, false), Again::Nothing);
        // Quit, and Quit once more 3.2 s later, as on 2026-12-30.
        assert_eq!(asked.again(at(3_200), true, false), Again::Say);
        // Once more before the card can be read.
        assert_eq!(asked.again(at(4_400), true, true), Again::Nothing);
        // Hammered, for as long as one likes.
        for ms in (4_500..=14_500).step_by(100) {
            assert_eq!(asked.again(at(ms), true, true), Again::Nothing, "{ms} ms");
        }
        // Once more, on its own.
        assert_eq!(asked.again(at(15_300), true, true), Again::End);
    }

    #[test]
    fn a_window_closed_again_and_again_loses_nothing() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut asked = Asked { last: None, said: None };
        let said = [1_000, 4_000, 8_000, 20_000].map(|ms| asked.again(at(ms), true, false));
        assert_eq!(said, [Again::Say, Again::Nothing, Again::Nothing, Again::Nothing]);
        // One press that comes both ways, the window's first: it still ends it.
        assert_eq!(asked.again(at(30_000), true, false), Again::Nothing);
        assert_eq!(asked.again(at(30_005), true, true), Again::End);
    }

    #[test]
    fn alt_f4_pressed_in_another_program_is_not_the_games() {
        // The press that closed the game, still down, then let go.
        let mut keys = AltF4 { down: true, front: false };
        assert!(!keys.pressed(true, true));
        assert!(!keys.pressed(false, true));
        // Pressed in the game: once, however long it is held.
        assert!(keys.pressed(true, true));
        assert!(!keys.pressed(true, true));
        assert!(!keys.pressed(false, true));
        // It closes another window, and the game comes back in front with the keys down.
        assert!(!keys.pressed(false, false));
        assert!(!keys.pressed(true, false));
        assert!(!keys.pressed(true, true));
        assert!(!keys.pressed(false, true));
        // The same, all of it between two looks.
        assert!(!keys.pressed(false, false));
        assert!(!keys.pressed(true, true));
        // Let go, and pressed in the game.
        assert!(!keys.pressed(false, true));
        assert!(keys.pressed(true, true));
    }

    #[test]
    fn asked_once_a_second_the_game_closes_as_soon_as_the_card_can_be_read() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut asked = Asked { last: None, said: None };
        let said = [1_000, 2_000, 2_900, 3_900].map(|ms| asked.again(at(ms), true, true));
        assert_eq!(said, [Again::Say, Again::Nothing, Again::Nothing, Again::End]);
    }

    #[test]
    fn the_end_waits_for_the_pipelines_but_never_past_the_new_run() {
        assert_eq!(close_save(None, false), Duration::from_secs(120));
        assert_eq!(close_save(Some(" 2 "), false), Duration::from_secs(2));
        assert_eq!(close_save(Some("0"), false), Duration::ZERO);
        assert_eq!(close_save(Some("many"), false), Duration::from_secs(120));
        assert_eq!(close_save(Some("5000"), false), Duration::from_secs(600));
        assert_eq!(close_save(None, true), Duration::from_secs(20));
        assert_eq!(close_save(Some("2"), true), Duration::from_secs(2));
    }
}

/// Alt+F4 as the last look found it ([`hear_alt_f4`]).
struct AltF4 {
    down: bool,
    front: bool,
}

impl AltF4 {
    /// Whether it has been pressed for the game since the last look: the keys `down` and not then,
    /// the game in `front` now and then. Pressed in another program it closes that one, and the
    /// game can be back in front with the keys still down, or all of it between two looks.
    fn pressed(&mut self, down: bool, front: bool) -> bool {
        let last = std::mem::replace(self, Self { down, front });
        down && !last.down && front && last.front
    }
}

/// Hears Alt+F4 while the end writes what is left: the card offers it ([`Asked::again`]), and the
/// window's own thread may stand in the title's suspend routine and pass nothing on
/// ([`window_proc`]).
fn hear_alt_f4() {
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_F4, VK_MENU};

    // SAFETY: plain queries.
    let down = || unsafe { GetAsyncKeyState(i32::from(VK_MENU)) < 0 && GetAsyncKeyState(i32::from(VK_F4)) < 0 };
    let front = || {
        let mut process = 0;
        // SAFETY: plain queries; no window in front gives process 0.
        unsafe {
            wm::GetWindowThreadProcessId(wm::GetForegroundWindow(), &mut process);
            process == GetCurrentProcessId()
        }
    };
    let _ = std::thread::Builder::new().name("hle-end-keys".into()).spawn(move || {
        // The press that closed the game may still be down: it is not one more.
        let mut keys = AltF4 { down: true, front: false };
        loop {
            if keys.pressed(down(), front()) {
                asked_again("Alt+F4", true);
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    });
}

fn end() {
    // Release any stiff DualSense triggers and stop pad rumble before terminating.
    super::gameinput::shutdown();
    super::xgamesave::finish();
    // Compiled host pipelines kept for the next run.
    let relaunched = RELAUNCHED.load(Ordering::Acquire);
    let most = close_save(std::env::var("HLE_CLOSE_SAVE_S").ok().as_deref(), relaunched);
    SAVING.store(true, Ordering::Release);
    hle_gpu::pipeline::end_window(most, relaunched);
    hear_alt_f4();
    hle_gpu::pipeline::save_pipeline_cache_at_close(most);
    // SAFETY: ends this process, as the console ends a suspended title.
    unsafe { TerminateProcess(GetCurrentProcess(), 0) };
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "lifecycle",
        dlls: &[
            "api-ms-win-core-psm-appnotify-*",
            "ext-ms-win-rtcore-ntuser-window-*",
        ],
        exports: vec![
            hle_export!(RegisterAppStateChangeNotification),
            hle_export!(UnregisterAppStateChangeNotification),
            hle_export!(RegisterAppConstrainedChangeNotification),
            hle_export!(UnregisterAppConstrainedChangeNotification),
            hle_export!(CreateWindowExW),
            hle_export!(CreateWindowExA),
        ],
    }
}

#[cfg(test)]
mod wndproc_tests {
    use super::*;
    use std::ffi::CString;
    use windows_sys::Win32::Graphics::Gdi::{
        BeginPaint, EndPaint, GetUpdateRect, InvalidateRect, PAINTSTRUCT,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleA;
    use windows_sys::core::w;

    const CUSTOM_MSG: u32 = wm::WM_APP + 0x42;
    static PAINT_COUNT: AtomicUsize = AtomicUsize::new(0);
    static CUSTOM_COUNT: AtomicUsize = AtomicUsize::new(0);

    extern "system" fn ansi_title_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if message == wm::WM_PAINT {
            PAINT_COUNT.fetch_add(1, Ordering::SeqCst);
            let mut ps = PAINTSTRUCT::default();
            // SAFETY: valid HWND inside WM_PAINT.
            unsafe {
                BeginPaint(hwnd, &mut ps);
                EndPaint(hwnd, &ps);
            }
            return 0;
        }
        if message == CUSTOM_MSG {
            CUSTOM_COUNT.fetch_add(1, Ordering::SeqCst);
            return 0x1234;
        }
        // SAFETY: forwarding unhandled messages to the ANSI default procedure.
        unsafe { wm::DefWindowProcA(hwnd, message, wparam, lparam) }
    }

    #[test]
    fn subclassed_ansi_window_forwards_paint_and_cleans_up_without_window_props() {
        PAINT_COUNT.store(0, Ordering::SeqCst);
        CUSTOM_COUNT.store(0, Ordering::SeqCst);

        let class_name = CString::new(format!("hle_lifecycle_test_{}", std::process::id())).unwrap();
        // SAFETY: registering a temporary ANSI window class for this test process.
        let instance = unsafe { GetModuleHandleA(std::ptr::null()) };
        let wc = wm::WNDCLASSA {
            lpfnWndProc: Some(ansi_title_proc),
            hInstance: instance,
            lpszClassName: class_name.as_ptr().cast(),
            ..Default::default()
        };
        let atom = unsafe { wm::RegisterClassA(&wc) };
        assert_ne!(atom, 0, "RegisterClassA failed: {}", std::io::Error::last_os_error());

        // CreateWindowExA hooks the window via `hook(hwnd)` and produces a
        // Win32 ANSI->Unicode call-proc handle from `GetWindowLongPtrW`.
        let hwnd = CreateWindowExA(
            0,
            class_name.as_ptr().cast(),
            c"hle-test".as_ptr().cast(),
            wm::WS_OVERLAPPEDWINDOW,
            0,
            0,
            64,
            64,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        );
        assert!(!hwnd.is_null(), "CreateWindowExA failed: {}", std::io::Error::last_os_error());

        // Must not depend on `SetPropW(hwnd, L"hle.wndproc", ...)`.
        // SAFETY: querying property on a live HWND we own.
        assert!(unsafe { wm::GetPropW(hwnd, w!("hle.wndproc")) }.is_null());

        // Invalidate and dispatch WM_PAINT: must reach `ansi_title_proc` and
        // clear the pending update region.
        // SAFETY: valid HWND we own.
        unsafe {
            InvalidateRect(hwnd, std::ptr::null(), 0);
            wm::SendMessageW(hwnd, wm::WM_PAINT, 0, 0);
        }
        assert_eq!(PAINT_COUNT.load(Ordering::SeqCst), 1);
        let mut rect = RECT::default();
        // SAFETY: valid HWND we own.
        assert_eq!(unsafe { GetUpdateRect(hwnd, &mut rect, 0) }, 0, "update region must be validated");

        // Custom message reaches the original ANSI procedure.
        // SAFETY: valid HWND we own.
        assert_eq!(unsafe { wm::SendMessageW(hwnd, CUSTOM_MSG, 0, 0) }, 0x1234);
        assert_eq!(CUSTOM_COUNT.load(Ordering::SeqCst), 1);

        // Hooking the same window a second time must be a no-op (no recursion).
        hook(hwnd);
        // SAFETY: valid HWND we own.
        assert_eq!(unsafe { wm::SendMessageW(hwnd, CUSTOM_MSG, 0, 0) }, 0x1234);
        assert_eq!(CUSTOM_COUNT.load(Ordering::SeqCst), 2);

        // Destroying the window removes its entry on WM_NCDESTROY.
        // SAFETY: valid HWND we own.
        assert_ne!(unsafe { wm::DestroyWindow(hwnd) }, 0);
        assert!(
            !TITLE_PROCS.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&(hwnd as usize)),
            "WM_NCDESTROY must remove the TITLE_PROCS entry"
        );

        // SAFETY: unregistering our test class after its window is destroyed.
        unsafe { wm::UnregisterClassA(class_name.as_ptr().cast(), instance) };
    }
}
