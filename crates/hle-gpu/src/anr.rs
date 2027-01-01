//! Apex Neural Rendering's frame generation: the fifth of [`crate::dlssfg`]'s generators, through its native SDK
//! (`anr.dll`, C ABI 1.0, as of SDK 0.2.1).
//!
//! Nothing of Apex's is part of the layer, nor handed out with it: the folder `HLE_ANR_PATH` names holds the SDK's `bin`
//! as its maker gives it, got from Apex by the player (the launcher's Get Apex's frame generation). Without the
//! variable nothing is loaded, and neither the menu nor the log names it.
//!
//! One context is made for the run ([`prepare`]), on the host device; a feature for each picture size and format. The
//! generation is recorded on [`crate::dlssfg`]'s list, and the pictures are paced and shown by it as any generator's:
//! the SDK's own presenter and pacer are not used.

use std::ffi::{CStr, CString, c_char, c_void};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

/// The most frames generated to one of the title's (3x). The library offers up to five; each costs the card as much
/// again, and the title's own frames pay for it (an RTX 3060 in play: 18 of them a second at 5x, 16 at 6x, 22 at 2x).
const MOST: u32 = 2;
/// `ANR_MAKE_VERSION(1, 0, 0)`.
const API_VERSION: u32 = 1 << 22;
const BACKEND_D3D12: i32 = 1;
const FEATURE_FG: i32 = 3;
const RESOURCE_D3D12_TEXTURE: i32 = 1;
const TRANSFER_SRGB: i32 = 1;
const TRANSFER_PQ: i32 = 2;
const TRANSFER_SCRGB: i32 = 3;
const QUALITY_QUALITY: i32 = 3;
const FLAG_IS_HDR: u32 = 1;
const FLAG_MV_LOW_RES: u32 = 1 << 1;
const FLAG_MV_JITTERED: u32 = 1 << 2;
const FLAG_DEPTH_INVERTED: u32 = 1 << 3;
const INIT_PROFILING: u32 = 1;
const LOG_WARN: i32 = 2;

/// The generations between two log lines of the card's time.
const SAID_EVERY: u64 = 600;

/// `AnrResource`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Resource {
    kind: i32,
    format: u32,
    handle: *mut c_void,
    handle_u64: u64,
    view_u64: u64,
    width: u32,
    height: u32,
    mip: u32,
    layer: u32,
    state: u32,
    aspect: u32,
    buffer_size: u64,
}

impl Resource {
    const NONE: Resource = Resource {
        kind: 0,
        format: 0,
        handle: std::ptr::null_mut(),
        handle_u64: 0,
        view_u64: 0,
        width: 0,
        height: 0,
        mip: 0,
        layer: 0,
        state: 0,
        aspect: 0,
        buffer_size: 0,
    };

    fn texture(resource: &ID3D12Resource, state: D3D12_RESOURCE_STATES) -> Resource {
        Resource { kind: RESOURCE_D3D12_TEXTURE, handle: resource.as_raw(), state: state.0 as u32, ..Resource::NONE }
    }
}

/// `AnrInitDesc`.
#[repr(C)]
struct InitDesc {
    size: u32,
    next: *const c_void,
    api_version: u32,
    backend: i32,
    app_id: u64,
    app_name: *const c_char,
    /// The assets' folders and tables: null is beside `anr.dll`.
    paths: [*const c_char; 8],
    log_level: i32,
    log: Option<unsafe extern "C" fn(i32, *const c_char, *mut c_void)>,
    log_user: *mut c_void,
    device: *mut c_void,
    vulkan: [*mut c_void; 5],
    vk_instance_extensions: *const c_void,
    vk_instance_extension_count: u32,
    vk_device_extensions: *const c_void,
    vk_device_extension_count: u32,
    vk_flags: u32,
    flags: u32,
}

/// `AnrFeatureCaps`.
#[repr(C)]
struct Caps {
    size: u32,
    next: *mut c_void,
    feature: i32,
    supported: u32,
    max_generated: u32,
    flip_metering: [u32; 2],
    scale: [f32; 2],
    vendor: u32,
    device: u32,
    gpu_name: [c_char; 128],
    architecture: [c_char; 64],
    path: [c_char; 64],
    reason: [c_char; 256],
}

/// `AnrCreateFeatureDesc`, its `AnrSrCreateParams` and `AnrFgCreateParams` in place.
#[repr(C)]
struct CreateDesc {
    size: u32,
    next: *const c_void,
    feature: i32,
    list: *mut c_void,
    render: [u32; 2],
    output: [u32; 2],
    quality: i32,
    flags: u32,
    model: *const c_char,
    program_path: *const c_char,
    execution_path: *const c_char,
    sr_planes: [f32; 2],
    fg_format: u32,
    fg_transfer: i32,
    fg_nits_per_unit: f32,
    fg_most: u32,
    fg_no_scene_cut: u32,
    fg_cut_degrees: f32,
    fg_hudless_check: u32,
    fg_model_size: i32,
}

/// `AnrFeatureInfo`.
#[repr(C)]
struct Info {
    size: u32,
    next: *mut c_void,
    feature: i32,
    render: [u32; 2],
    output: [u32; 2],
    memory: u64,
    evaluations: u64,
    gpu_ms: f64,
    bridge: u32,
    model: [c_char; 64],
    path: [c_char; 64],
    precision: [c_char; 16],
}

/// `AnrFgEvalDesc`.
#[repr(C)]
struct EvalDesc {
    size: u32,
    next: *const c_void,
    backbuffer: Resource,
    depth: Resource,
    vectors: Resource,
    output: Resource,
    hudless: Resource,
    ui: Resource,
    output_real: Resource,
    output_disable: Resource,
    backbuffer_offset: [u32; 2],
    hudless_offset: [u32; 2],
    depth_rect: [u32; 4],
    vectors_rect: [u32; 4],
    count: u32,
    index: u32,
    t: f32,
    frame_id: u64,
    vectors_scale: [f32; 2],
    jitter: [f32; 2],
    near: f32,
    far: f32,
    transfer: i32,
    hdr: u32,
    depth_inverted: u32,
    depth_infinite: u32,
    vectors_jittered: u32,
    invert: [u32; 2],
    reset: u32,
    use_backbuffer_hud: u32,
    has_matrices: u32,
    clip_to_earlier: [[f32; 4]; 4],
    earlier_to_clip: [[f32; 4]; 4],
    has_basis: u32,
    right: [f32; 3],
    up: [f32; 3],
    forward: [f32; 3],
    disabled: *mut u32,
}

type Plain = usize;
type Init = unsafe extern "C" fn(*const InitDesc, *mut *mut c_void) -> i32;
type QueryCaps = unsafe extern "C" fn(*mut c_void, i32, *mut Caps) -> i32;
type Create = unsafe extern "C" fn(*mut c_void, *const CreateDesc, *mut *mut c_void) -> i32;
type Destroy = unsafe extern "C" fn(*mut c_void, *mut c_void) -> i32;
type GetInfo = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut Info) -> i32;
type Evaluate = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *const EvalDesc) -> i32;
type LastError = unsafe extern "C" fn(*mut c_void) -> *const c_char;
type GetInterface = unsafe extern "C" fn(u32, *mut Table) -> i32;

/// `AnrInterface`: the ones not called here are kept as numbers.
#[repr(C)]
#[derive(Clone, Copy)]
struct Table {
    size: u32,
    version: u32,
    get_version: Plain,
    result_string: Plain,
    last_error: Option<LastError>,
    vulkan_extensions: Plain,
    init: Option<Init>,
    shutdown: Plain,
    query_caps: Option<QueryCaps>,
    optimal_settings: Plain,
    create: Option<Create>,
    destroy: Option<Destroy>,
    info: Option<GetInfo>,
    evaluate_sr: Plain,
    evaluate_rr: Plain,
    evaluate_fg: Option<Evaluate>,
    rest: [Plain; 16],
}

// As the C compiler lays the SDK's headers out (MSVC x64, SDK 0.2.1).
const _: () = {
    use std::mem::{offset_of, size_of};
    assert!(size_of::<Resource>() == 64);
    assert!(size_of::<InitDesc>() == 216);
    assert!(offset_of!(InitDesc, log_level) == 104);
    assert!(offset_of!(InitDesc, device) == 128);
    assert!(offset_of!(InitDesc, flags) == 208);
    assert!(size_of::<Caps>() == 568);
    assert!(offset_of!(Caps, gpu_name) == 52);
    assert!(offset_of!(Caps, reason) == 308);
    assert!(size_of::<CreateDesc>() == 120);
    assert!(offset_of!(CreateDesc, model) == 56);
    assert!(offset_of!(CreateDesc, fg_format) == 88);
    assert!(size_of::<Info>() == 216);
    assert!(offset_of!(Info, gpu_ms) == 56);
    assert!(offset_of!(Info, path) == 132);
    assert!(size_of::<EvalDesc>() == 840);
    assert!(offset_of!(EvalDesc, hudless) == 272);
    assert!(offset_of!(EvalDesc, count) == 576);
    assert!(offset_of!(EvalDesc, frame_id) == 592);
    assert!(offset_of!(EvalDesc, transfer) == 624);
    assert!(offset_of!(EvalDesc, clip_to_earlier) == 664);
    assert!(offset_of!(EvalDesc, disabled) == 832);
    assert!(size_of::<Table>() == 248);
    assert!(offset_of!(Table, evaluate_fg) == 112);
};

/// The functions called, and the run's context.
struct Api {
    context: usize,
    last_error: LastError,
    create: Create,
    destroy: Destroy,
    info: GetInfo,
    evaluate: Evaluate,
    most: u32,
    said: String,
}

static API: OnceLock<Result<Api, String>> = OnceLock::new();

/// One call into the library at a time.
static CALLS: Mutex<()> = Mutex::new(());

fn held() -> std::sync::MutexGuard<'static, ()> {
    CALLS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The folder `HLE_ANR_PATH` names; none: the generator is not spoken of at all.
fn folder() -> Option<&'static str> {
    static FOLDER: OnceLock<Option<String>> = OnceLock::new();
    FOLDER
        .get_or_init(|| {
            let named = std::env::var("HLE_ANR_PATH").ok()?;
            let named = named.trim().trim_matches('"').trim_end_matches(['\\', '/']);
            (!named.is_empty()).then(|| named.to_owned())
        })
        .as_deref()
}

/// Whether this run was told where Apex's files are.
pub fn named() -> bool {
    folder().is_some()
}

/// The library's text in a field of `N` characters.
fn field(text: &[c_char]) -> String {
    let bytes: Vec<u8> = text.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn result_text(result: i32) -> &'static str {
    match result {
        0 => "success",
        -1 => "fail",
        -2 => "invalid argument",
        -3 => "invalid handle",
        -4 => "not initialized",
        -5 => "unsupported version",
        -6 => "feature not supported",
        -7 => "no program for this card",
        -8 => "unsupported format",
        -9 => "unsupported resolution",
        -10 => "out of memory",
        -11 => "device lost",
        -12 => "backend error",
        -13 => "internal error",
        _ => "unknown result",
    }
}

/// What a call that returned `result` says, with the library's own words.
fn failure(what: &str, result: i32, last_error: LastError, context: usize) -> String {
    // SAFETY: the library's export, with its context or null; a terminated string it keeps.
    let words = unsafe {
        let text = last_error(context as *mut c_void);
        if text.is_null() { String::new() } else { CStr::from_ptr(text).to_string_lossy().into_owned() }
    };
    format!("{what} returned {result} ({}): {words}", result_text(result))
}

/// The library's own log lines, in the run's.
unsafe extern "C" fn log_line(level: i32, message: *const c_char, _: *mut c_void) {
    if message.is_null() {
        return;
    }
    // SAFETY: a terminated string, live through the call.
    let message = unsafe { CStr::from_ptr(message) }.to_string_lossy();
    if level <= LOG_WARN {
        tracing::warn!("ANR: {message}");
    } else {
        tracing::info!("ANR: {message}");
    }
}

/// Loads the library and makes its context, once. Ok: the most frames it generates to one of the title's.
pub(crate) fn prepare() -> Result<u32, String> {
    API.get_or_init(load).as_ref().map(|api| api.most).map_err(Clone::clone)
}

/// The line that says which card and path the library found.
pub(crate) fn said() -> Option<&'static str> {
    API.get()?.as_ref().ok().map(|api| api.said.as_str())
}

fn load() -> Result<Api, String> {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};
    let folder = folder().ok_or("HLE_ANR_PATH unset")?;
    let host = crate::host::host().ok_or("no host D3D12 device")?;
    let path = std::path::Path::new(folder).join("anr.dll");
    if !path.is_file() {
        return Err(format!("no {} (HLE_ANR_PATH names the SDK's bin folder)", path.display()));
    }
    crate::slfg::signed(&path).map_err(|code| format!("{} is not validly signed ({code:#x})", path.display()))?;
    let wide: Vec<u16> = path.display().to_string().encode_utf16().chain(Some(0)).collect();
    // SAFETY: a terminated path; the altered search finds what the library loads from its own folder.
    let module = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
    if module.is_null() {
        return Err(format!("{} could not be loaded", path.display()));
    }
    // SAFETY: a loaded module and a terminated name; the export has this signature (`anr.h`).
    let get: GetInterface = unsafe {
        let export = GetProcAddress(module, c"anrGetInterface".as_ptr().cast()).ok_or("anr.dll has no anrGetInterface")?;
        std::mem::transmute(export)
    };
    // SAFETY: numbers and optional functions, all zero.
    let mut table: Table = unsafe { std::mem::zeroed() };
    table.size = size_of::<Table>() as u32;
    // SAFETY: fills a table of the size it is told.
    let result = unsafe { get(API_VERSION, &mut table) };
    if result != 0 {
        return Err(format!("anrGetInterface returned {result} ({})", result_text(result)));
    }
    let (Some(last_error), Some(init), Some(query), Some(create), Some(destroy), Some(info), Some(evaluate)) = (
        table.last_error,
        table.init,
        table.query_caps,
        table.create,
        table.destroy,
        table.info,
        table.evaluate_fg,
    ) else {
        return Err("anr.dll's table lacks a function".to_owned());
    };
    let assets = CString::new(folder).map_err(|_| "HLE_ANR_PATH holds a zero".to_owned())?;
    let mut paths = [std::ptr::null(); 8];
    paths[0] = assets.as_ptr();
    let desc = InitDesc {
        size: size_of::<InitDesc>() as u32,
        next: std::ptr::null(),
        api_version: API_VERSION,
        backend: BACKEND_D3D12,
        app_id: 0,
        app_name: std::ptr::null(),
        paths,
        log_level: LOG_WARN,
        log: Some(log_line),
        log_user: std::ptr::null_mut(),
        device: host.device.as_raw(),
        vulkan: [std::ptr::null_mut(); 5],
        vk_instance_extensions: std::ptr::null(),
        vk_instance_extension_count: 0,
        vk_device_extensions: std::ptr::null(),
        vk_device_extension_count: 0,
        vk_flags: 0,
        flags: INIT_PROFILING,
    };
    let _held = held();
    let mut context = std::ptr::null_mut();
    // SAFETY: a filled description, its strings and device live through the call; the context is never shut down.
    let result = unsafe { init(&desc, &mut context) };
    if result != 0 || context.is_null() {
        return Err(failure("anrInit", result, last_error, 0));
    }
    // SAFETY: numbers and characters, all zero.
    let mut caps: Caps = unsafe { std::mem::zeroed() };
    caps.size = size_of::<Caps>() as u32;
    // SAFETY: a live context; fills the structure of the size it is told.
    let result = unsafe { query(context, FEATURE_FG, &mut caps) };
    if result != 0 {
        return Err(failure("anrQueryCapabilities", result, last_error, context as usize));
    }
    if caps.supported == 0 {
        return Err(format!("not on this card: {}", field(&caps.reason)));
    }
    Ok(Api {
        context: context as usize,
        last_error,
        create,
        destroy,
        info,
        evaluate,
        most: caps.max_generated.clamp(1, MOST),
        said: format!("{} ({}), path {}", field(&caps.gpu_name), field(&caps.architecture), field(&caps.path)),
    })
}

/// How a picture's numbers stand for light. The swap chain's ten-bit format is used both ways, so it goes by its colour
/// space ([`crate::hdr`]).
fn transfer(format: DXGI_FORMAT, hdr10: bool) -> i32 {
    match format {
        DXGI_FORMAT_R16G16B16A16_FLOAT => TRANSFER_SCRGB,
        DXGI_FORMAT_R10G10B10A2_UNORM | DXGI_FORMAT_R10G10B10A2_TYPELESS if hdr10 => TRANSFER_PQ,
        _ => TRANSFER_SRGB,
    }
}

/// What one generation is given: as [`crate::mvfg::Frame`], with the camera.
pub(crate) struct Frame<'a> {
    /// Our copies of the frame's depth and motion vectors, in the state of a shader's read outside the pixel stage.
    pub depth: &'a ID3D12Resource,
    pub vectors: &'a ID3D12Resource,
    /// The title's picture, and it without the interface, in the same state; and the generated ones' textures, in the
    /// state of unordered access. Each is left as it was.
    pub picture: &'a ID3D12Resource,
    pub hudless: Option<&'a ID3D12Resource>,
    pub outputs: &'a [ID3D12Resource],
    /// The parts of the depth and of the motion vectors in use; the vectors' scale and the jitter, as the title gives
    /// them to its upscaler.
    pub render: [u32; 2],
    pub vectors_size: [u32; 2],
    pub vectors_scale: [f32; 2],
    pub jitter: [f32; 2],
    pub near: f32,
    pub far: f32,
    pub depth_inverted: bool,
    pub vectors_jittered: bool,
    pub reset: bool,
    /// Rows, a vector to their left.
    pub clip_to_earlier: [[f32; 4]; 4],
    pub earlier_to_clip: [[f32; 4]; 4],
    pub right: [f32; 3],
    pub up: [f32; 3],
    pub forward: [f32; 3],
}

/// A feature: for pictures of one size and format.
pub(crate) struct Context {
    handle: usize,
    format: DXGI_FORMAT,
    hdr10: bool,
    frames: AtomicU64,
    cuts: AtomicU64,
}

impl Drop for Context {
    fn drop(&mut self) {
        let Some(Ok(api)) = API.get() else { return };
        let _held = held();
        // SAFETY: a feature of the live context; every list of ours that evaluated it has run (`crate::dlssfg` retires
        // it behind them).
        let result = unsafe { (api.destroy)(api.context as *mut c_void, self.handle as *mut c_void) };
        if result != 0 {
            tracing::warn!("ANR frame generation: the feature could not be released ({})", result_text(result));
        }
    }
}

impl Context {
    pub(crate) fn make(
        list: &ID3D12GraphicsCommandList,
        size: [u32; 2],
        format: DXGI_FORMAT,
        depth_inverted: bool,
        vectors_jittered: bool,
        vectors_at_output: bool,
    ) -> Result<Context, String> {
        let api = API.get_or_init(load).as_ref().map_err(Clone::clone)?;
        let hdr10 = crate::hdr::hdr_active();
        let transfer = transfer(format, hdr10);
        let mut flags = 0;
        for (on, flag) in [
            (transfer != TRANSFER_SRGB, FLAG_IS_HDR),
            (!vectors_at_output, FLAG_MV_LOW_RES),
            (vectors_jittered, FLAG_MV_JITTERED),
            (depth_inverted, FLAG_DEPTH_INVERTED),
        ] {
            if on {
                flags |= flag;
            }
        }
        let desc = CreateDesc {
            size: size_of::<CreateDesc>() as u32,
            next: std::ptr::null(),
            feature: FEATURE_FG,
            list: list.as_raw(),
            render: [0, 0],
            output: size,
            quality: QUALITY_QUALITY,
            flags,
            model: std::ptr::null(),
            program_path: std::ptr::null(),
            execution_path: std::ptr::null(),
            sr_planes: [0.1, 10000.0],
            fg_format: format.0 as u32,
            fg_transfer: transfer,
            fg_nits_per_unit: 80.0,
            fg_most: api.most,
            fg_no_scene_cut: 0,
            fg_cut_degrees: 45.0,
            fg_hudless_check: 0,
            fg_model_size: 0,
        };
        let _held = held();
        let mut handle = std::ptr::null_mut();
        // SAFETY: a live context, an open list of ours and a filled description.
        let result = unsafe { (api.create)(api.context as *mut c_void, &desc, &mut handle) };
        if result != 0 || handle.is_null() {
            return Err(failure("anrCreateFeature", result, api.last_error, api.context));
        }
        Ok(Context { handle: handle as usize, format, hdr10, frames: AtomicU64::new(0), cuts: AtomicU64::new(0) })
    }

    /// Records the generation of `f.outputs.len()` frames between the frame before and `f`'s on `list`, at even steps;
    /// Err: what failed.
    pub(crate) fn generate(&self, list: &ID3D12GraphicsCommandList, f: &Frame) -> Result<(), String> {
        let Some(Ok(api)) = API.get() else { return Err("no library".to_owned()) };
        let read = |r| Resource::texture(r, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE);
        let transfer = transfer(self.format, self.hdr10);
        let scale = |v: f32| if v == 0.0 { 1.0 } else { v };
        let frame_id = self.frames.fetch_add(1, Relaxed) + 1;
        let count = f.outputs.len() as u32;
        let mut cut = 0;
        let _held = held();
        for (index, output) in (1..).zip(f.outputs) {
            let desc = EvalDesc {
                size: size_of::<EvalDesc>() as u32,
                next: std::ptr::null(),
                backbuffer: read(f.picture),
                depth: read(f.depth),
                vectors: read(f.vectors),
                output: Resource::texture(output, D3D12_RESOURCE_STATE_UNORDERED_ACCESS),
                hudless: f.hudless.map_or(Resource::NONE, read),
                ui: Resource::NONE,
                output_real: Resource::NONE,
                output_disable: Resource::NONE,
                backbuffer_offset: [0, 0],
                hudless_offset: [0, 0],
                depth_rect: [0, 0, f.render[0], f.render[1]],
                vectors_rect: [0, 0, f.vectors_size[0], f.vectors_size[1]],
                count,
                index,
                t: 0.0,
                frame_id,
                vectors_scale: f.vectors_scale.map(scale),
                jitter: f.jitter,
                near: f.near,
                far: f.far,
                transfer,
                hdr: u32::from(transfer != TRANSFER_SRGB),
                depth_inverted: u32::from(f.depth_inverted),
                depth_infinite: 0,
                vectors_jittered: u32::from(f.vectors_jittered),
                invert: [0, 0],
                reset: u32::from(f.reset),
                use_backbuffer_hud: 0,
                has_matrices: 1,
                clip_to_earlier: f.clip_to_earlier,
                earlier_to_clip: f.earlier_to_clip,
                has_basis: 1,
                right: f.right,
                up: f.up,
                forward: f.forward,
                disabled: &mut cut,
            };
            // SAFETY: a live context and feature, an open list of ours, textures in the states said that
            // `crate::dlssfg` keeps until the list has run.
            let result = unsafe {
                (api.evaluate)(api.context as *mut c_void, self.handle as *mut c_void, list.as_raw(), &desc)
            };
            if result != 0 {
                return Err(failure("anrEvaluateFg", result, api.last_error, api.context));
            }
        }
        if cut != 0 {
            self.cuts.fetch_add(1, Relaxed);
        }
        if frame_id == 60 || frame_id.is_multiple_of(SAID_EVERY) {
            tracing::info!("ANR frame generation: {}", self.report(api));
        }
        Ok(())
    }

    /// The path that runs and what it costs the card, in the library's own figures.
    fn report(&self, api: &Api) -> String {
        // SAFETY: numbers and characters, all zero.
        let mut info: Info = unsafe { std::mem::zeroed() };
        info.size = size_of::<Info>() as u32;
        // SAFETY: a live context and feature; fills the structure of the size it is told.
        let result = unsafe { (api.info)(api.context as *mut c_void, self.handle as *mut c_void, &mut info) };
        if result != 0 {
            return format!("no figures ({})", result_text(result));
        }
        format!(
            "{:.2} ms of the card (median, by ANR), {} MB, model {}, path {} {}{}; {} frames of the title, {} without \
             generation (reset or cut)",
            info.gpu_ms,
            info.memory >> 20,
            field(&info.model),
            field(&info.path),
            field(&info.precision),
            if info.bridge != 0 { ", through Vulkan" } else { "" },
            self.frames.load(Relaxed),
            self.cuts.load(Relaxed),
        )
    }
}

#[cfg(test)]
#[path = "anr_tests.rs"]
mod tests;
