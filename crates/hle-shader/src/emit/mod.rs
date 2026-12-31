//! DXIL emission (decision 0003, step 3): a console vertex, pixel, compute
//! or mesh shader as a PC DXIL container (SM 6.6) that host D3D12 accepts.
//! Compute shaders keep the console's thread-group size; one that depends
//! on the lane layout (cross-lane operations) declares the console's wave
//! size (`WaveSize`), so the host device must support it.
//!
//! What the host binds for a translated shader ([`HostShader`]):
//!
//! * **User data** at `b0, space 0` (32-bit root constants or a constant
//!   buffer, per stage): dword `index` holds a root parameter's value, as
//!   [`UserData`] lists. A root-constant dword is the constant. A view
//!   table (CBV/SRV/UAV) is the byte offset of its list in
//!   `t<`[`SLOT_TABLES`]`>` times 8 (below); a sampler table is the byte
//!   offset of its first descriptor in its heap, the descriptor index times
//!   16 (the console's descriptor size). The code adds offsets in the
//!   console's units (32 bytes a view descriptor, 16 a sampler). The heap
//!   bases of dynamic resources are 0 and not listed.
//! * **Descriptors** through SM 6.6 `ResourceDescriptorHeap[]` and
//!   `SamplerDescriptorHeap[]`. The root signature needs
//!   `CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED` and `SAMPLER_HEAP_DIRECTLY_INDEXED`.
//!   - A view descriptor loaded through a root parameter of type `Table` is
//!     the view at the heap slot the host wrote in dword (address / 32) of
//!     the raw buffer `t<`[`SLOT_TABLES`]`>` in [`ROOT_CBV_SPACE`] (listed
//!     in [`HostShader::root_srvs`]): the stage's lists of host view slots,
//!     one per view table.
//!   - A table's constant view is no descriptor of its own: the dword of
//!     its list says where its constants lie, in the raw view of the title
//!     memory the card reads in place ([`heap_view_slot`], by offset:
//!     [`CONSTANTS_IN_HEAP`]) or at the start of a raw view the host made
//!     for them, and the scalar loads of the console code read raw bytes
//!     there.
//!   - A sampler descriptor through a table, and any descriptor through the
//!     heap itself (root types `ResourceHeap`, `SamplerHeap`: an index the
//!     program computes), is at the index the console address gives: the
//!     host heaps keep the title's order for the title's own slots. A
//!     computed view index is clamped to [`view_title_limit`], the null
//!     slot that ends the title's slots in the host heap.
//! * **Immediate samplers** as static samplers `s<n>, space 0`, `n` the
//!   position in [`HostShader::samplers`] (the console sampler words) and
//!   [`HostShader::static_samplers`] (the same decoded into a D3D12 static
//!   sampler description). Comparison sampling: an
//!   immediate sampler it uses has a comparison filter there (bit 0x80);
//!   a heap sampler it uses must be a comparison sampler on the host.
//! * **Root CBVs and root SRVs** (raw buffers) as root descriptors
//!   `b<i>` / `t<i>` in [`ROOT_CBV_SPACE`], `i` the title's root parameter
//!   index ([`HostShader::root_cbvs`], [`HostShader::root_srvs`]); the
//!   address the title sets is the buffer's.
//! * **Vertex fetch**. The title's mesh and
//!   vertex programs fetch vertices themselves with typed-format loads
//!   (`tbuffer_load_format_*`): the format (8_8_8_8 unorm, 16_16 snorm,
//!   2_10_10_10 unorm, 8_8_8_8 and 16_16_16_16 uint...) is in the
//!   instruction, so the translation reads raw bytes and converts them
//!   itself. Their descriptors are built around a root SRV (stride 1, no
//!   record limit): the host binds the root SRV `t<slot>` above with the
//!   address the title sets, nothing more. The vertex index, the stride
//!   and the attribute offset are the shader's own arithmetic on data in
//!   that buffer (per-stream headers), not descriptor fields.
//! * **Buffer views in the heap** are declared by how the shader reads
//!   them: raw (ByteAddressBuffer) for dword loads and stores, atomics and
//!   typed-format loads without an index; structured with the used-resource
//!   entry's stride when indexed; typed with four 32-bit float channels for
//!   `buffer_load_format_*` and `buffer_store_format_*`. The host's view at
//!   that index must be of that kind and start at the console descriptor's
//!   base address (raw: `R32_TYPELESS` with the raw flag), whatever kind the
//!   title's view description says. Typed-format loads from heap
//!   descriptors (1,024 world compute programs, ray-tracing material
//!   resolves) read raw views this way.
//!
//! * **Texture atomics** use a scalar integer UAV. The host binds R32_UINT
//!   for 32-bit operations and R32G32_UINT for 64-bit operations. The latter
//!   require SM 6.6 atomic support on typed and descriptor-heap resources.
//!
//! Entry points: [`translate`] (container bytes as the title passes them
//! at pipeline creation → [`HostShader`]), [`emit`] (the same with the
//! earlier stages already run). The root constants of each stage must
//! cover [`HostShader::user_data_dwords`]. Stability: these types and the
//! binding scheme are what pipeline creation builds on; changes are
//! announced.
//! * **Signatures** as the console container has them (same semantics,
//!   registers and masks), so the input layout and stage linking are the
//!   title's; pixel outputs are plain 32-bit values.
//! * **Mesh shaders** ([`HwStage::Ms`], `ms_6_6`): user data and
//!   descriptors as above (the root constants visible to the mesh stage);
//!   the pipeline is a mesh pipeline (pipeline-state stream, no input
//!   layout) with the title's pixel shader. The thread group is the
//!   console's in lanes (`[numthreads]` in the DXIL), the vertex and
//!   primitive maxima its own, triangles only, no wave size required. The
//!   console numbers groups in x only: the draw path passes the title's
//!   count as `DispatchMesh(x, 1, 1)`. Per-primitive outputs (`PSG1`) are
//!   the console's, without `SV_PrimitiveID` and `SV_CullPrimitive` (the
//!   console never exports them).
//! * **Rectangle lists** ([`rect_list_gs`], `gs_6_6`): the console draws a
//!   rectangle from three vertices; the host has no such topology. A
//!   pipeline the title makes for rectangles (topology type 19) gets a
//!   geometry shader of ours between the translated vertex and pixel
//!   shaders and draws triangle lists with the title's own vertex counts.
//!   It binds nothing.

mod alike;
mod bitcode;
/// Typed buffer accesses run on the host GPU (normalized codes, d16 data).
#[cfg(test)]
mod buffer_tests;
pub(crate) mod by_hash;
pub use by_hash::{code_key, rules_for};
pub mod sites;
mod container;
mod counted;
#[cfg(any(feature = "host", all(test, windows)))]
pub mod host;
mod lower;
mod made;
mod own_bits;
mod rect;
mod sampler;
mod shader;
mod threading;
pub mod validator;
mod wave;

use crate::dxbc::{Container, FourCC};
use crate::native::{HwStage, NativeProgram, RootType};
use crate::{ShaderError, io, ir, resource, structure};

pub use sampler::StaticSampler;
pub use lower::{
    // NVIDIA-ONLY BEGIN
    bvh_fences_enabled, coherent_views_enabled, heap_first_lane_enabled, direct_constants, host_float_bits, host_nvidia, host_uses_wave32, scalar_blocks_enabled,
    // NVIDIA-ONLY WAS|    bvh_fences_enabled, coherent_views_enabled, heap_first_lane_enabled, host_float_bits, host_nvidia, host_uses_wave32, scalar_blocks_enabled,
    // NVIDIA-ONLY END
    host_helper_waves, host_native16, ps_keep_waterfall_enabled, set_host_amd, set_host_helper_waves, set_host_max_wave, set_host_native16, set_host_nvidia,
    set_ps_keep_waterfall_default,
};
pub use rect::rect_list_gs;
pub use shader::{
    BYTES_IN_HEAP, CONSTANTS_IN_HEAP, CONSTANTS_REACH, MEMORY_FAULTS, MEMORY_PAGES, ROOT_CBV_SPACE, SAMPLER_SPACE, SLOT_FAULTS, SLOT_MEMORY, SHIFT_STRUCTURE, SLOT_SHIFTS, SLOT_STRIDES,
    // NVIDIA-ONLY BEGIN
    SLOT_STRIDES_COUNT, SLOT_TABLES, SLOT_DIRECT_BASE, MAX_DIRECT_SLOTS, is_direct_constant_slot, DirectPlan, DirectSource, direct_plan, USER_DATA_SPACE, USER_GROUP_BASE, USER_MEMORY_BASE, USER_QUAD_MASK,
    USER_ZERO,
    // NVIDIA-ONLY WAS|    SLOT_STRIDES_COUNT, SLOT_TABLES, USER_DATA_SPACE, USER_GROUP_BASE, USER_MEMORY_BASE, USER_QUAD_MASK,
    // NVIDIA-ONLY END
    USER_VIEW_ADDRESS, USER_VIEW_BIAS, VIEW_INTEGER, VIEW_SIGNED, VIEW_STRIDE_BITS, heap_view_slot, set_view_heap_limit, set_view_title_limit, view_heap_limit, view_title_limit,
};
pub use shader::{LOOP_REPORT_ENTRIES, loop_report_read, loop_report_slot};

/// The loop limit without an override: 2^20.
pub const DEFAULT_LOOP_LIMIT: u32 = lower::LOOP_LIMIT;

/// The iteration count after which a translated loop is left, per lane and
/// per entry into the loop: [`DEFAULT_LOOP_LIMIT`].
///
/// With the `diagnostics` feature, `HLE_SHADER_LOOP_LIMIT` (decimal or
/// `0x` hex, at least 1) sets it instead. A loop that hits the limit in
/// every lane of a full-screen pass still runs for seconds (2^20 times a
/// 4K screen is about 10^13 iterations); a much lower limit shows whether
/// such loops are what makes a frame slow. The value is part of the
/// translation, so the shader cache must key on it (`hle-gpu`'s does).
pub fn loop_limit() -> u32 {
    static LIMIT: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *LIMIT.get_or_init(|| {
        if cfg!(feature = "diagnostics") {
            parse_loop_limit(std::env::var("HLE_SHADER_LOOP_LIMIT").ok().as_deref())
        } else {
            lower::LOOP_LIMIT
        }
    })
}

/// Whether a lane stopped by the iteration limit ([`loop_limit`]) says so:
/// with the `diagnostics` feature and `HLE_LOOP_REPORT` set (not `0`),
/// the back edge that stops it stores the program's hash and the loop
/// header's console offset into the host's report buffer
/// ([`loop_report_slot`], `shader::Shader::report_loop`), and the host says
/// each loop once (`hle-gpu`'s `loopreport`). So one run names every
/// program whose loop ends at the limit and not by its own test: a
/// translation that does not end (a value two host waves do not share), or
/// a count read from data the host has not got. The store changes the
/// translation, so the switch is part of the shader cache's key
/// ([`crate::SWITCHES`]); a pixel program with it writes a view, which the
/// card may run without early depth tests.
pub fn loop_report() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        cfg!(feature = "diagnostics") && std::env::var_os("HLE_LOOP_REPORT").is_some_and(|v| v != "0")
    })
}

/// Whether this process runs under Wine (ntdll exports `wine_get_version`), as `hle-gpu`'s
/// `host::on_wine` tells: the default of the translator switches measured on Windows only.
fn on_wine() -> bool {
    static WINE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *WINE.get_or_init(|| {
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
            // SAFETY: plain lookups in ntdll, always loaded.
            unsafe {
                let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
                !ntdll.is_null() && GetProcAddress(ntdll, c"wine_get_version".as_ptr().cast()).is_some()
            }
        }
        #[cfg(not(windows))]
        {
            false
        }
    })
}

/// A translator switch that is on by default on Windows and off under Wine (vkd3d-proton):
/// `1` turns it on, `0` off, anything else (or unset) leaves the default.
fn windows_switch(name: &str) -> bool {
    match std::env::var(name).ok().as_deref().map(str::trim) {
        Some("1") => true,
        Some("0") => false,
        _ => !on_wine(),
    }
}

/// `HLE_LOOP_EXIT`: a loop whose back edge is a block of its own (a latch reached from one
/// branch whose other side leaves the loop) meets its iteration limit ([`loop_limit`]) in that
/// branch and leaves through the loop's own exit, as a loop whose branch goes straight back
/// already does, instead of returning from the program at the latch. That return inside each
/// loop made AMD's compiler keep the values of the whole program live through its loops
/// (CS_Gather_Classified_19: 256 VGPRs and spills, 144 without). A lane stopped by the limit
/// then goes on after the loop (a pixel lane is no longer discarded there). On by default on
/// Windows (measured on an RX 7900 XT), off under Wine (never measured under vkd3d-proton);
/// `0` / `1` say otherwise. Part of the translation: the shader cache keys on it
/// ([`crate::SWITCHES`], and its value as this host takes it). Ported from cool_fox 6becc5fc2.
pub fn loop_exit() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| windows_switch("HLE_LOOP_EXIT"))
}

/// `HLE_LEAN_LOOPS`: a loop that counts to a literal ([`counted`]) and that AMD's compiler would
/// unroll into more than this many DXIL instructions (as lowered) starts its counter at a value
/// that compiler cannot see is the literal (`lower::Lower::hide_counts`), so it stays the loop the
/// title's own compiler left there. AMD's driver ignores `llvm.loop.unroll.disable` (measured:
/// the same code with and without HLSL's `[loop]`) and unrolls every loop whose passes it can
/// count. Exact: the counter has the same value in every pass. `1` takes [`LEAN_LOOP_SIZE`], a
/// greater number is the size itself; off when unset, `0`, or on a host that is not AMD. Part of
/// the translation: the shader cache keys on it ([`crate::SWITCHES`]).
pub(crate) fn lean_loops() -> Option<u64> {
    #[cfg(test)]
    if let Some(size) = TEST_LEAN_LOOPS.get() {
        return Some(size);
    }
    static ASKED: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    let asked = *ASKED.get_or_init(|| match lean_switch("HLE_LEAN_LOOPS")?.trim().parse().ok()? {
        0 => None,
        1 => Some(LEAN_LOOP_SIZE),
        n => Some(n),
    });
    asked.filter(|_| cfg!(test) || lower::lean_here())
}

#[cfg(test)]
thread_local! {
    /// For tests on this thread: the size [`lean_loops`] gives, whatever the environment says.
    pub(super) static TEST_LEAN_LOOPS: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

/// The DXIL instructions a loop may unroll into before [`lean_loops`] keeps it a loop: about what
/// fits the 32 KiB instruction cache of a WGP (about one machine instruction of 6-7 bytes each).
const LEAN_LOOP_SIZE: u64 = 4096;

/// `HLE_LEAN_LANES`: a read of the first lane in EXEC (`lower::Lower::first_lane`) falls back to
/// lane 0, not to the reading lane, where EXEC has none (the value is not used there). The lane is
/// then one for the whole wave. With each lane's own index in it, AMD's compiler makes the read a
/// `ds_bpermute_b32`, which reaches 32 lanes only, and so compiles the whole pixel program for
/// waves of 32 (99 of 99 such programs, none without). Exact. Off unless `1`, and on a host that
/// is not AMD. Part of the translation: the shader cache keys on it ([`crate::SWITCHES`]).
pub(crate) fn lean_lanes() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("HLE_LEAN_LANES").is_ok_and(|v| v.trim() == "1")) && (cfg!(test) || lower::lean_here())
}

/// `HLE_HELPER_WAVES`: how the wave operations of a pixel program treat helper lanes. On the
/// console whole-quad mode puts them in EXEC, so the first lane may be one of them. `0` (default):
/// left out, as in shader model 6.6. `1`: counted (`[WaveOpsIncludeHelperLanes]`, shader model 6.7):
/// the driver reads the first lane of the wave in one instruction, not six. `2`: and a helper lane no
/// longer keeps its own value where the program reads the first lane's (`Lower::helper_reads_own`).
/// Nothing on a host below shader model 6.7 ([`lower::set_host_helper_waves`]).
/// Part of the translation: the shader cache keys on it ([`crate::SWITCHES`]).
pub(crate) fn helper_waves() -> u8 {
    #[cfg(test)]
    if let Some(form) = TEST_HELPER_WAVES.get() {
        return if lower::host_helper_waves() && lower::helpers_here() { form } else { 0 };
    }
    static FORM: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    let form = *FORM.get_or_init(|| match std::env::var("HLE_HELPER_WAVES").as_deref().map(str::trim) {
        Ok("1") => 1,
        Ok("2") => 2,
        _ => 0,
    });
    if lower::host_helper_waves() && lower::helpers_here() { form } else { 0 }
}

/// `HLE_NATIVE_FORMS`, by letter, in the programs that take the shorter forms on an AMD host
/// ([`lower::lean_here`]): operations the console's program does in one instruction written as the one
/// phrase AMD's compiler makes that same instruction of.
/// - `c`: a class test with a fixed mask (`v_cmp_class`): `IsInf`, `IsNaN`, `IsFinite` or a few bit tests;
/// - `f`: `v_fract_f32` alone, without the test against 1 after it;
/// - `s`: `v_sin`, `v_cos` of the angle in turns as it is (the product with 2 pi marked `fast`), in
///   pixel and compute programs;
/// - `l`: the lane's own number (`v_mbcnt` of all lanes) without counting bits;
/// - `o`: no pick against a register's old value where no lane outside EXEC reads it (exact: the
///   picks go once the zero tests are settled with them in place, `Module::settle_choices`);
/// - `u`: a cube sampled at the direction the title worked its face and coordinates out of;
/// - `j`: a legacy product's two zero tests as one of its smaller factor, `min(|a|, |b|) == 0`, and
///   none where no reader can tell (exact, `Module::one_zero_test`, `Module::unseen_zero_tests`);
/// - `a`: nothing a program reads is taken to be finite (`HLE_LEGACY_MUL=data` does): a legacy
///   product loses a zero test only where no value read can make it matter. Vertex and mesh
///   programs have this with `j` alone: there a lost test can lose a vertex;
/// - `r`: comparisons, masks and limits the values cannot fail are left out (exact, `Module::most`);
/// - `i`: a triangle's three corners checked in one test of its packed word (exact);
/// - `e`, `v`: a mesh lane's triangle, its vertex, written once where the program ends (exact,
///   `Module::late_outputs`);
/// - `p`: the other switches that are on go where they were when these forms were measured
///   ([`native_preset`]).
/// Part of the translation: the shader cache keys on it ([`crate::SWITCHES`]).
pub(crate) fn native_forms(form: u8) -> bool {
    lower::lean_here() && native_letters().contains(&form)
}

/// Whether `HLE_NATIVE_FORMS` (its `p`, part of `1`) takes the other switches that are on where they
/// were when its forms were measured: `HLE_LEAN_STAGES=shadows` counts for every geometry program,
/// `HLE_ARITH_LEAN` has `fma` too, and `HLE_LEAN_SHADERS=1` gives `HLE_LEAN_VIEWS` `rblmw` and
/// `HLE_LEAN_LOOPS` 256 where they have no value of their own. One switch then turns the whole on
/// and off. Asked before a program's stage is known: [`lower::lean_here`] still decides where the
/// shorter forms go.
pub(crate) fn native_preset() -> bool {
    native_letters().contains(&b'p')
}

/// The letters of `HLE_NATIVE_FORMS`, read once ([`native_value`]).
fn native_letters() -> &'static [u8] {
    static ON: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let on = ON.get_or_init(|| {
        let own = std::env::var("HLE_NATIVE_FORMS").unwrap_or_default();
        let lean = std::env::var("HLE_LEAN_SHADERS").is_ok_and(|v| v.trim() == "1");
        native_value(&own.trim().to_ascii_lowercase(), lean).to_owned()
    });
    on.as_bytes()
}

/// The letters the switch's own value names: `1` is every one the translator makes alone, on top of
/// `HLE_LEAN_SHADERS=1` (`lean`) as they were measured and none without it; a word that means off in
/// the other switches is none.
fn native_value(own: &str, lean: bool) -> &str {
    match own {
        "1" | "on" | "true" | "yes" if lean => "cfsloujrievp",
        "0" | "off" | "false" | "no" | "1" | "on" | "true" | "yes" => "",
        letters => letters,
    }
}

/// The value of a shorter form's switch (`HLE_F16_NATIVE`, `HLE_ARITH_LEAN`, `HLE_LEAN_*`): its
/// own where it is set to something, else what `HLE_LEAN_SHADERS=1` gives it: the forms that
/// measured faster on an AMD card with the same results, native 16-bit sums and products
/// included (each marked exact, `Module::precise_halves`), and a little further with
/// `HLE_NATIVE_FORMS=1` ([`native_preset`]). Off when both are unset. (An empty value counts as
/// unset, as in the shader cache's key.)
/// Part of the translation: the shader cache keys on it ([`crate::SWITCHES`]).
pub(crate) fn lean_switch(name: &str) -> Option<String> {
    let own = std::env::var(name).ok();
    let all = std::env::var("HLE_LEAN_SHADERS").ok();
    lean_value(name, own, all, native_preset())
}

/// [`lean_switch`] of the switch's own value, `HLE_LEAN_SHADERS`' and [`native_preset`].
fn lean_value(
    name: &str,
    own: Option<String>,
    all: Option<String>,
    native: bool,
) -> Option<String> {
    if let Some(own) = own.filter(|v| !v.trim().is_empty()) {
        return Some(own);
    }
    let value = match name {
        "HLE_LEAN_LOOPS" if native => "256",
        "HLE_LEAN_VIEWS" if native => "rblmw",
        "HLE_F16_NATIVE" | "HLE_LEAN_LOOPS" | "HLE_LEAN_MASKS" => "1",
        // (not `f`: the readfirstlane it leaves out is a remedy for lost devices)
        "HLE_LEAN_VIEWS" => "rblm",
        _ => return None,
    };
    all.is_some_and(|v| v.trim() == "1").then(|| value.into())
}

#[cfg(test)]
mod lean_tests {
    use super::*;

    /// One switch turns the measured forms on, a form's own value goes before it, and an empty
    /// value is the same as none (the shader cache's key does not tell them apart).
    #[test]
    fn one_switch_turns_the_shorter_forms_on() {
        let value = |name: &str, own: Option<&str>, all: Option<&str>| {
            lean_value(name, own.map(str::to_owned), all.map(str::to_owned), false)
        };
        for name in ["HLE_F16_NATIVE", "HLE_LEAN_LOOPS", "HLE_LEAN_MASKS", "HLE_LEAN_VIEWS"] {
            let on = value(name, None, Some("1")).expect(name);
            assert_eq!(value(name, Some(""), Some("1")), Some(on.clone()), "{name}");
            assert_eq!(value(name, Some(" "), Some(" 1 ")), Some(on), "{name}");
            assert_eq!(value(name, Some("0"), Some("1")).as_deref(), Some("0"), "{name}");
            for all in [None, Some(""), Some("0"), Some("yes")] {
                assert_eq!(value(name, None, all), None, "{name} {all:?}");
                assert_eq!(value(name, Some(""), all), None, "{name} {all:?}");
                assert_eq!(value(name, Some("x"), all).as_deref(), Some("x"), "{name} {all:?}");
            }
        }
        // (The forms that are not part of it.)
        for name in ["HLE_ARITH_LEAN", "HLE_LEAN_LANES", "HLE_GUARD_RUNS"] {
            assert_eq!(value(name, None, Some("1")), None, "{name}");
        }
    }

    /// `HLE_NATIVE_FORMS=1` takes two of those forms further, only where `HLE_LEAN_SHADERS=1` is on
    /// and they have no value of their own; the others stay as they are.
    #[test]
    fn the_native_forms_take_the_measured_values() {
        let value = |name: &str, own: Option<&str>, all: Option<&str>| {
            lean_value(name, own.map(str::to_owned), all.map(str::to_owned), true)
        };
        for (name, on) in [
            ("HLE_LEAN_VIEWS", "rblmw"),
            ("HLE_LEAN_LOOPS", "256"),
            ("HLE_F16_NATIVE", "1"),
            ("HLE_LEAN_MASKS", "1"),
        ] {
            assert_eq!(value(name, None, Some("1")).as_deref(), Some(on), "{name}");
            assert_eq!(
                value(name, Some("0"), Some("1")).as_deref(),
                Some("0"),
                "{name}"
            );
            assert_eq!(value(name, None, None), None, "{name}");
        }
        assert_eq!(value("HLE_ARITH_LEAN", None, Some("1")), None);
    }

    /// `HLE_NATIVE_FORMS=1` is every form, only on top of `HLE_LEAN_SHADERS=1`; letters are taken as
    /// they are, and an off word is none.
    #[test]
    fn the_native_forms_go_on_and_off_with_one_word() {
        for on in ["1", "on", "true", "yes"] {
            let all = native_value(on, true);
            assert!(
                "cfsloujrievp"
                    .bytes()
                    .all(|form| all.as_bytes().contains(&form)),
                "{on}"
            );
            assert_eq!(native_value(on, false), "", "{on}");
        }
        for lean in [false, true] {
            for off in ["", "0", "off", "false", "no"] {
                assert_eq!(native_value(off, lean), "", "{off}");
            }
            assert_eq!(native_value("rev", lean), "rev");
        }
    }

    /// Pixel and compute programs take the shorter forms; geometry, whose positions two passes
    /// must agree on, and a program that walks a ray structure do not.
    #[test]
    fn geometry_and_ray_programs_keep_their_forms() {
        let native = |stage, code: &[u32]| NativeProgram {
            stage,
            wave64: false,
            vgprs: 0,
            layout: Vec::new(),
            used: Vec::new(),
            io: crate::native::StageIo::Cs(crate::native::ComputeIo { rsrc2: 0, threads: [32, 1, 1] }),
            code: code.iter().flat_map(|w| w.to_le_bytes()).collect(),
        };
        const END: u32 = 0xBF81_0000;
        let walk = [0xF000_0000 | 0x67 << 18 | 1, 0, END]; // image_bvh64_intersect_ray
        assert!(lower::takes_lean(&native(HwStage::Cs, &[END])));
        assert!(lower::takes_lean(&native(HwStage::Ps, &[END])));
        assert!(!lower::takes_lean(&native(HwStage::Vs, &[END])));
        assert!(!lower::takes_lean(&native(HwStage::Ms, &[END])));
        assert!(!lower::takes_lean(&native(HwStage::Cs, &walk)));
    }
}

/// `HLE_JOIN_EDGES`: empty edge blocks are left out of the module
/// ([`bitcode::Module::skip_empty_edges`]), so that a loop whose exits all lead to one join
/// has one exit block, as DXC's code has, not one empty block per exit, which the AMD
/// compiler joined behind per-lane flags (CS 8cb27ccf 144 -> 72 VGPRs, 57724872 96 -> 45).
/// Exact: no instruction moves. On by default on Windows (measured on an RX 7900 XT), off
/// under Wine (never measured under vkd3d-proton); `0` / `1` say otherwise. Part of the
/// translation: the shader cache keys on it ([`crate::SWITCHES`], and its value as this host
/// takes it). Ported from cool_fox 1e316adbe.
pub fn join_edges() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| windows_switch("HLE_JOIN_EDGES"))
}

/// `HLE_BRANCH_CHAINS`: a chain of checks that each leave for one block, one block and one
/// branch per check, is made one block and one branch ([`bitcode::opt::CHAINS`]). Exact: only
/// arithmetic and compares move, and a joined condition reads a check only where it was
/// reached. AMD's compiler spent 36 s on one compute program of the title made of a thousand
/// such blocks. Off unless `1`: there its checks are nested (each level joins in a block of its
/// own), so only 48 chains fold (84 bytes of 128,796, no driver time measured apart from the
/// noise). Part of the translation: the shader cache keys on it ([`crate::SWITCHES`]).
pub fn branch_chains() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("HLE_BRANCH_CHAINS").ok().as_deref().map(str::trim) == Some("1"))
}

/// `HLE_LEAN_MASKS`: the code of a lane boolean is the shortest found
/// ([`crate::structure::Lean`]) with scalar and/or/xor only, in place of one `select` per node
/// of its decision diagram. Exact: the same function of the same tests. AMD hosts only (its
/// compiler makes a `select` of lane booleans with `v_cndmask` in vector registers). Off
/// unless `1`, and without the clean-up of `HLE_SHADER_OPT`: it straightens the negated branches this
/// form makes, whose cases AMD's compiler loses. Part of the translation: the shader cache keys
/// on it ([`crate::SWITCHES`]).
pub(crate) fn lean_masks() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    lower::lean_here()
        && shader_opt() & bitcode::opt::MODULE != 0
        && *ON.get_or_init(|| lean_switch("HLE_LEAN_MASKS").as_deref().map(str::trim) == Some("1"))
}

/// `HLE_GUARD_RUNS=<n>`: at least `n` vector instructions in a row under one lane guard are one
/// branch in place of one `select` each ([`lower`]'s `guard_run`). AMD hosts only. Off (0)
/// unless set. Part of the translation: the shader cache keys on it ([`crate::SWITCHES`]).
pub(crate) fn guard_runs() -> usize {
    static LEAST: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    if !lower::lean_here() {
        return 0;
    }
    *LEAST.get_or_init(|| std::env::var("HLE_GUARD_RUNS").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(0))
}

/// `HLE_FLOAT_BITCASTS`: a loop's `i32` phi that only carries a float's bits is made an `f32`
/// phi, and a bitcast of a select of two bitcasts selects the floats
/// ([`bitcode::opt::Module::retype_float_phis`] and the select fold of the clean-up). Exact:
/// the bits stay the same, and a signaling NaN's bits are never taken. On unless `0` (about
/// 1.2 % less DXIL at 64 lanes, translation time the same). Part of the translation: the
/// shader cache keys on it ([`crate::SWITCHES`]).
pub fn float_bitcasts() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("HLE_FLOAT_BITCASTS").ok().as_deref().map(str::trim) != Some("0"))
}

/// `HLE_MEDIAN_BOUNDS`: an integer median of three whose bounds are constants is one
/// `max` and one `min` (a clamp), one with the type's least or greatest value among its
/// inputs the `min` or `max` of the other two, and one of three constants a constant, in
/// place of four compare-and-picks. Exact. On unless `0`. Part of the translation: the shader
/// cache keys on it ([`crate::SWITCHES`]).
pub fn median_bounds() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("HLE_MEDIAN_BOUNDS").ok().as_deref().map(str::trim) != Some("0"))
}

/// The clean-up passes that run over a translated program before it is
/// written (`bitcode::opt`): a set of that module's pass bits. Every pass
/// is exact, so the switch is for telling a translator fault from a
/// clean-up fault, and for measuring what the clean-up is worth.
/// `HLE_SHADER_OPT`:
/// - unset: every pass.
/// - `0`: none (the module as the lowering made it).
/// - a number (decimal or `0x` hex): those passes; 1 dead code, 2 constants
///   and identities, 4 one instruction for one value, 8 what a branch taken
///   says about its condition, 16 one read for one place within a block,
///   32 a first-lane read of two host waves without the round that asks
///   which half has a lane (where every lane has one).
///   64 one read for one place of a buffer the program cannot change,
///   over the blocks above it.
///
/// Part of the translation: the shader cache keys on it (`hle-gpu`'s
/// does).
pub fn shader_opt() -> u32 {
    static PASSES: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *PASSES.get_or_init(|| parse_shader_opt(std::env::var("HLE_SHADER_OPT").ok().as_deref()))
}

/// Whether pixel-shader discard calls are deferred to a unified exit block.
/// This is an opt-in workaround for an AMD RDNA 2 DXIL compiler miscompile;
/// it leaves translations unchanged unless HLE_DEFER_DISCARDS=1.
pub fn defer_pixel_discards() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        std::env::var("HLE_DEFER_DISCARDS").is_ok_and(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "on"
            )
        })
    })
}

/// `HLE_SHADER_OPT`'s value; every pass when it is unset or
/// unreadable.
fn parse_shader_opt(value: Option<&str>) -> u32 {
    let parsed = value
        .map(str::trim)
        .and_then(|v| match v.strip_prefix("0x") {
            Some(hex) => u32::from_str_radix(hex, 16).ok(),
            None => v.parse().ok(),
        });
    parsed.map_or(bitcode::opt::ALL, |n| n & bitcode::opt::ALL)
}

/// `HLE_SHADER_LOOP_LIMIT`'s value; the default when it is unset,
/// unreadable or 0.
fn parse_loop_limit(value: Option<&str>) -> u32 {
    let parsed = value
        .map(str::trim)
        .and_then(|v| match v.strip_prefix("0x") {
            Some(hex) => u32::from_str_radix(hex, 16).ok(),
            None => v.parse().ok(),
        });
    match parsed {
        Some(n) if n > 0 => n,
        _ => lower::LOOP_LIMIT,
    }
}

/// The digest D3D12 checks in a DXBC container's header (bytes 4..20): the
/// hash of the container's bytes from 20 on, as translations carry it
/// (`container::hash`). For containers made elsewhere (shader replacement).
pub fn container_digest(container: &[u8]) -> [u8; 16] {
    container::hash(container.get(20..).unwrap_or_default())
}

/// A translated shader and what the host binds for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostShader {
    pub stage: HwStage,
    /// The DXIL container, hashed as D3D12 expects.
    pub dxil: Vec<u8>,
    /// The user-data dwords the shader reads.
    pub user_data: Vec<UserData>,
    /// Immediate samplers: the four sampler words of `s<n>`.
    pub samplers: Vec<[u32; 4]>,
    /// The same samplers decoded, `s<n>` at position n: the static sampler
    /// descriptions the host's root signature declares.
    pub static_samplers: Vec<StaticSampler>,
    /// Root CBVs the shader reads: root parameter indices, each bound as
    /// `b<index>` in [`ROOT_CBV_SPACE`].
    pub root_cbvs: Vec<u8>,
    /// Root SRVs (raw buffers) the shader reads: `t<index>` in
    /// [`ROOT_CBV_SPACE`].
    pub root_srvs: Vec<u8>,
    /// Root UAVs (raw buffers) the shader reads or writes: `u<index>` in
    /// [`ROOT_CBV_SPACE`].
    pub root_uavs: Vec<u8>,
    /// Heap descriptors that can be selected from root state at bind time.
    pub root_indexed_views: Vec<crate::resource::RootIndexedView>,
    /// Table descriptors (root parameter, dword in the table), in order,
    /// whose buffer the shader moves sixteen bits a channel through as
    /// unsigned integers, through an unsigned handle: every access through
    /// the place is a d16
    /// typed access (`buffer_load_format_d16_*`, `buffer_store_format_d16_*`)
    /// or a format load whose result the code reads only as halves, and the
    /// program picks nothing from that table at run time. On the console
    /// those 16 bits move as they are through a 16-bit integer view (the
    /// title's `R16G16B16A16_UINT` and `R16_UINT` buffers) and a 16-bit
    /// float one alike; an unsigned view carries them unchanged, and the
    /// host shows a 16-bit float or signed buffer view at these places as
    /// the unsigned format of the same layout.
    pub half_views: Vec<(u8, u32)>,
    /// The accesses lowered so, for the log.
    pub half_accesses: u32,
    /// A console wave64 compute program run as two host waves of 32 that meet at a group
    /// barrier around its LDS accesses (`lower::Lower::split_lds`): the meetings made, and
    /// those left out where no LDS write can lie since the halves last met
    /// (`lower::lds_left_out`). Zero for every other program.
    pub lds_meetings: [u32; 2],
    /// The tables' constant views the program reads, each one it loads from
    /// a fixed place in a table ([`SLOT_TABLES`]): root parameter, dword of
    /// the view in its table, the end of the bytes it reads there at
    /// offsets fixed in its code, and the number of its reads at offsets
    /// the code computes. For the host's diagnostics: the reads past a
    /// view's size.
    pub constant_reads: Vec<(u8, u32, u32, u32)>,
    /// The table entries (root parameter, entry) whose dword the program
    /// takes as a view's heap slot alone: it reads the view's descriptor as
    /// numbers (its size), or reads or writes the view through a handle that
    /// is no raw shader view's. With
    /// [`EVERY_ENTRY`] for the entry: any entry of the table (it reaches
    /// the table for such a use at a place its code does not fix). At
    /// every other entry the host may name a buffer view's bytes where they
    /// lie in place of a view ([`BYTES_IN_HEAP`]): the program makes only
    /// raw handles of it, which take the dword either way, or none.
    pub slot_views: Vec<(u8, u32)>,
    // NVIDIA-ONLY BEGIN
    /// The tables' constant views the program reads through a root SRV of
    /// their own ([`SLOT_DIRECT_BASE`]), not through the lists.
    pub direct_constants: Vec<DirectConstant>,
}

/// A table's constant view the shader reads only at offsets fixed in its
/// code, from one fixed place in its table: as root SRV `t<root_slot>` in
/// [`ROOT_CBV_SPACE`] (no bounds), which the host binds at the view's
/// constants with at least `end` bytes readable there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirectConstant {
    /// [`SLOT_DIRECT_BASE`] + k.
    pub root_slot: u8,
    /// The table's root parameter.
    pub table_param: u8,
    /// The view's entry in the table (its byte offset over 32).
    pub entry: u32,
    /// The end of the bytes the shader reads (1..=65536).
    pub end: u32,
    // NVIDIA-ONLY END
}

/// The entry of [`HostShader::slot_views`] that stands for every entry of
/// its table.
pub const EVERY_ENTRY: u32 = u32::MAX;

impl HostShader {
    /// Size of the user-data buffer the shader declares, in dwords (a
    /// multiple of 4; 0 when it reads none). Root constants must cover it.
    pub fn user_data_dwords(&self) -> u32 {
        let n = self
            .user_data
            .iter()
            .map(|u| u.index + 1)
            .max()
            .unwrap_or(0);
        n.next_multiple_of(4)
    }
    // NVIDIA-ONLY BEGIN

    /// The most root signature dwords `hle-gpu`'s host pipeline spends on this
    /// shader's bindings ([`root_dwords_bound`]).
    pub fn root_dwords_bound(&self) -> u32 {
        root_dwords_bound(&self.user_data, &self.root_srvs, self.root_cbvs.len(), self.root_uavs.len())
    }
}

/// The dwords D3D12 allows a root signature.
pub const ROOT_DWORDS: u32 = 64;
/// The most a graphics stage's bindings may reach ([`HostShader::root_dwords_bound`])
/// with views read through root SRVs of their own ([`DirectConstant`]): a pipeline's two
/// stages share [`ROOT_DWORDS`], with room for the quad mask stage's dwords.
pub const DIRECT_BUDGET_GRAPHICS: u32 = 30;
/// [`DIRECT_BUDGET_GRAPHICS`] for a compute stage, which has the root signature alone.
pub const DIRECT_BUDGET_COMPUTE: u32 = 56;
const _: () = assert!(2 * DIRECT_BUDGET_GRAPHICS + 4 <= ROOT_DWORDS && DIRECT_BUDGET_COMPUTE <= ROOT_DWORDS);

/// The root signature dwords `hle-gpu`'s host pipeline spends at most on bindings of
/// these: the user data (a multiple of 4), two a root view, one the lists' table
/// ([`SLOT_TABLES`]), two a root UAV (some are one-view tables, one). One rule for the
/// translator's budget and the tests, which `hle-gpu` checks its layout against.
pub fn root_dwords_bound(user_data: &[UserData], root_srvs: &[u8], root_cbvs: usize, root_uavs: usize) -> u32 {
    let user = user_data.iter().map(|u| u.index + 1).max().unwrap_or(0).next_multiple_of(4);
    let srvs: u32 = root_srvs.iter().map(|&s| if s == SLOT_TABLES { 1 } else { 2 }).sum();
    user + srvs + 2 * (root_cbvs + root_uavs) as u32
    // NVIDIA-ONLY END
}

/// One dword of user data and the root parameter that fills it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UserData {
    /// Dword in the user-data buffer (the console's user-data index).
    pub index: u32,
    /// Root parameter index in the title's root signature.
    pub slot: u8,
    /// `Constants` or `Table` (see the module notes for the value).
    pub root: RootType,
    /// Dword within the parameter.
    pub dword: u32,
}

/// Translates the vertex, pixel, compute or mesh program of a console
/// shader container.
pub fn translate(container: &[u8]) -> Result<HostShader, ShaderError> {
    let first = translate_for_host(container);
    // A host whose widest waves are 64 lanes (AMD RDNA) runs waves of 32 too: a program
    // that does not translate for 64 lanes is translated once more with the forms for 32
    // lanes, the ones tested on NVIDIA. Every program that translates stays as it was.
    if matches!(first, Err(ShaderError::Unsupported { .. }))
        && lower::host_runs_wave64()
        && !host_uses_wave32()
        && let Ok(shader) = lower::with_forced_wave32(|| translate_for_host(container))
    {
        return Ok(shader);
    }
    first
}

/// [`translate`] with the forms of the host's wave size (or those [`lower::with_forced_wave32`]
/// asks for).
fn translate_for_host(container: &[u8]) -> Result<HostShader, ShaderError> {
    let _zone = hle_tracy::zone!("shader: translate");
    let c = Container::parse(container)?;
    let native = translated_program(&c)?;
    // (the shorter forms: pixel and compute programs that walk no ray structure; the ones slower with
    // them alone are faster with every native form of a pixel program as well)
    let native_too = b"cfsloujr"
        .iter()
        .all(|form| native_letters().contains(form));
    let long = by_hash::long_forms(&c) && !native_too;
    let _lean = lower::enter_lean(&native, long, by_hash::shadow_only(&c));
    let p = crate::spill::build(&native)?;
    // (Nor does the quad mask's variant count helper lanes: the pixels it kills as it begins go on as helper lanes
    // through all its loops.)
    let may = !by_hash::real_lanes(&c) && !lower::quad_masked();
    lower::with_helper_waves(may, || translate_program(&c, &native, &p))
}

fn translate_program(c: &Container, native: &NativeProgram, p: &ir::Program) -> Result<HostShader, ShaderError> {
    // Host ray queries in place of listed structure walks ([`sites`]); as before if that
    // form does not translate.
    if let Some(q) = sites::substituted(c, native, p) {
        match translate_built(c, native, &q) {
            Ok(shader) => return Ok(shader),
            Err(e) => sites::note(by_hash::hash(c), &format!("translated with its walks: {e}")),
        }
    }
    translate_built(c, native, p)
}

/// [`translate`] of a pixel program's container, as the variant that takes the
/// quad sample mask: the program begins by killing every pixel whose bit of the
/// [`USER_QUAD_MASK`] dword is clear, and is depth-tested after it runs
/// (`lower::with_quad_mask`). Programs of other stages translate as by [`translate`].
pub fn translate_quad_masked(container: &[u8]) -> Result<HostShader, ShaderError> {
    lower::with_quad_mask(|| translate(container))
}

// NVIDIA-ONLY BEGIN
/// [`translate`] with every table's constant view read through the lists
/// ([`SLOT_TABLES`]), none through a root SRV of its own: no
/// [`HostShader::direct_constants`]. The interface a replacement written for
/// the translation's (`hle-gpu`'s `shader_replace`) reads its views by.
pub fn translate_with_lists(container: &[u8]) -> Result<HostShader, ShaderError> {
    lower::with_lists(|| translate(container))
}

// NVIDIA-ONLY END
/// The pixel stage of the quad mask variant of a pipeline that has none (depth or
/// stencil only): it reads the position the first stage writes (`first`, its
/// translation's container, at the same row of its signature), kills the pixels
/// whose bit of the [`USER_QUAD_MASK`] dword is clear and writes no target.
pub fn quad_mask_ps(first: &[u8]) -> Result<HostShader, ShaderError> {
    let c = Container::parse(first)?;
    let outputs = match c.part(FourCC::OSG1) {
        Some(part) => signature(part.data)?,
        None => Vec::new(),
    };
    let mut position = outputs
        .into_iter()
        .find(|e| e.kind == 3)
        .ok_or(ShaderError::Malformed("a first stage that writes no position"))?;
    position.interp = 4;
    position.usage = 0;
    let mut s = shader::Shader::new(true);
    s.inputs = vec![position];
    let b = s.entry;
    let h = s.user_data_handle();
    s.user_data = 1;
    let row = s.m.i32(0);
    let r = s.op(b, "cbufferLoadLegacy.i32", bitcode::Attr::ReadOnly, s.t.cbuf_ret, 59, &[h, row]);
    let mask = s.m.extract(b, r, 0);
    s.kill_by_quad_mask(b, 0, mask);
    s.m.terminate(b, bitcode::Term::Ret);
    Ok(HostShader {
        stage: HwStage::Ps,
        dxil: s.finish(),
        user_data: vec![UserData { index: 0, slot: 0, root: RootType::Other(USER_QUAD_MASK), dword: 0 }],
        samplers: Vec::new(),
        static_samplers: Vec::new(),
        root_cbvs: Vec::new(),
        root_srvs: Vec::new(),
        root_uavs: Vec::new(),
        root_indexed_views: Vec::new(),
        half_views: Vec::new(),
        half_accesses: 0,
        constant_reads: Vec::new(),
        slot_views: Vec::new(),
        // NVIDIA-ONLY BEGIN
        direct_constants: Vec::new(),
        // NVIDIA-ONLY END
        lds_meetings: [0; 2],
    })
}

/// The program of `c` that [`translate`] translates: its vertex, pixel, compute or mesh
/// program.
fn translated_program(c: &Container) -> Result<NativeProgram, ShaderError> {
    let dxil = c
        .part(FourCC::DXIL)
        .ok_or(ShaderError::Malformed("no DXIL part"))?;
    crate::native_programs(dxil.data)?
        .into_iter()
        .find(|p| {
            matches!(
                p.stage,
                HwStage::Vs | HwStage::Ps | HwStage::Cs | HwStage::Ms
            )
        })
        .ok_or(ShaderError::Unsupported {
            offset: 0,
            what: "a container without a vertex, pixel, compute or mesh program",
        })
}

/// Whether [`translate`] of `container` can differ between builds with and without the
/// `diagnostics` feature: in a diagnostics build, for a program with a site with a candidate body
/// in [`sites`]' table, which such a build counts ([`sites::counted`], for no other program).
/// The translation reads the feature nowhere else but in [`loop_limit`], whose value is a setting
/// of its own. The shader cache keys on it.
pub fn differs_by_diagnostics(container: &[u8]) -> bool {
    sites::counted() && Container::parse(container).is_ok_and(|c| sites::has_bodies(by_hash::hash(&c)))
}

/// What `HLE_NO_LIVE_QUADS` says of the pixel programs whose killed lanes go on with their
/// quad ([`structure::live_quad_sources`]): which of them are translated with those lanes
/// leaving at the kill instead ([`structure::without_live_quads`]).
///
/// On AMD cards under Windows (RX 6800 XT, RX 6950 XT, RX 6600 and RX 9070 XT in the reports;
/// driver 32.0.21045.29003) a pixel program in the first form removed the device seconds
/// into the world (0x887A0006, a page fault at an address inside no allocation): its kill
/// reads the live bit of the four lanes of the quad (`isHelperLane`, four `QuadReadLaneAt`),
/// and the lanes of a quad without a live lane leave there (`discard`, `ret`). Several
/// programs of that form each did it alone, and with every one in the other form the world
/// ran on (#353: Dyll-Dot found the form and wrote the switch; #430: 88 minutes on the
/// RX 6950 XT). Why the driver faults on it is not known.
///
/// The other form is the one a program falls back to when the first does not translate:
/// a killed lane is no quad partner past the kill, so derivatives at the edge of an
/// alpha-tested surface can differ.
#[derive(Debug, Clone, PartialEq, Eq)]
enum NoLiveQuads {
    /// Not set, or not readable: every such program on an AMD host under Windows, none on another
    /// (nor under Wine, [`live_quads_host`]).
    ByHost,
    /// `0`, `off`, `none`, `false`, `no`.
    None,
    /// `1`, `on`, `all`, `true`, `yes`, also as one entry of a list (`all,<hash>`).
    All,
    /// A list of program hashes (16 hex digits each, `0x` before them allowed, by commas), in order.
    Named(Vec<u64>),
}

/// The words for every program and for none, as `HLE_NO_LIVE_QUADS` takes them (case aside).
const NO_LIVE_QUADS_ALL: [&str; 5] = ["1", "on", "all", "true", "yes"];
const NO_LIVE_QUADS_NONE: [&str; 5] = ["0", "off", "none", "false", "no"];

#[cfg(test)]
fn parse_no_live_quads(value: Option<&str>) -> NoLiveQuads {
    read_no_live_quads(value).0
}

/// [`NoLiveQuads`] of a `HLE_NO_LIVE_QUADS` value, and the entries of a list that are no
/// program hash and no word for every program, as written (for the log, [`no_live_quads_unread`]).
fn read_no_live_quads(value: Option<&str>) -> (NoLiveQuads, Vec<String>) {
    let v = value.map(str::trim).unwrap_or_default();
    let word = v.to_ascii_lowercase();
    if word.is_empty() {
        return (NoLiveQuads::ByHost, Vec::new());
    }
    if NO_LIVE_QUADS_NONE.contains(&word.as_str()) {
        return (NoLiveQuads::None, Vec::new());
    }
    if NO_LIVE_QUADS_ALL.contains(&word.as_str()) {
        return (NoLiveQuads::All, Vec::new());
    }
    let hash = |h: &str| {
        let digits = h.strip_prefix("0x").or_else(|| h.strip_prefix("0X")).unwrap_or(h);
        (digits.len() == 16).then(|| u64::from_str_radix(digits, 16).ok()).flatten()
    };
    let (mut named, mut unread, mut all) = (Vec::new(), Vec::new(), false);
    for entry in v.split(',').map(str::trim).filter(|h| !h.is_empty()) {
        if NO_LIVE_QUADS_ALL.contains(&entry.to_ascii_lowercase().as_str()) {
            all = true;
        } else if let Some(h) = hash(entry) {
            named.push(h);
        } else {
            unread.push(entry.to_owned());
        }
    }
    let asked = if all {
        // Every program: the hashes beside it name some of them.
        NoLiveQuads::All
    } else if named.is_empty() || !unread.is_empty() {
        // An entry that is no hash: as not set, so an AMD host keeps its default.
        NoLiveQuads::ByHost
    } else {
        named.sort_unstable();
        named.dedup();
        NoLiveQuads::Named(named)
    };
    (asked, unread)
}

impl NoLiveQuads {
    /// Whether the pixel program `hash` is translated with its killed lanes leaving at the kill.
    fn takes(&self, host_amd: bool, hash: u64) -> bool {
        match self {
            NoLiveQuads::ByHost => host_amd,
            NoLiveQuads::None => false,
            NoLiveQuads::All => true,
            NoLiveQuads::Named(named) => named.binary_search(&hash).is_ok(),
        }
    }

    /// What the translation cache keys: nothing when no program is taken, so the keys of
    /// the hosts and runs it changes nothing for stay as they were.
    fn key(&self, host_amd: bool) -> Option<String> {
        match self {
            NoLiveQuads::ByHost => host_amd.then(|| "all".to_owned()),
            NoLiveQuads::None => None,
            NoLiveQuads::All => Some("all".to_owned()),
            NoLiveQuads::Named(named) => {
                Some(named.iter().map(|h| format!("{h:016x}")).collect::<Vec<_>>().join(","))
            }
        }
    }
}

fn no_live_quads_read() -> &'static (NoLiveQuads, Vec<String>) {
    static ASKED: std::sync::OnceLock<(NoLiveQuads, Vec<String>)> = std::sync::OnceLock::new();
    ASKED.get_or_init(|| read_no_live_quads(std::env::var("HLE_NO_LIVE_QUADS").ok().as_deref()))
}

fn no_live_quads() -> &'static NoLiveQuads {
    &no_live_quads_read().0
}

/// The entries of `HLE_NO_LIVE_QUADS` that were not read (no program hash, no word for every
/// program), as written: for the log, which this crate does not write.
pub fn no_live_quads_unread() -> &'static [String] {
    &no_live_quads_read().1
}

/// `HLE_NO_LIVE_QUADS` as it comes out on this host ([`NoLiveQuads`]), for the translation
/// cache's key and the log: `all`, a list of hashes, or nothing. The host's vendor is read
/// at each call (`set_host_amd`, when the host device is made), not kept.
pub fn no_live_quads_key() -> Option<String> {
    no_live_quads().key(live_quads_host())
}

/// `HLE_KILLS_GO_ON`: the pixel programs whose killed lanes go on with their quad
/// ([`structure::live_quad_sources`]) that are translated with every lane going on past the
/// kill, the killed ones until the export ([`lower::with_kills_going_on`]). Read as
/// `HLE_NO_LIVE_QUADS` is (`0`, `all`, a list of program hashes); unset (or not readable),
/// the programs `HLE_NO_LIVE_QUADS` takes ([`kills_go_on_takes`]): every one on an AMD host
/// under Windows by default, so the form leaving at the kill is left only to the programs
/// that do not translate so. It wins over `HLE_NO_LIVE_QUADS` for the programs it takes.
///
/// A third form beside the two of [`NoLiveQuads`]: as the first, a lane that goes on past a
/// kill has its quad partners, so a sample past the kill has its derivatives (with the lanes
/// leaving at the kill, the form an AMD host takes, it has not: the level of detail of a
/// texture sampled past a kill is undefined in the pixels beside a killed one, which shows as
/// coarse blocks around alpha-tested foliage); as the second, no lane reads the live bits of
/// its quad (`isHelperLane`, four `QuadReadLaneAt`) and none leaves at the kill: the two
/// things the first form does where the AMD Windows driver removed the device (#353).
fn kills_go_on() -> &'static NoLiveQuads {
    &kills_go_on_read().0
}

/// `HLE_KILLS_GO_ON` as read once: what it takes and the entries that were not read.
fn kills_go_on_read() -> &'static (NoLiveQuads, Vec<String>) {
    static ASKED: std::sync::OnceLock<(NoLiveQuads, Vec<String>)> = std::sync::OnceLock::new();
    ASKED.get_or_init(|| read_kills_go_on_with_unread(std::env::var("HLE_KILLS_GO_ON").ok().as_deref()))
}

/// The entries of `HLE_KILLS_GO_ON` that were not read (no program hash, no word for every
/// program), as written: for the log, so a mistyped hash does not leave the shader unchanged
/// unseen.
pub fn kills_go_on_unread() -> &'static [String] {
    &kills_go_on_read().1
}

/// [`NoLiveQuads`] of a `HLE_KILLS_GO_ON` value: read as `HLE_NO_LIVE_QUADS` is; unset or not
/// readable it is [`NoLiveQuads::ByHost`], which here means "the programs `HLE_NO_LIVE_QUADS`
/// takes" ([`kills_go_on_takes`]).
#[cfg(test)]
fn read_kills_go_on(value: Option<&str>) -> NoLiveQuads {
    read_kills_go_on_with_unread(value).0
}

/// [`read_kills_go_on`] and the entries that were not read.
fn read_kills_go_on_with_unread(value: Option<&str>) -> (NoLiveQuads, Vec<String>) {
    read_no_live_quads(value)
}

/// Whether `HLE_KILLS_GO_ON` takes the program `hash`: as asked, or, unset, as
/// `HLE_NO_LIVE_QUADS` takes it on this host (`no_live_quads`: what it takes on an AMD host
/// by default, or as set).
fn kills_go_on_takes(hash: u64) -> bool {
    kills_go_on_takes_with(kills_go_on(), no_live_quads(), live_quads_host(), hash)
}

/// [`kills_go_on_takes`] of given values, for tests.
fn kills_go_on_takes_with(going_on: &NoLiveQuads, leaving: &NoLiveQuads, amd: bool, hash: u64) -> bool {
    match going_on {
        NoLiveQuads::ByHost => leaving.takes(amd, hash),
        asked => asked.takes(amd, hash),
    }
}

/// `HLE_KILLS_GO_ON` as it comes out on this host, for the log: `all`, a list of hashes, or
/// nothing; unset, what `HLE_NO_LIVE_QUADS` takes here.
pub fn kills_go_on_key() -> Option<String> {
    match kills_go_on() {
        NoLiveQuads::ByHost => no_live_quads_key(),
        asked => asked.key(false),
    }
}

/// The host [`NoLiveQuads::ByHost`] takes programs on: an AMD card under Windows only. The
/// device losses it avoids were AMD's Windows driver's (`amdxc64`); under Wine the programs go
/// to vkd3d-proton and RADV/ACO, which run the first form, and the other form there gives the
/// quad partners of killed lanes undefined derivatives (rainbow glass and lamps on an RX 9070 XT
/// under Proton). As `HLE_LOOP_EXIT` and `HLE_JOIN_EDGES`, measured on Windows only.
fn live_quads_host() -> bool {
    lower::host_is_amd() && !on_wine()
}

/// [`translate`] with every pixel program's killed lanes leaving at the kill, whatever
/// `HLE_NO_LIVE_QUADS` says: the form [`NoLiveQuads`] picks, for tools and tests.
pub fn translate_leaving_at_kills(container: &[u8]) -> Result<HostShader, ShaderError> {
    let c = Container::parse(container)?;
    let native = translated_program(&c)?;
    let p = crate::spill::build(&native)?;
    FELL_BACK.with(|f| f.set(None));
    structure::without_live_quads(|| translate_structured(&c, &native, &p))
}

/// [`translate`] with every lane of a pixel program going on past its kills, whatever the
/// switches say: the form `HLE_KILLS_GO_ON` picks, for tools and tests.
pub fn translate_going_on_past_kills(container: &[u8]) -> Result<HostShader, ShaderError> {
    let c = Container::parse(container)?;
    let native = translated_program(&c)?;
    let p = crate::spill::build(&native)?;
    FELL_BACK.with(|f| f.set(None));
    lower::with_kills_going_on(|| translate_structured(&c, &native, &p))
}

/// [`translate`] of the program built. A pixel program whose killed lanes go on with their
/// quad ([`structure::live_quad_sources`]) and does not translate so is translated with them
/// leaving at the kill ([`structure::without_live_quads`]), as before they went on; so is
/// one `HLE_NO_LIVE_QUADS` takes ([`NoLiveQuads`]), without the first form being tried.
fn translate_built(c: &Container, native: &NativeProgram, p: &ir::Program) -> Result<HostShader, ShaderError> {
    FELL_BACK.with(|f| f.set(None));
    if native.stage != HwStage::Ps {
        // Whole-quad mode is a pixel program's: no other stage has a kill that goes on.
        return structure::without_live_quads(|| translate_structured(c, native, p));
    }
    if kills_go_on_takes(by_hash::hash(c)) && !structure::live_quad_sources(p).is_empty() {
        // Every lane goes on past the kills; a program that does not translate so leaves at
        // them, as one that does not translate in the first form does.
        return match lower::with_kills_going_on(|| translate_structured(c, native, p)) {
            Err(e) => {
                FELL_BACK.with(|f| f.set(Some(e)));
                structure::without_live_quads(|| translate_structured(c, native, p))
            }
            r => r,
        };
    }
    if no_live_quads().takes(live_quads_host(), by_hash::hash(c)) && !structure::live_quad_sources(p).is_empty() {
        return structure::without_live_quads(|| translate_structured(c, native, p));
    }
    match translate_structured(c, native, p) {
        Err(e) if !structure::live_quad_sources(p).is_empty() => {
            FELL_BACK.with(|f| f.set(Some(e)));
            structure::without_live_quads(|| translate_structured(c, native, p))
        }
        r => r,
    }
}

thread_local! {
    /// Why the last [`translate_built`] on this thread left its killed lanes leaving at the
    /// kill, if it did ([`live_quads_fell_back`]).
    static FELL_BACK: std::cell::Cell<Option<ShaderError>> = const { std::cell::Cell::new(None) };
}

/// Whether the last translation on this thread fell back to killed lanes leaving at the kill,
/// with the error of the attempt that had them go on; taken once.
pub fn live_quads_fell_back() -> Option<ShaderError> {
    FELL_BACK.take()
}

/// Restarts of the lowering saved on this thread since the last call, by gathering every
/// join a pass finds without a DXIL form (`HLE_LOWER_BATCH`), taken.
pub fn lowering_restarts_saved() -> u64 {
    lower::take_restarts_saved()
}

/// The kills of the last emission on this thread ([`emit`]) whose branch a lane takes by its
/// quad ([`structure::live_quad_sources`]): those where a quad with no live lane leaves, and
/// those where every lane goes on (the kill sits where a quad's lanes may be apart).
pub fn live_quads_lowered() -> [u32; 2] {
    lower::take_live_quads()
}

/// The kills of `container`'s pixel program whose killed lanes go on with their quad
/// ([`structure::live_quad_sources`]): mask operations whose result an `s_wqm` reads and whose
/// SCC a branch reads. Zero for any other program, and for one that does not build.
pub fn live_quad_kills(container: &[u8]) -> usize {
    let Ok(c) = Container::parse(container) else { return 0 };
    let Ok(native) = translated_program(&c) else { return 0 };
    if native.stage != HwStage::Ps {
        return 0;
    }
    let Ok(p) = crate::spill::build(&native) else { return 0 };
    let sources = structure::live_quad_sources(&p);
    let read: std::collections::HashSet<_> = p
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter(|i| i.name().starts_with("s_cbranch_scc"))
        .filter_map(|i| i.read(ir::Reg::Scc))
        .collect();
    p.blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter(|i| i.write(ir::Reg::Scc).is_some_and(|s| read.contains(&s)))
        .filter(|i| i.writes.iter().any(|&(r, v)| matches!(r, ir::Reg::S(_)) && sources.contains(&v)))
        .count()
}

/// The instructions of `container`'s program that read other lanes as the console's lanes:
/// [pixel reads within a quad, compute samples with implicit derivatives, `ds_bpermute_b32` in a
/// compute wave of 64] ([`lower::lane_reads`]). Zeros for a program that does not build.
pub fn lane_reads(container: &[u8]) -> [usize; 3] {
    let Ok(c) = Container::parse(container) else { return [0; 3] };
    let Ok(native) = translated_program(&c) else { return [0; 3] };
    let Ok(p) = crate::spill::build(&native) else { return [0; 3] };
    lower::lane_reads(&p, native.stage, native.wave64)
}

/// [`translate_built`] of one structurisation.
fn translate_structured(c: &Container, native: &NativeProgram, p: &ir::Program) -> Result<HostShader, ShaderError> {
    // Structurisation first: tracing per-lane descriptors needs it (its
    // failure is reported after the earlier stages').
    let st = structure::structure(p);
    let res = resource::track(p, &native.layout, native.stage, st.as_ref().ok())?;
    let io = io::raise(p, native)?;
    let st = st?;
    emit(c, native, p, &st, &io, &res)
}

/// Emits a program whose earlier stages already ran.
pub fn emit(
    c: &Container,
    native: &NativeProgram,
    p: &ir::Program,
    st: &structure::Structured,
    io: &io::Io,
    res: &resource::Resources,
) -> Result<HostShader, ShaderError> {
    let _zone = hle_tracy::zone!("shader: emit");
    ir::with_gone(by_hash::stripped_gone(c), || {
        match emit_forms(c, native, p, st, io, res) {
            // A descriptor only measured: once more with eight-dword loads taken for 2D
            // images ([`lower::with_measured_descriptors`]).
            Err(ShaderError::Unsupported { what, .. }) if what == lower::ONLY_DATA => {
                lower::with_measured_descriptors(|| emit_forms(c, native, p, st, io, res))
            }
            r => r,
        }
    })
}

/// [`emit`]: the forms tried.
fn emit_forms(
    c: &Container,
    native: &NativeProgram,
    p: &ir::Program,
    st: &structure::Structured,
    io: &io::Io,
    res: &resource::Resources,
) -> Result<HostShader, ShaderError> {
    // (what an earlier program's lowering on this thread left behind)
    lower::take_needs();
    lower::take_live_quads();
    // the rules of this one program, for every form of it tried below
    let _rules = by_hash::enter(by_hash::rules(c));
    let _hash = by_hash::enter_hash(by_hash::hash(c));
    // and its lowering details by its own hash ([`by_hash::Lowering`])
    let _lowering = by_hash::enter_lowering(by_hash::lowering(c));
    // A program named in [`by_hash`]: each host wave as a wave of its own, where its wave-wide
    // values are the allocation idiom's ([`lower::wave_local`]), before the form that has the
    // two host waves exchange them.
    if by_hash::rule(c) == Some(by_hash::Rule::LocalWaves)
        && native.stage == HwStage::Cs
        && native.wave64
        && host_uses_wave32()
        && lower::wave_local(p, st).is_ok()
    {
        let local = lower::with_local_waves(|| emit_program(c, native, p, st, io, res));
        if matches!(&local, Ok((_, wave)) if *wave != Some(64)) {
            return local.map(|(shader, _)| shader);
        }
    }
    let original = emit_program(c, native, p, st, io, res);
    if native.stage == HwStage::Cs
        && matches!(&original, Err(ShaderError::Unsupported { what, .. }) if *what == lower::IEEE_WAVE)
    {
        // A host lane cannot have its own MODE bit. Start from the original program and
        // widen all its lane branches, including those choosing an SGPR written to MODE.
        let wide: Vec<_> = lower::ieee_lane_branches(st).collect();
        if !wide.is_empty() && wide.iter().all(|&b| st.wave_any[b].is_some()) {
            let (shader, wave) = widen_with(c, native, p, false, wide, Some((st, io, res)))?;
            if !(native.wave64 && host_uses_wave32() && wave == Some(64)) {
                return Ok(shader);
            }
        }
        return original.map(|(shader, _)| shader);
    }
    // A console wave64 compute program on a host that runs the console's waves (64 lanes,
    // AMD) refused where not every lane runs: once more without its early-outs, then
    // without its skips, as the 32-lane forms below do. Only for programs that do not
    // translate otherwise; every other program's translation stays as it was.
    if !host_uses_wave32()
        && native.stage == HwStage::Cs
        && native.wave64
        && matches!(&original, Err(ShaderError::Unsupported { what, .. }) if lower::needs_every_lane(what))
    {
        for form in [ir::without_early_outs(p), ir::without_skips(p, false), ir::without_skips(p, true)] {
            let Some(p) = form else { continue };
            let Ok(st) = structure::structure(&p) else { continue };
            let Ok(io) = io::raise(&p, native) else { continue };
            let Ok(res) = resource::track(&p, &native.layout, native.stage, Some(&st)) else { continue };
            let again = emit_program(c, native, &p, &st, &io, &res);
            if again.is_ok() {
                return again.map(|(shader, _)| shader);
            }
        }
    }
    // A console wave64 compute program on a host of 32-lane waves that
    // still needs 64 lanes, or whose cross-lane code sits where not every
    // lane runs: once more with its early-outs left out
    // ([`ir::without_early_outs`]), which is what usually keeps the whole
    // body from being a block every lane runs.
    let stuck = match &original {
        Ok((_, wave)) => *wave == Some(64),
        Err(ShaderError::Unsupported { what, .. }) => lower::needs_every_lane(what),
        Err(_) => false,
    };
    // (a mask with lanes elsewhere is only helped by the exact forms: not by each half-wave
    // on its own)
    let exact_only = matches!(&original, Err(ShaderError::Unsupported { what, .. }) if *what == lower::MASK_ELSEWHERE);
    // NVIDIA-ONLY BEGIN
    // A lane-pair refusal that names a descriptor only measured (`lower::ONLY_DATA`): [`emit`]
    // retries on that refusal alone, so it must reach the program's final result rather than be
    // dropped when the later forms do not take the program ([`settled`]).
    let mut paired_err: Option<(usize, &'static str)> = None;
    // NVIDIA-ONLY END
    if stuck && native.stage == HwStage::Cs && native.wave64 && host_uses_wave32() {
        let done = |r: &Result<(HostShader, Option<u32>), ShaderError>| matches!(r, Ok((_, wave)) if *wave != Some(64));
        // A program named in [`by_hash`]: as the console runs it, two console lanes to a
        // host thread ([`lane_pairs`]).
        if by_hash::rule(c) == Some(by_hash::Rule::LanePairs) {
            let paired = lane_pairs(c, native, p);
            if done(&paired) {
                return paired.map(|(shader, _)| shader);
            }
            // NVIDIA-ONLY BEGIN
            if lower::lane_fixes() {
                paired_err = lane_pair_data_refusal(&paired);
            }
            // NVIDIA-ONLY END
        }
        // Each host wave as a wave of its own (`lower::with_local_waves`),
        // for programs still stopped where not every lane runs. Where the
        // wave operations are the allocation idiom ([`lower::wave_local`])
        // that is exact. Other programs are taken the same way last of all,
        // each half-wave giving its own results (approximate: a tile-wide
        // result becomes two half-tile ones).
        let idiom = |p: &ir::Program, st: &structure::Structured| match lower::wave_local(p, st) {
            Ok(()) => true,
            Err(_) => false,
        };
        // The program in two other forms: without its early-outs, and
        // without any branch that only skips code no lane is left for.
        let form = |p: Option<ir::Program>| {
            p.and_then(|p| {
                let st = structure::structure(&p).ok()?;
                let io = io::raise(&p, native).ok()?;
                let res = resource::track(&p, &native.layout, native.stage, Some(&st)).ok()?;
                Some((p, st, io, res))
            })
        };
        // A program named in [`by_hash`]: as the console runs it. No skip is left out (a
        // lane the console keeps out of a region stays out of it), the per-lane branches
        // around its cross-lane code are the whole wave's ([`widen`]), and the two host
        // waves exchange there.
        // NVIDIA-ONLY BEGIN
        // A shadow mask program ([`by_hash::PAIRED_MASKS`]) on an NVIDIA host: first as lane
        // pairs with its group memory, its group being one console wave; else as before.
        if by_hash::paired_masks(c) {
            let paired = bitcode::with_shared_lanes(|| lane_pairs(c, native, p));
            if done(&paired) {
                return paired.map(|(shader, _)| shader);
            }
            // (`HLE_PAIRED_WHY=1`: why the pairing did not take it, on stderr)
            if std::env::var("HLE_PAIRED_WHY").is_ok_and(|v| v.trim() == "1") {
                match &paired {
                    Err(e) => eprintln!("paired masks {:016x}: refused: {e}", by_hash::hash(c)),
                    Ok((_, wave)) => eprintln!("paired masks {:016x}: wave {wave:?}", by_hash::hash(c)),
                }
            }
        }
        // NVIDIA-ONLY END
        if by_hash::rule(c) == Some(by_hash::Rule::WaveWide) {
            let again = widen(c, native, p, false, Some((st, io, res)));
            if done(&again) {
                return again.map(|(shader, _)| shader);
            }
        }
        // A program named in [`by_hash`]: as the console runs it. No skip is left out (a
        // lane the console keeps out of a region stays out of it), the per-lane branches
        // around its cross-lane code are the whole wave's ([`widen`]), the two host waves
        // exchange there, and first-lane reads of values made of scalars need no exchange
        // ([`lower::with_made`]).
        if by_hash::rule(c) == Some(by_hash::Rule::WaveWideMade) {
            let again = lower::with_made(|| widen(c, native, p, false, Some((st, io, res))));
            if done(&again) {
                return again.map(|(shader, _)| shader);
            }
        }
        // (each made where it is first tried: a program the first form takes never makes the
        // second; `form` reads nothing the lowering of the first changes)
        let mut forms = [None, None];
        for (n, f) in forms.iter_mut().enumerate() {
            *f = form(if n == 0 { ir::without_early_outs(p) } else { ir::without_skips(p, false) });
            if let Some((p, st, io, res)) = f {
                let again = emit_program(c, native, p, st, io, res);
                if done(&again) {
                    return again.map(|(shader, _)| shader);
                }
            }
        }
        // The form with every skip left out that the code after it cannot see
        // ([`ir::without_skips`]): made where it is first tried (below), taken again last.
        let mut deep = None;
        // exact first: each host wave on its own where that is exact (the idiom, every
        // form; no barriers), then the other exact forms; then approximate
        for exact in [true, false] {
            if !exact {
                // Before anything approximate, the exact forms that cost group barriers.
                // Every skip left out that the code after it cannot see
                // ([`ir::without_skips`], `deep`): most of the body is then code every
                // lane runs, where the two host waves can exchange.
                let deep = deep.get_or_insert_with(|| form(ir::without_skips(p, true)));
                if let Some((p, st, io, res)) = &*deep {
                    let again = emit_program(c, native, p, st, io, res);
                    if done(&again) {
                        return again.map(|(shader, _)| shader);
                    }
                }
                // A program named in [`by_hash`]: as the console runs it. The branches around
                // its wave-wide values are taken by the whole console wave ([`widen`], on the
                // program as it is: no skip is left out, so a wave with no lane left for a
                // region stays out of it as on the console), and the two host waves exchange
                // those values there.
                if by_hash::rule(c) == Some(by_hash::Rule::ConsoleBranches) {
                    let again = lower::with_console_branches(|| widen(c, native, p, true, None));
                    if done(&again) {
                        return again.map(|(shader, _)| shader);
                    }
                }
            }
            if exact_only {
                continue;
            }
            // The program as it is before its other forms: a host wave on
            // its own may leave at an early-out as the console's wave does,
            // so nothing is gained by leaving the early-outs out, and
            // without them the lanes and groups the console drops after a
            // few loads walk every loop on whatever their records hold
            // (CS_Prop_BatchCull and CS_Tree_BatchCull: counts and offsets
            // read from the heap, in loops nested three deep).
            if idiom(p, st) == exact {
                let local = lower::with_local_waves(|| emit_program(c, native, p, st, io, res));
                if done(&local) {
                    return local.map(|(shader, _)| shader);
                }
            }
            for f in &forms {
                if let Some((p, st, io, res)) = f
                    && idiom(p, st) == exact
                {
                    let local = lower::with_local_waves(|| emit_program(c, native, p, st, io, res));
                    if done(&local) {
                        return local.map(|(shader, _)| shader);
                    }
                }
            }
        }
        if !exact_only {
            // Last: every mask and lane read per host wave.
            for (p, st, io, res) in forms.iter().flatten() {
                let local = lower::with_local_waves_any(|| emit_program(c, native, p, st, io, res));
                if done(&local) {
                    return local.map(|(shader, _)| shader);
                }
            }
            let local = lower::with_local_waves_any(|| emit_program(c, native, p, st, io, res));
            if done(&local) {
                return local.map(|(shader, _)| shader);
            }
        }
        // Last of all: the per-lane branches around the places still stopped taken as the
        // console takes them, by the whole wave at once ([`widen`]), at two group barriers per
        // such branch, for a program every other form left at 64 lanes. It comes after every
        // other form because it puts group barriers inside branches and loops, and four runs
        // lost the card in a submission of two programs that had just moved to it
        // (`ptfx_CS_lightAtlas_Sprite` and `_Trail`); those programs are taken by an earlier
        // form and never get here. A program left at 64 lanes is refused by a host of 32-lane
        // waves (its pipeline fails, E_INVALIDARG on an RTX 5070), so it never runs either
        // way. On an RTX 5070 this brings `CS_Tiling_Generate_Opaque` and `CS_Visibility` to
        // 32 lanes.
        let deep = deep.get_or_insert_with(|| form(ir::without_skips(p, true)));
        let bases = [
            deep.as_ref().map(|f| &f.0),
            forms[1].as_ref().map(|f| &f.0),
            forms[0].as_ref().map(|f| &f.0),
            Some(p),
        ];
        if let Some(base) = bases.into_iter().flatten().next() {
            let first = std::ptr::eq(base, p).then_some((st, io, res));
            let again = widen(c, native, base, false, first);
            if done(&again) {
                return again.map(|(shader, _)| shader);
            }
        }
        // Still at 64 lanes: the host refuses the pipeline (E_INVALIDARG) and the program
        // never runs. Once more without the cautious half of the stall guard of
        // `ir::without_skips` (a skip kept in front of any region that reads lanes and has a
        // loop; one in front of a loop that provably never ends for an empty wave stays): with
        // it CS_CalcRasterClassificationListCounts (eae3498e6553afa8) and its two variants
        // (67353810417f6c19, 4e9b58cc637d9272) keep the skip in front of the thread-0 prefix sum
        // over the group's waves (0xfb8 in eae3...), whose two loops are bounded by scalar
        // counters and end on any wave, and an RTX 4070 refused all three.
        if matches!(&original, Ok((_, Some(64)))) {
            if ir::stall_guard_off() {
                ir::note_still_wide();
            } else {
                let (again, wide) =
                    ir::without_stall_guard(|| emit_forms(c, native, p, st, io, res));
                if again.is_ok() && !wide {
                    return again;
                }
            }
        }
    }
    // SCC of a mask operation joined with a scalar test behind a per-lane skip (the 32-lane
    // trace programs), or a scalar descriptor joined there (`lower::Lower::split_join`): right
    // once the wave takes that skip together ([`widen`]; the lowering has named the skipped
    // blocks).
    let original = match original {
        Err(ShaderError::Unsupported { what, .. })
            if native.stage == HwStage::Cs && what == lower::LANE_MASK =>
        {
            let initial_needs = lower::take_needs();
            let initial_wide = if initial_needs.is_empty() {
                Vec::new()
            } else {
                lower::branches_around_of(p, st, res, &initial_needs).unwrap_or_default()
            };
            let again = widen_with(c, native, p, false, initial_wide, Some((st, io, res)));
            match again {
                Ok(_) => again,
                // (a descriptor joined after a per-lane skip: each lane's own, non-uniform,
                // rather than no translation)
                Err(_) => lower::with_split_joins(|| emit_program(c, native, p, st, io, res)),
            }
        }
        other => other,
    };
    let original = original.map(|(shader, _)| shader);
    // NVIDIA-ONLY BEGIN
    let r = (|| -> Result<HostShader, ShaderError> {
    // NVIDIA-ONLY END
    // Retry unsupported programs only. Threading can separate an unknown
    // register value from its apparent use on a mutually exclusive path.
    if !matches!(original, Err(ShaderError::Unsupported { .. })) {
        return original;
    }
    let edges = threading::constant_edges(p, st);
    if edges.is_empty() {
        return original;
    }
    let p = ir::thread_edges(p, &edges)?;
    let st = structure::structure(&p)?;
    let io = io::raise(&p, native)?;
    let res = resource::track(&p, &native.layout, native.stage, Some(&st))?;
    match emit_program(c, native, &p, &st, &io, &res) {
        // (a descriptor joined after a per-lane skip, as above: each lane's own rather than
        // no translation)
        Err(ShaderError::Unsupported { what, .. }) if what == lower::LANE_MASK => {
            lower::with_split_joins(|| emit_program(c, native, &p, &st, &io, &res))
        }
        r => r,
    }
    .map(|(shader, _)| shader)
    // NVIDIA-ONLY BEGIN
    })();
    settled(r, paired_err)
    // NVIDIA-ONLY END
}
// NVIDIA-ONLY BEGIN

/// The refusal [`lane_pairs`] gives when it is the one [`emit`] retries: a descriptor read only
/// as data ([`lower::ONLY_DATA`]), with the place it was refused at. Every other refusal names
/// nothing the retry acts on, and a success refuses nothing, so both give none and the later
/// forms keep their own refusals. (Community fix.)
fn lane_pair_data_refusal(paired: &Result<(HostShader, Option<u32>), ShaderError>) -> Option<(usize, &'static str)> {
    match paired {
        Err(ShaderError::Unsupported { offset, what }) if *what == lower::ONLY_DATA => Some((*offset, *what)),
        _ => None,
    }
}

/// The program's final result with a lane-pair [`lower::ONLY_DATA`] refusal preferred over any
/// other refusal, at the place that refusal was given: [`emit`] retries that refusal alone with
/// [`lower::with_measured_descriptors`], so dropping it here would leave the retry never taken.
/// A success and a refusal with no such lane-pair refusal pass through as they are.
fn settled(r: Result<HostShader, ShaderError>, paired_err: Option<(usize, &'static str)>) -> Result<HostShader, ShaderError> {
    match (r, paired_err) {
        (Err(ShaderError::Unsupported { .. }), Some((offset, what))) => Err(ShaderError::Unsupported { offset, what }),
        (r, _) => r,
    }
}
// NVIDIA-ONLY END

#[cfg(test)]
thread_local! {
    /// How many branches the last [`widen`] on this thread took wave-wide, for tests.
    pub(super) static WIDENED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The refusal text of [`BARRIER_IN_WIDE`].
const BARRIER_IN_WIDE_WHAT: &str =
    "a group barrier in a wave-wide branch in a thread group of several console waves";

/// What [`widen`] stops with for a group barrier in a widened branch's region in a thread group
/// of several console waves.
const BARRIER_IN_WIDE: ShaderError = ShaderError::Unsupported {
    offset: 0,
    what: BARRIER_IN_WIDE_WHAT,
};

/// Whether a group barrier (`s_barrier`) is in a widened branch's region or its loop header
/// reached again from that region. With an indirect exit, any group barrier is considered guarded.
fn barrier_in_wide(
    p: &ir::Program,
    st: &structure::Structured,
    wide: &std::collections::HashSet<usize>,
) -> bool {
    let barrier = |blk: &ir::Block| blk.insts.iter().any(|i| i.name() == "s_barrier");
    if wide.is_empty() || !p.blocks.iter().any(barrier) {
        return false;
    }
    let Some(regions) = lower::branch_regions(st, true) else {
        return true;
    };
    let can_reach = |starts: &[usize], target: usize| -> bool {
        let mut seen = vec![false; st.exits.len()];
        let mut stack = Vec::new();
        for &from in starts {
            match st.exits.get(from) {
                Some(&structure::LaneExit::Jump(t)) => stack.push(t),
                Some(&structure::LaneExit::Branch { taken, not_taken, .. }) => {
                    stack.push(taken);
                    stack.push(not_taken);
                }
                Some(&structure::LaneExit::Indirect) => return true,
                _ => {}
            }
        }
        while let Some(u) = stack.pop() {
            if u == target {
                return true;
            }
            if u >= seen.len() {
                return true;
            }
            if seen[u] {
                continue;
            }
            seen[u] = true;
            match st.exits[u] {
                structure::LaneExit::Jump(t) => stack.push(t),
                structure::LaneExit::Branch { taken, not_taken, .. } => {
                    stack.push(taken);
                    stack.push(not_taken);
                }
                structure::LaneExit::Indirect => return true,
                _ => {}
            }
        }
        false
    };
    regions.into_iter().filter(|(b, _)| wide.contains(b)).any(|(d, region)| {
        region
            .iter()
            .enumerate()
            .any(|(blk, &inside)| inside && p.blocks.get(blk).is_some_and(barrier))
            || (p.blocks.get(d).is_some_and(barrier)
                && (region.get(d).copied().unwrap_or(true) || {
                    let starts: Vec<usize> = (0..st.exits.len())
                        .filter(|&b| b == d || region.get(b).copied().unwrap_or(true))
                        .collect();
                    can_reach(&starts, d)
                }))
    })
}

/// `p` (a console wave64 compute program on a host of 32-lane waves) with the per-lane
/// branches around its cross-lane code taken wave-wide ([`structure::structure_wide`]): the
/// lowering names the blocks where the two host waves must meet and could not
/// (`lower::take_needs`), the branches whose regions hold them are widened, and so on until
/// it translates or a branch cannot be widened. Only where a thread group is one console
/// wave: with several, the waves of a group would decide differently and a barrier inside
/// such a branch would wait for threads that never come.
///
/// A program whose console waves are the host's (the first arm of [`widen_with`]) is taken
/// wave-wide in a group of several waves too: each wave then takes a widened branch on its
/// own, as the console's waves do, and nothing has the waves meet. That holds only while no
/// group barrier (`s_barrier`) stands in a widened branch's region or a loop header it can
/// reach again. A wave that skips the region or exits the loop could leave the others waiting.
/// Widening then stops with [`BARRIER_IN_WIDE`] and `emit_forms` tries the program's other forms.
///
/// `per_lane_resources`: the resources are tracked on the per-lane form of the program
/// instead of the widened one. A waterfall loop is proven on what a lane knows where it
/// enters the loop ([`resource::track`]); inside a widened branch a lane knows nothing of
/// its own EXEC bit, the proof fails, and the loop's first-lane read would be exchanged
/// between the host waves inside a loop each lane leaves on its own. The loop is the same
/// console code either way: a lane in EXEC is served on the pass that reads its own value,
/// and a lane outside EXEC (which the per-lane form does not bring there) has every
/// instruction of the loop masked off and leaves after one pass.
fn widen(
    c: &Container,
    native: &NativeProgram,
    p: &ir::Program,
    per_lane_resources: bool,
    first: Option<(&structure::Structured, &io::Io, &resource::Resources)>,
) -> Result<(HostShader, Option<u32>), ShaderError> {
    widen_with(c, native, p, per_lane_resources, Vec::new(), first)
}

/// [`widen`], with the branches of `initial_wide` wide from the first round on (stopping with
/// [`BARRIER_IN_WIDE`] on the first round too when one holds a group barrier in a group of
/// several console waves). `first`: the caller's structure, IO and resources of `p`
/// (`structure(p)`, no branch wide), taken for the first round when it has none wide rather
/// than made again.
fn widen_with(
    c: &Container,
    native: &NativeProgram,
    p: &ir::Program,
    per_lane_resources: bool,
    initial_wide: Vec<usize>,
    first: Option<(&structure::Structured, &io::Io, &resource::Resources)>,
) -> Result<(HostShader, Option<u32>), ShaderError> {
    const NOT: ShaderError = ShaderError::Unsupported {
        offset: 0,
        what: "wave-wide branches in a thread group of several console waves",
    };
    #[cfg(test)]
    WIDENED.set(0);
    match native.io {
        // (a program whose waves are the host's meets no one: no barrier, any group)
        crate::native::StageIo::Cs(_) if !(native.wave64 && host_uses_wave32()) => {}
        crate::native::StageIo::Cs(cs) if cs.threads.iter().product::<u32>() == 64 => {}
        _ => return Err(NOT),
    }
    // (a thread group of several console waves: see `widen`)
    let several_waves = match native.io {
        crate::native::StageIo::Cs(cs) => {
            cs.threads.iter().product::<u32>() > if native.wave64 { 64 } else { 32 }
        }
        _ => false,
    };
    let mut wide: std::collections::HashSet<usize> = initial_wide.into_iter().collect();
    let per_lane = if per_lane_resources {
        let st = structure::structure(p)?;
        Some(resource::track(p, &native.layout, native.stage, Some(&st))?)
    } else {
        None
    };
    // (a first round with no branch wide is `structure(p)`: the caller's, when it has it)
    let mut first = first.filter(|_| !per_lane_resources && wide.is_empty());
    // `io::raise` of `p` (no branch made wide changes it), raised where the first round
    // without the caller's asks for it and kept for every round after.
    let mut raised: Option<io::Io> = None;
    loop {
        let (made_st, tracked);
        let (st, io, res) = match first.take() {
            Some(f) => f,
            None => {
                made_st = structure::structure_wide(p, &wide)?;
                if raised.is_none() {
                    raised = Some(io::raise(p, native)?);
                }
                let made_io = raised.as_ref().expect("raised above");
                let res = match &per_lane {
                    Some(res) => res,
                    None => {
                        tracked = resource::track(p, &native.layout, native.stage, Some(&made_st))?;
                        &tracked
                    }
                };
                (&made_st, made_io, res)
            }
        };
        if several_waves && barrier_in_wide(p, st, &wide) {
            #[cfg(test)]
            WIDENED.set(0);
            return Err(BARRIER_IN_WIDE);
        }
        lower::take_needs();
        let r = emit_program(c, native, p, st, io, res);
        let needs = lower::take_needs();
        // (or translated for 64-lane waves still: shared memory read and written where not
        // every lane runs, whose blocks the lowering names too)
        let stuck = matches!(&r, Err(ShaderError::Unsupported { what, .. })
                if lower::needs_every_lane(what) || *what == lower::LANE_MASK && !needs.is_empty())
            || matches!(&r, Ok((_, Some(64)))) && !needs.is_empty();
        if !stuck {
            // The console-wave form ([`lower::with_made`]) gives every thread the console
            // wave's scalars only if none written where some lanes run is read where the
            // others run too (a thread that skipped the writer would hold another value):
            // refused otherwise.
            if lower::made_on() && r.is_ok() {
                let escapes = lower::scalar_escapes(p, st);
                if escapes.is_none_or(|e| !e.is_empty()) {
                    return Err(ShaderError::Unsupported {
                        offset: 0,
                        what: "a scalar written where some lanes run, read where the others run",
                    });
                }
            }
            #[cfg(test)]
            WIDENED.set(wide.len());
            return r;
        }
        let more: Vec<usize> = lower::branches_around_of(p, st, res, &needs)
            .unwrap_or_default()
            .into_iter()
            .filter(|b| !wide.contains(b))
            .collect();
        if more.is_empty() {
            #[cfg(test)]
            WIDENED.set(wide.len());
            return r;
        }
        wide.extend(more);
    }
}

/// The wave-wide retry ([`widen`]) of SCC of a mask operation joined with a scalar test behind a
/// per-lane skip (`lower.rs`: "SCC of a mask operation ... joined with a scalar test"), in thread
/// groups of one console wave and of several, with and without a group barrier in the skipped
/// region.
#[cfg(test)]
mod widen_tests {
    use super::{HostShader, ShaderError};
    use crate::native::{
        ComputeIo, HwStage, NativeProgram, ResourceType, RootParam, RootType, StageIo,
        UsedResource,
    };
    use crate::{io, ir, resource, structure};

    const S_ENDPGM: u32 = 0xBF81_0000;
    const S_BARRIER: u32 = 0xBF8A_0000;
    const VCC_LO: u32 = 106;
    const EXEC_LO: u32 = 126;

    /// SOP1 `s_mov_b32 sdst, src0`.
    const fn s_mov_b32(sdst: u32, src0: u32) -> u32 {
        0xBE80_0000 | sdst << 16 | 0x03 << 8 | src0
    }

    /// SMEM `s_load_dwordx4 s[dst:dst+3], s[base:base+1], 0`.
    const fn s_load_dwordx4(dst: u32, base: u32) -> [u32; 2] {
        [0x3D << 26 | 0x02 << 18 | dst << 6 | (base >> 1), 125 << 25]
    }

    /// The per-lane skip around a mask operation whose SCC ("some lane is left") is read after
    /// the join, as the compiler writes it: `v_cmp_eq_u32 vcc, 0, v0` (lane 0), `s_and_saveexec`
    /// into `s[20..]` (its SCC, no lane, is what the skip brings), `s_cbranch_execz` over the
    /// region, in the region `s_and` of VCC and EXEC into `s[22..]` (its SCC: some lane), then
    /// `s_cselect_b32 s23, 1, 0` after the join, EXEC restored, and `v0 = s23`. `barrier`: an
    /// `s_barrier` in the region after the `s_and`.
    fn scc_after_skip(wave64: bool, barrier: bool) -> Vec<u32> {
        let (saveexec, and, or) = if wave64 {
            (0x24, 0x0F, 0x11)
        } else {
            (0x3C, 0x0E, 0x10)
        };
        let mut body = vec![
            // v_cmp_eq_u32 vcc, 0, v0
            0x7C00_0000 | 0xC2 << 17 | 128,
            // s_and_saveexec s20, vcc
            0xBE80_0000 | 20 << 16 | saveexec << 8 | VCC_LO,
            // s_cbranch_execz over the region
            0xBF80_0000 | 8 << 16 | (1 + u32::from(barrier)),
            // s_and s22, vcc, exec
            0x8000_0000 | and << 23 | 22 << 16 | EXEC_LO << 8 | VCC_LO,
        ];
        if barrier {
            body.push(S_BARRIER);
        }
        body.extend([
            // s_cselect_b32 s23, 1, 0
            0x8000_0000 | 0x0A << 23 | 23 << 16 | 128 << 8 | 129,
            // s_or exec, exec, s20
            0x8000_0000 | or << 23 | EXEC_LO << 16 | 20 << 8 | EXEC_LO,
            // v_mov_b32 v0, s23
            0x7E00_0000 | 0x001 << 9 | 23,
        ]);
        body
    }

    /// A loop that shrinks EXEC on each backedge, with a barrier in its header or at its exit.
    fn scc_in_loop(wave64: bool, barrier_in_header: bool) -> Vec<u32> {
        let mov = if wave64 { 0x04 } else { 0x03 };
        let and = if wave64 { 0x0F } else { 0x0E };
        let inner = scc_after_skip(wave64, false);
        let mut body = vec![
            // Save the original EXEC in s[24..].
            0xBE80_0000 | 24 << 16 | mov << 8 | EXEC_LO,
        ];
        let header = body.len();
        if barrier_in_header {
            body.push(S_BARRIER);
        }
        // s_cbranch_execz to the exit, past the inner skip, the EXEC update and the backedge.
        body.push(0xBF88_0000 | (inner.len() as u32 + 3));
        body.extend(inner);
        body.extend([
            // v_cmp_eq_u32 vcc, 1, v0; s_and exec, vcc, exec
            0x7C00_0000 | 0xC2 << 17 | 129,
            0x8000_0000 | and << 23 | EXEC_LO << 16 | EXEC_LO << 8 | VCC_LO,
        ]);
        // s_branch back to the header.
        let backedge = header as i32 - (body.len() as i32 + 1);
        body.push(0xBF82_0000 | u32::from(backedge as u16));
        // Restore the original EXEC at reconvergence.
        body.push(0xBE80_0000 | EXEC_LO << 16 | mov << 8 | 24);
        if !barrier_in_header {
            body.push(S_BARRIER);
        }
        body
    }

    struct Built {
        native: NativeProgram,
        p: ir::Program,
        st: structure::Structured,
        res: resource::Resources,
        io: io::Io,
    }

    fn empty_container() -> crate::dxbc::Container<'static> {
        crate::dxbc::Container {
            digest: [0; 16],
            version: (0, 0),
            size: 0,
            parts: Vec::new(),
            raw: &[],
        }
    }

    fn build_fixture(body: &[u32], threads: u32, wave64: bool) -> Built {
        let mut words = vec![s_mov_b32(5, 0x80)];
        words.extend_from_slice(&s_load_dwordx4(8, 4));
        words.extend_from_slice(body);
        // buffer_store_dword v0, off, s[8:11], 0
        words.extend([0x38 << 26 | 0x1C << 18, 0x80 << 24 | (8 >> 2) << 16]);
        words.push(S_ENDPGM);
        let native = NativeProgram {
            stage: HwStage::Cs,
            wave64,
            vgprs: 8,
            layout: vec![
                RootParam {
                    root: RootType::Constants,
                    table_offset_dwords: 0,
                    sgprs: 4,
                    base_register: 0,
                    user_data: 0,
                    slot: 0,
                },
                RootParam {
                    root: RootType::Table,
                    table_offset_dwords: 0,
                    sgprs: 1,
                    base_register: 0,
                    user_data: 4,
                    slot: 1,
                },
            ],
            used: vec![UsedResource {
                kind: ResourceType::Uav,
                root: RootType::Table,
                table_offset_dwords: 0,
                lower_bound: 0,
                stride: 0,
                dwords: 4,
                user_data: 4,
                slot: 1,
            }],
            io: StageIo::Cs(ComputeIo {
                rsrc2: 5 << 1,
                threads: [threads, 1, 1],
            }),
            code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
        };
        let p = ir::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
        let st = structure::structure(&p).expect("structure");
        let res = resource::track(&p, &native.layout, native.stage, Some(&st))
            .expect("resource::track");
        let io = io::raise(&p, &native).expect("io::raise");
        Built { native, p, st, res, io }
    }

    fn validate_dxil(dxil: &[u8]) {
        static LOGGED: std::sync::Once = std::sync::Once::new();
        static VALIDATED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let default = super::validator::Validator::default_path();
        match super::validator::Validator::load(default.as_deref()) {
            Ok(mut v) => {
                let mut copy = dxil.to_vec();
                v.validate(&mut copy).expect("DXIL validation failed");
                let count = VALIDATED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                LOGGED.call_once(|| {
                    eprintln!("widen_tests: dxil.dll validator loaded and active (check #{count})");
                });
            }
            Err(err) => {
                assert!(
                    !(cfg!(windows) && default.is_some()),
                    "dxil.dll exists at {default:?} but Validator::load failed: {err}",
                );
            }
        }
    }

    fn with_host_wave32<T>(host_wave32: bool, f: impl FnOnce() -> T) -> T {
        struct Restore(Option<bool>);
        impl Drop for Restore {
            fn drop(&mut self) {
                super::lower::TEST_HOST_WAVE32.set(self.0);
            }
        }
        let _restore = Restore(super::lower::TEST_HOST_WAVE32.replace(Some(host_wave32)));
        f()
    }

    /// Translates `body` in a group of `threads` as [`super::emit`] does, its retries included.
    fn emitted(body: &[u32], threads: u32, wave64: bool) -> Result<HostShader, ShaderError> {
        let b = build_fixture(body, threads, wave64);
        let c = empty_container();
        super::WIDENED.set(0);
        let shader = super::emit(&c, &b.native, &b.p, &b.st, &b.io, &b.res)?;
        validate_dxil(&shader.dxil);
        Ok(shader)
    }

    /// Calls [`super::widen`] directly (`initial_wide = []`).
    fn widened(body: &[u32], threads: u32, wave64: bool) -> Result<HostShader, ShaderError> {
        let b = build_fixture(body, threads, wave64);
        let c = empty_container();
        super::WIDENED.set(0);
        let (shader, _) =
            super::widen(&c, &b.native, &b.p, false, Some((&b.st, &b.io, &b.res)))?;
        validate_dxil(&shader.dxil);
        Ok(shader)
    }

    /// Derives the initial widening set the same way as `emit_forms`.
    fn initial_wide(c: &crate::dxbc::Container<'_>, b: &Built) -> Vec<usize> {
        super::lower::take_needs();
        let initial = super::emit_program(c, &b.native, &b.p, &b.st, &b.io, &b.res);
        assert!(
            matches!(
                &initial,
                Err(ShaderError::Unsupported { what, .. }) if *what == super::lower::LANE_MASK
            ),
            "expected LANE_MASK before seeded widen, got {:?}",
            initial.map(|_| "translated"),
        );
        let initial_needs = super::lower::take_needs();
        assert!(!initial_needs.is_empty(), "LANE_MASK produced no initial_needs");
        let initial_wide =
            super::lower::branches_around_of(&b.p, &b.st, &b.res, &initial_needs)
                .unwrap_or_default();
        assert!(!initial_wide.is_empty(), "no branches around initial_needs");
        initial_wide
    }

    /// Calls [`super::widen_with`] directly with a seeded branch set.
    fn widened_seeded(body: &[u32], threads: u32, wave64: bool) -> Result<HostShader, ShaderError> {
        let b = build_fixture(body, threads, wave64);
        let c = empty_container();
        let initial_wide = initial_wide(&c, &b);
        super::WIDENED.set(0);
        let (shader, _) = super::widen_with(
            &c,
            &b.native,
            &b.p,
            false,
            initial_wide,
            Some((&b.st, &b.io, &b.res)),
        )?;
        validate_dxil(&shader.dxil);
        Ok(shader)
    }

    type Translate = fn(&[u32], u32, bool) -> Result<HostShader, ShaderError>;

    const ENTRY_POINTS: [(&str, Translate); 3] =
        [("emit", emitted), ("widen", widened), ("widen_with", widened_seeded)];

    /// The test program is the case the retry is for: SCC of a mask operation
    /// ([`structure::Structured::scc_some`]) joined behind the per-lane skip.
    #[test]
    fn the_test_program_joins_an_scc_of_a_mask_operation() {
        let body = scc_after_skip(false, false);
        let p = {
            let mut words = vec![s_mov_b32(5, 0x80)];
            words.extend_from_slice(&s_load_dwordx4(8, 4));
            words.extend_from_slice(&body);
            words.push(S_ENDPGM);
            words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>()
        };
        let p = ir::build(&p, false, 8).expect("ir::build");
        let st = structure::structure(&p).expect("structure");
        assert!(!st.scc_some.is_empty(), "no SCC of a mask operation in the test program");
    }

    /// In a group of one console wave the retry takes the skip wave-wide and the program
    /// translates, a barrier in the region or not (the whole group is the wave, which enters or
    /// does not).
    #[test]
    fn an_scc_join_in_a_group_of_one_wave_is_taken_wave_wide() {
        for host_wave32 in [false, true] {
            with_host_wave32(host_wave32, || {
                for (threads, wave64) in [(32, false), (64, true)] {
                    for barrier in [false, true] {
                        let body = scc_after_skip(wave64, barrier);
                        for (entry, translate) in ENTRY_POINTS {
                            let result = translate(&body, threads, wave64);
                            assert_eq!(
                                super::WIDENED.get(),
                                1,
                                "host_wave32 {host_wave32}, {entry}, {threads} threads, wave64 {wave64}, barrier {barrier}",
                            );
                            assert!(
                                result.is_ok(),
                                "host_wave32 {host_wave32}, {entry}, {threads} threads, wave64 {wave64}, barrier {barrier}: {:?}",
                                result.err(),
                            );
                        }
                    }
                }
            });
        }
    }

    /// In a group of several console waves without a barrier in the region each wave takes the
    /// skip on its own, as on the console: still taken wave-wide, as before.
    #[test]
    fn an_scc_join_in_a_group_of_several_waves_without_a_barrier_is_taken_wave_wide() {
        for host_wave32 in [false, true] {
            with_host_wave32(host_wave32, || {
                for (threads, wave64) in [(64, false), (128, false), (128, true)] {
                    if super::host_uses_wave32() && wave64 {
                        continue;
                    }
                    let body = scc_after_skip(wave64, false);
                    for (entry, translate) in ENTRY_POINTS {
                        let result = translate(&body, threads, wave64);
                        assert_eq!(
                            super::WIDENED.get(),
                            1,
                            "host_wave32 {host_wave32}, {entry}, {threads} threads, wave64 {wave64}",
                        );
                        assert!(
                            result.is_ok(),
                            "host_wave32 {host_wave32}, {entry}, {threads} threads, wave64 {wave64}: {:?}",
                            result.err(),
                        );
                    }
                }
            });
        }
    }

    /// A barrier after the join, outside the region, in a group of several console waves: every
    /// wave reaches it whichever way it went, so the skip is still taken wave-wide.
    #[test]
    fn an_scc_join_before_a_group_barrier_in_several_waves_is_taken_wave_wide() {
        for host_wave32 in [false, true] {
            with_host_wave32(host_wave32, || {
                for (threads, wave64) in [(64, false), (128, false), (128, true)] {
                    if super::host_uses_wave32() && wave64 {
                        continue;
                    }
                    let mut body = scc_after_skip(wave64, false);
                    body.push(S_BARRIER);
                    for (entry, translate) in ENTRY_POINTS {
                        let result = translate(&body, threads, wave64);
                        assert_eq!(
                            super::WIDENED.get(),
                            1,
                            "host_wave32 {host_wave32}, {entry}, {threads} threads, wave64 {wave64}",
                        );
                        assert!(
                            result.is_ok(),
                            "host_wave32 {host_wave32}, {entry}, {threads} threads, wave64 {wave64}: {:?}",
                            result.err(),
                        );
                    }
                }
            });
        }
    }

    /// With an `s_barrier` in the region, in a group of several console waves: a wave with no
    /// lane in the region would not reach the barrier the others wait at. Not taken wave-wide
    /// (both [`super::widen`] and seeded [`super::widen_with`] stop with
    /// [`super::BARRIER_IN_WIDE`]); the per-lane form cannot read the SCC either, so the program
    /// is refused, not translated into a group barrier only some waves reach.
    #[test]
    fn an_scc_join_around_a_group_barrier_in_several_waves_is_refused_not_widened() {
        for host_wave32 in [false, true] {
            with_host_wave32(host_wave32, || {
                for (threads, wave64) in [(64, false), (128, false), (128, true)] {
                    let body = scc_after_skip(wave64, true);
                    let r = emitted(&body, threads, wave64);
                    match r {
                        Err(ShaderError::Unsupported { .. }) => {}
                        other => panic!(
                            "host_wave32 {host_wave32}, emit, {threads} threads, wave64 {wave64}: {:?}",
                            other.map(|_| "translated"),
                        ),
                    }
                    assert_eq!(
                        super::WIDENED.get(),
                        0,
                        "host_wave32 {host_wave32}, emit widened {threads} threads, wave64 {wave64}",
                    );

                    if !super::host_uses_wave32() || !wave64 {
                        for (entry, translate) in ENTRY_POINTS.into_iter().skip(1) {
                            let result = translate(&body, threads, wave64);
                            assert_eq!(
                                super::WIDENED.get(),
                                0,
                                "host_wave32 {host_wave32}, {entry} widened {threads} threads, wave64 {wave64}",
                            );
                            match result {
                                Err(ShaderError::Unsupported { offset: 0, what })
                                    if what == super::BARRIER_IN_WIDE_WHAT => {}
                                other => panic!(
                                    "host_wave32 {host_wave32}, {entry}, {threads} threads, wave64 {wave64}: expected BARRIER_IN_WIDE, got {:?}",
                                    other.map(|_| "translated"),
                                ),
                            }
                        }
                    }
                }
            });
        }
    }

    #[test]
    fn a_group_barrier_in_a_widened_loop_header_is_refused_in_several_waves() {
        for host_wave32 in [false, true] {
            with_host_wave32(host_wave32, || {
                for (wave_threads, wave64) in [(32, false), (64, true)] {
                    if host_wave32 && wave64 {
                        continue;
                    }
                    let body = scc_in_loop(wave64, true);
                    let threads = wave_threads * 2;
                    let b = build_fixture(&body, threads, wave64);
                    let header = b
                        .p
                        .blocks
                        .iter()
                        .position(|block| block.insts.iter().any(|inst| inst.name() == "s_barrier"))
                        .expect("loop header barrier");
                    let wide: std::collections::HashSet<_> =
                        initial_wide(&empty_container(), &b).into_iter().collect();
                    assert!(wide.contains(&header), "the loop header must be widened");
                    assert!(
                        super::barrier_in_wide(&b.p, &b.st, &wide),
                        "the backedge makes the header barrier conditional",
                    );

                    for (entry, translate) in ENTRY_POINTS {
                        let result = translate(&body, threads, wave64);
                        assert_eq!(super::WIDENED.get(), 0, "{entry} widened a loop header barrier");
                        assert!(
                            matches!(
                                &result,
                                Err(ShaderError::Unsupported { offset, what })
                                    if entry == "emit"
                                        || (*offset == 0 && *what == super::BARRIER_IN_WIDE_WHAT)
                            ),
                            "{entry}: expected barrier refusal, got {:?}",
                            result.map(|_| "translated"),
                        );
                    }

                    let after_loop = scc_in_loop(wave64, false);
                    for (body, threads) in [(&body, wave_threads), (&after_loop, threads)] {
                        for (entry, translate) in ENTRY_POINTS {
                            let result = translate(body, threads, wave64);
                            assert!(super::WIDENED.get() >= 1, "{entry} never widened the loop");
                            assert!(
                                result.is_ok(),
                                "{entry}, host_wave32 {host_wave32}, {threads} threads, wave64 {wave64}: {:?}",
                                result.err(),
                            );
                        }
                    }
                }
            });
        }
    }

    #[test]
    fn barrier_in_wide_fails_closed_on_indirect_exit_and_out_of_range_wide_index() {
        let body = scc_in_loop(false, true);
        let mut b = build_fixture(&body, 64, false);
        let mut wide = std::collections::HashSet::new();
        // Out-of-range block id in `wide` must not panic.
        wide.insert(b.p.blocks.len() + 99);
        assert!(!super::barrier_in_wide(&b.p, &b.st, &wide));

        // Indirect exit in structured metadata must fail closed (true) when a barrier exists.
        if let Some(exit) = b.st.exits.first_mut() {
            *exit = structure::LaneExit::Indirect;
        }
        wide.clear();
        wide.insert(0);
        assert!(super::barrier_in_wide(&b.p, &b.st, &wide));
    }

    #[test]
    fn barrier_in_wide_catches_backedge_through_post_dominator() {
        // CFG shape from review: d (barrier) -> body/q, body -> q, q -> d or exit.
        // q post-dominates d so branch_regions excludes q from d's region, yet q can
        // branch back to d on the next iteration.
        let body = scc_in_loop(false, true);
        let base = build_fixture(&body, 64, false);
        let barrier_block = base
            .p
            .blocks
            .iter()
            .find(|blk| blk.insts.iter().any(|i| i.name() == "s_barrier"))
            .expect("barrier block")
            .clone();
        let plain_block = base
            .p
            .blocks
            .iter()
            .find(|blk| !blk.insts.iter().any(|i| i.name() == "s_barrier"))
            .expect("plain block")
            .clone();

        let p = ir::Program {
            blocks: vec![barrier_block, plain_block.clone(), plain_block.clone(), plain_block],
            wave64: false,
            vgprs: base.p.vgprs,
            inputs: base.p.inputs.clone(),
        };
        let when = base
            .st
            .exits
            .iter()
            .find_map(|e| match e {
                structure::LaneExit::Branch { when, .. } => Some(when.clone()),
                _ => None,
            })
            .expect("branch condition");
        let mut st = base.st.clone();
        st.exits = vec![
            structure::LaneExit::Branch { when: when.clone(), taken: 1, not_taken: 2 },
            structure::LaneExit::Jump(2),
            structure::LaneExit::Branch { when, taken: 0, not_taken: 3 },
            structure::LaneExit::End,
        ];
        // Verify q=2 is indeed excluded from d=0's branch region.
        let regions = super::lower::branch_regions(&st, true).expect("structured regions");
        let (_, region0) = regions.iter().find(|(b, _)| *b == 0).expect("region for d=0");
        assert!(!region0[2], "post-dominator q=2 must be outside d=0's region");

        let wide: std::collections::HashSet<usize> = [0].into_iter().collect();
        assert!(
            super::barrier_in_wide(&p, &st, &wide),
            "backedge through post-dominator q=2 back to barrier header d=0 must be refused",
        );

        // Negative control: without the backedge from q=2 to d=0, d=0 runs once unconditionally.
        st.exits[2] = structure::LaneExit::Jump(3);
        assert!(
            !super::barrier_in_wide(&p, &st, &wide),
            "acyclic post-dominator q=2 -> exit must not refuse widening",
        );
    }
}

/// The bits of a corner's vertex index in a mesh primitive export. The hardware's export
/// gives each corner ten bits: a 9-bit index and above it the corner's edge flag (bits 9,
/// 19 and 29), which is no part of the index. `HLE_MESH_EDGE_FLAGS=1` reads it so;
/// without it all ten bits are taken as the index, and a primitive with an edge flag set
/// names a vertex past the declared count and is culled.
fn corner_index_mask() -> u32 {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("HLE_MESH_EDGE_FLAGS").is_some_and(|v| v == "1")) {
        0x1FF
    } else {
        0x3FF
    }
}

/// A console wave64 compute program for a host of 32-lane waves, exact and without a group
/// barrier in its body: the program as the console runs it, each host thread running two
/// console lanes.
///
/// Every branch on a lane mask is taken by the whole wave ([`structure::structure_wide`]
/// with all of them), so the lanes of a wave stay together from the first instruction to the
/// last as on the console, EXEC is a guard on each vector instruction, and a scalar register
/// holds the wave's one value. Lowered as for a host of 64-lane waves, that is the console's
/// program lane for lane. [`lower::with_lane_pairs`] then gives each host thread lanes `n` and
/// `n + 32` of a console wave: a host wave of 32 holds all 64, and a ballot, a reduction, a
/// first-lane read is the console wave's without anything crossing between host waves.
///
/// For a thread group of whole console waves that uses no group memory (the console waves of
/// a group then share nothing; each is a host wave of the group's `threads / 2` host
/// threads).
fn lane_pairs(c: &Container, native: &NativeProgram, p: &ir::Program) -> Result<(HostShader, Option<u32>), ShaderError> {
    let per_lane = structure::structure(p)?;
    let wide: std::collections::HashSet<usize> =
        (0..p.blocks.len()).filter(|&b| per_lane.wave_any.get(b).copied().flatten().is_some()).collect();
    let st = structure::structure_wide(p, &wide)?;
    let io = io::raise(p, native)?;
    let res = resource::track(p, &native.layout, native.stage, Some(&st))?;
    lower::take_needs();
    let r = lower::with_lane_pairs(|| emit_program(c, native, p, &st, &io, &res));
    lower::take_needs();
    r
}

/// The translated program, and the wave size it requires of the host.
fn emit_program(
    c: &Container,
    native: &NativeProgram,
    p: &ir::Program,
    st: &structure::Structured,
    io: &io::Io,
    res: &resource::Resources,
) -> Result<(HostShader, Option<u32>), ShaderError> {
    let sig = |fourcc| -> Result<Vec<container::SigElement>, ShaderError> {
        match c.part(fourcc) {
            Some(part) => signature(part.data),
            None => Ok(Vec::new()),
        }
    };
    let pixel = native.stage == HwStage::Ps;
    let mut inputs = sig(FourCC::ISG1)?;
    let mut outputs = sig(FourCC::OSG1)?;
    // Interpolation as the console container's PSV0 declares it, falling back
    // to DXC's defaults when no PSV0 is present; pixel inputs that are read
    // also get the mode their barycentrics say.
    let psv_modes = c
        .part(FourCC::PSV0)
        .and_then(|p| psv_interps(p.data, pixel));
    let interpolated = if pixel { &mut inputs } else { &mut outputs };
    for e in interpolated {
        let from_psv = psv_modes.as_ref().and_then(|m| {
            let key = match e.row {
                Some(r) => (true, r, e.col, 0),
                None => (false, 0, 0, e.kind),
            };
            m.get(&key).copied().filter(|&mode| mode != 0)
        });
        e.interp = from_psv.unwrap_or(match (e.kind, e.comp) {
            (3, _) => 4,
            // Constant, as DXC declares it (the AMD compiler crashed on a
            // front face without a mode).
            (13, _) => 1,
            // Until a read says which mode (`lower`).
            (28, _) => 2,
            (0 | 6 | 7, 9) => 2,
            (0, _) => 1,
            _ => 0,
        });
    }
    // With a conservative depth output (SV_DepthLessEqual, GreaterEqual) DXIL
    // wants the position centroid (or per sample), as DXC declares it then.
    if pixel && outputs.iter().any(|e| matches!(e.kind, 18 | 19)) {
        for e in inputs.iter_mut().filter(|e| e.kind == 3) {
            if !matches!(e.interp, 5 | 7) {
                e.interp = 5;
            }
        }
    }
    // Per-primitive outputs are constant. The console never exports a
    // primitive id or cull flag a mesh shader writes (it culls with the
    // primitive export), so those rows are left out.
    let mut prims = sig(FourCC::PSG1)?;
    prims.retain(|e| !matches!(e.kind, 10 | 30));
    for e in &mut prims {
        e.interp = 1;
    }
    // A mesh group's id arrives multiplied by max(threads, vertices,
    // primitives) (the code divides by that); the thread count is in PSV0
    // from runtime info version 2 on.
    // shortcut: older containers fall back to the group's lane count, right
    // when the HLSL group fills its waves (the title's do).
    let mesh_stride = match &native.io {
        crate::native::StageIo::Ms(ms) => {
            let psv = c.part(FourCC::PSV0).map(|p| p.data);
            let threads = psv
                .filter(|d| crate::dxbc::u32_at(d, 0).is_ok_and(|n| n >= 48))
                .and_then(|d| crate::dxbc::u32_at(d, 4 + 36).ok());
            threads.map_or(ms.threads, |t| {
                t.max(ms.max_vertices).max(ms.max_primitives)
            })
        }
        _ => 0,
    };
    let parts = lower::Parts {
        native,
        p,
        st,
        io,
        res,
        inputs,
        outputs,
        prims,
        mesh_stride,
    };
    let l = lower::with_idle_lds_reads(by_hash::idle_lds_reads(c), || lower::lower(&parts))?;
    let wave_size = l.wave_size;
    let shader = HostShader {
        stage: native.stage,
        dxil: l.dxil,
        user_data: l.user_data,
        static_samplers: l
            .samplers
            .iter()
            .enumerate()
            .map(|(n, &w)| {
                let mut s = StaticSampler::from_words(w);
                if l.cmp_samplers >> n & 1 != 0 {
                    s.filter |= 0x80;
                }
                s
            })
            .collect(),
        samplers: l.samplers,
        root_cbvs: l.root_cbvs,
        root_srvs: l.root_srvs,
        root_uavs: l.root_uavs,
        root_indexed_views: res.root_indexed_views.clone(),
        half_views: l.half_views,
        half_accesses: l.half_accesses,
        lds_meetings: l.lds_meetings,
        constant_reads: l.constant_reads,
        slot_views: l.slot_views,
        // NVIDIA-ONLY BEGIN
        direct_constants: l.direct_constants,
        // NVIDIA-ONLY END
    };
    Ok((shader, wave_size))
}

/// Per-element interpolation modes from a console container's `PSV0` part,
/// keyed by `(allocated, row, col, unallocated_kind)`.
fn psv_interps(
    d: &[u8],
    inputs: bool,
) -> Option<std::collections::HashMap<(bool, u32, u8, u8), u8>> {
    use crate::dxbc::u32_at;
    let info_sz = u32_at(d, 0).ok()? as usize;
    if info_sz < 36 || 4 + info_sz > d.len() {
        return None;
    }
    let in_el = usize::from(*d.get(4 + 28)?);
    let out_el = usize::from(*d.get(4 + 29)?);
    let mut pos = 4 + info_sz;
    let res_cnt = u32_at(d, pos).ok()? as usize;
    pos += 4;
    if res_cnt > 0 {
        let res_sz = u32_at(d, pos).ok()? as usize;
        pos = pos.checked_add(4)?.checked_add(res_cnt.checked_mul(res_sz)?)?;
    }
    let str_len = u32_at(d, pos).ok()? as usize;
    pos = pos.checked_add(4)?.checked_add(str_len)?;
    let idx_cnt = u32_at(d, pos).ok()? as usize;
    pos = pos.checked_add(4)?.checked_add(idx_cnt.checked_mul(4)?)?;
    if pos >= d.len() {
        return Some(std::collections::HashMap::new());
    }
    let el_sz = u32_at(d, pos).ok()? as usize;
    pos += 4;
    if el_sz < 14 {
        return None;
    }
    let (start, count) = if inputs { (0, in_el) } else { (in_el, out_el) };
    let end = start.checked_add(count)?;
    if pos.checked_add(end.checked_mul(el_sz)?)? > d.len() {
        return None;
    }
    let mut out = std::collections::HashMap::with_capacity(count);
    for k in start..end {
        let e = &d[pos + k * el_sz..pos + (k + 1) * el_sz];
        let alloc = e[10] >> 6 & 1 != 0;
        let key = if alloc {
            (true, u32::from(e[9]), (e[10] >> 4) & 3, 0)
        } else {
            (false, 0, 0, e[11])
        };
        out.insert(key, e[13]);
    }
    Some(out)
}

/// The rows of an `ISG1`/`OSG1` part.
fn signature(part: &[u8]) -> Result<Vec<container::SigElement>, ShaderError> {
    use crate::dxbc::u32_at;
    let count = u32_at(part, 0)? as usize;
    let base = u32_at(part, 4)? as usize;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let at = base + 32 * i;
        let name_at = u32_at(part, at + 4)? as usize;
        let name = part
            .get(name_at..)
            .and_then(|s| s.split(|&b| b == 0).next())
            .ok_or(ShaderError::Malformed("signature name out of bounds"))?;
        let mask = *part
            .get(at + 24)
            .ok_or(ShaderError::Malformed("truncated"))?;
        if u32_at(part, at + 28)? != 0 {
            return Err(ShaderError::Unsupported {
                offset: 0,
                what: "a minimum-precision signature element",
            });
        }
        if u32_at(part, at)? != 0 {
            return Err(ShaderError::Unsupported {
                offset: 0,
                what: "a signature element of another stream",
            });
        }
        let kind = match u32_at(part, at + 12)? {
            0 => 0,
            1 => 3,
            2 => 6,
            3 => 7,
            4 => 4,
            5 => 5,
            6 => 1,
            7 => 10,
            8 => 2,
            9 => 13,
            10 => 12,
            64 => 16,
            65 => 17,
            66 => 14,
            67 => 19,
            68 => 18,
            69 => 20,
            70 => 15,
            23 => 28, // barycentrics
            25 => 30, // cull primitive
            _ => {
                return Err(ShaderError::Unsupported {
                    offset: 0,
                    what: "a system value in the signature",
                });
            }
        };
        // 16-bit elements are declared 32-bit; reading or writing one
        // converts (16-bit values travel packed on the console).
        let raw = u32_at(part, at + 16)?;
        let comp = match (kind, raw) {
            // DXIL declares the front face a uint (the validator insists).
            (13, _) => 5,
            (_, 1 | 4) => 5,
            (_, 2 | 5) => 4,
            (_, 3 | 6) => 9,
            (_, c) => {
                return Err(ShaderError::Unsupported {
                    offset: 0,
                    what: match c {
                        0 => "a signature element of unknown type",
                        _ => "a 64-bit signature element",
                    },
                });
            }
        };
        let register = u32_at(part, at + 20)?;
        out.push(container::SigElement {
            name: String::from_utf8_lossy(name).into_owned(),
            index: u32_at(part, at + 8)?,
            kind,
            comp,
            interp: 0,
            row: (register != u32::MAX).then_some(register),
            col: mask.trailing_zeros().min(3) as u8,
            cols: mask.count_ones().max(1) as u8,
            usage: 0,
            half: (4..=6).contains(&raw),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod no_live_quads_tests {
    use super::{NoLiveQuads, parse_no_live_quads, read_kills_go_on, read_no_live_quads};

    const A: u64 = 0xc10e_7d95_d826_6d2a;
    const B: u64 = 0x43fc_2af1_f709_20f1;

    /// `HLE_KILLS_GO_ON` unset (or not readable) takes what `HLE_NO_LIVE_QUADS` takes on the
    /// host: every program on an AMD host by default, none on another, none on AMD with
    /// `HLE_NO_LIVE_QUADS=0`. `0` takes none anywhere; `all` and a list take what the same
    /// words take for `HLE_NO_LIVE_QUADS`, on any host. A mistyped hash is reported.
    #[test]
    fn kills_go_on_follows_no_live_quads_unless_it_is_set() {
        let by_host = NoLiveQuads::ByHost;
        for unset in [None, Some(""), Some("  "), Some("junk"), Some("c10e7d95")] {
            let asked = read_kills_go_on(unset);
            assert_eq!(asked, NoLiveQuads::ByHost, "{unset:?}");
            for h in [A, B] {
                assert!(super::kills_go_on_takes_with(&asked, &by_host, true, h), "{unset:?}: AMD default");
                assert!(!super::kills_go_on_takes_with(&asked, &by_host, false, h), "{unset:?}: other host");
                assert!(
                    !super::kills_go_on_takes_with(&asked, &NoLiveQuads::None, true, h),
                    "{unset:?}: HLE_NO_LIVE_QUADS=0 on AMD"
                );
            }
            assert!(super::kills_go_on_takes_with(&asked, &NoLiveQuads::Named(vec![A]), false, A));
            assert!(!super::kills_go_on_takes_with(&asked, &NoLiveQuads::Named(vec![A]), true, B));
        }
        for none in [Some("0"), Some("off"), Some("none")] {
            let asked = read_kills_go_on(none);
            assert_eq!(asked, NoLiveQuads::None, "{none:?}");
            for amd in [false, true] {
                for leaving in [&by_host, &NoLiveQuads::All] {
                    assert!(!super::kills_go_on_takes_with(&asked, leaving, amd, A), "{none:?} amd={amd}");
                }
                assert_eq!(asked.key(amd), None, "{none:?} amd={amd}");
            }
        }
        for all in ["1", "all", " ALL ", "all,c10e7d95d8266d2a"] {
            let asked = read_kills_go_on(Some(all));
            assert_eq!(asked, NoLiveQuads::All, "{all:?}");
            assert!(super::kills_go_on_takes_with(&asked, &NoLiveQuads::None, false, A), "{all:?}");
            assert!(super::kills_go_on_takes_with(&asked, &NoLiveQuads::None, true, B), "{all:?}");
            assert_eq!(asked.key(false).as_deref(), Some("all"), "{all:?}");
        }
        let (asked, unread) = super::read_kills_go_on_with_unread(Some("c10e7d95"));
        assert_eq!(asked, NoLiveQuads::ByHost);
        assert_eq!(unread, vec!["c10e7d95".to_string()], "a mistyped hash is reported");
        let asked = read_kills_go_on(Some("0xC10E7D95D8266D2A"));
        assert_eq!(asked, NoLiveQuads::Named(vec![A]));
        for amd in [false, true] {
            assert!(super::kills_go_on_takes_with(&asked, &NoLiveQuads::None, amd, A));
            assert!(!super::kills_go_on_takes_with(&asked, &by_host, amd, B));
        }
    }

    #[test]
    fn unset_takes_every_program_on_an_amd_host_and_none_on_another() {
        for unset in [None, Some(""), Some("  ")] {
            let asked = parse_no_live_quads(unset);
            assert_eq!(asked, NoLiveQuads::ByHost);
            assert!(asked.takes(true, A));
            assert!(!asked.takes(false, A));
        }
    }

    #[test]
    fn off_takes_none_and_all_takes_every_program_whatever_the_host() {
        for off in ["0", "off", "none", " OFF ", "false", "No"] {
            let asked = parse_no_live_quads(Some(off));
            assert_eq!(asked, NoLiveQuads::None, "{off:?}");
            assert!(!asked.takes(true, A) && !asked.takes(false, A));
        }
        for all in ["1", "on", "all", "All", "true", " YES "] {
            let asked = parse_no_live_quads(Some(all));
            assert_eq!(asked, NoLiveQuads::All, "{all:?}");
            assert!(asked.takes(true, A) && asked.takes(false, A));
        }
    }

    #[test]
    fn a_list_takes_the_programs_it_names_only_on_any_host() {
        let asked = parse_no_live_quads(Some(" C10E7D95D8266D2A , 43fc2af1f70920f1,c10e7d95d8266d2a,"));
        assert_eq!(asked, NoLiveQuads::Named(vec![B, A]));
        for amd in [false, true] {
            assert!(asked.takes(amd, A) && asked.takes(amd, B));
            assert!(!asked.takes(amd, A + 1));
        }
    }

    #[test]
    fn a_value_that_is_no_list_of_hashes_is_as_unset() {
        for bad in ["maybe", "c10e7d95", "c10e7d95d8266d2a,xyz", "c10e7d95d8266d2a;43fc2af1f70920f1", ",", "0,c10e7d95d8266d2a"] {
            assert_eq!(parse_no_live_quads(Some(bad)), NoLiveQuads::ByHost, "{bad:?}");
        }
    }

    #[test]
    fn hashes_may_be_written_with_0x() {
        let asked = parse_no_live_quads(Some("0xc10e7d95d8266d2a, 0X43FC2AF1F70920F1"));
        assert_eq!(asked, NoLiveQuads::Named(vec![B, A]));
        assert_eq!(parse_no_live_quads(Some("0XC10E7D95D8266D2A")), NoLiveQuads::Named(vec![A]));
        // Still 16 digits after the prefix.
        assert_eq!(parse_no_live_quads(Some("0xc10e7d95")), NoLiveQuads::ByHost);
        assert_eq!(parse_no_live_quads(Some("0x0c10e7d95d8266d2a")), NoLiveQuads::ByHost);
    }

    #[test]
    fn all_in_a_list_takes_every_program() {
        for all in ["all,c10e7d95d8266d2a", "c10e7d95d8266d2a, ALL", "yes,0x43fc2af1f70920f1", "all,xyz"] {
            let asked = parse_no_live_quads(Some(all));
            assert_eq!(asked, NoLiveQuads::All, "{all:?}");
            assert!(asked.takes(false, A) && asked.takes(true, B));
        }
    }

    #[test]
    fn the_entries_not_read_are_named_as_written() {
        let read = |value: &str| read_no_live_quads(Some(value)).1;
        assert_eq!(read("c10e7d95d8266d2a, XYZ ,c10e7d95"), ["XYZ", "c10e7d95"]);
        assert_eq!(read("all,Junk"), ["Junk"]);
        assert_eq!(read("0,c10e7d95d8266d2a"), ["0"]);
        // A word, a list of hashes or nothing leaves nothing unread.
        for read_all in ["", "0", "true", "all,c10e7d95d8266d2a", "0xc10e7d95d8266d2a,", ","] {
            assert!(read(read_all).is_empty(), "{read_all:?}");
        }
        assert!(read_no_live_quads(None).1.is_empty());
    }

    /// The cache's key holds the switch only where it takes a program, and one spelling of
    /// each choice: a host or run it changes nothing for keeps the translations it has, and
    /// one it changes something for is never served the other form's.
    #[test]
    fn the_cache_key_differs_exactly_where_the_translations_do() {
        let key = |value: Option<&str>, amd: bool| parse_no_live_quads(value).key(amd);
        // As before the switch: another vendor's host with it unset or off, an AMD host with it off.
        assert_eq!(key(None, false), None);
        assert_eq!(key(Some("0"), false), None);
        assert_eq!(key(Some("0"), true), None);
        // An AMD host's default is `all`, and is keyed as `all` asked for is.
        assert_eq!(key(None, true).as_deref(), Some("all"));
        assert_eq!(key(Some("ALL"), false), key(None, true));
        assert_eq!(key(Some("1"), true), key(None, true));
        assert_eq!(key(Some("yes"), false), key(None, true));
        assert_eq!(key(Some("all,c10e7d95d8266d2a"), false), key(None, true));
        // A list is keyed by its programs, however it is written.
        let list = key(Some("c10e7d95d8266d2a,43fc2af1f70920f1"), true);
        assert_eq!(list.as_deref(), Some("43fc2af1f70920f1,c10e7d95d8266d2a"));
        assert_eq!(key(Some(" 43FC2AF1F70920F1 ,c10e7d95d8266d2a, 43fc2af1f70920f1"), false), list);
        assert_eq!(key(Some("0x43fc2af1f70920f1,0XC10E7D95D8266D2A"), false), list);
        assert_ne!(list, key(Some("all"), true));
        assert_ne!(key(Some("c10e7d95d8266d2a"), true), list);
        // What is keyed takes programs, and what is not keyed takes none.
        for value in [None, Some("0"), Some("all"), Some("c10e7d95d8266d2a"), Some("junk")] {
            for amd in [false, true] {
                let asked = parse_no_live_quads(value);
                let takes_some = asked.takes(amd, A) || asked.takes(amd, B);
                assert_eq!(asked.key(amd).is_some(), takes_some, "{value:?} amd={amd}");
            }
        }
    }
}
// NVIDIA-ONLY BEGIN

/// `lower::lane_fixes` (`HLE_LANE_FIXES`): `v_permlane` asks for the console's lanes, and a
/// lane-pair `ONLY_DATA` refusal reaches the retry with measured descriptors.
#[cfg(test)]
mod lane_fix_tests {
    use super::{HostShader, lane_pair_data_refusal, lower, settled};
    use crate::dxbc::{Container, FourCC};
    use crate::native::{ComputeIo, HwStage, NativeProgram, ResourceType, RootParam, RootType, StageIo, UsedResource};
    use crate::{ShaderError, io, ir, resource, structure};

    const S_ENDPGM: u32 = 0xBF81_0000;

    const fn s_mov_b32(sdst: u32, src0: u32) -> u32 {
        0xBE80_0000 | sdst << 16 | 0x03 << 8 | src0
    }

    const fn s_load_dwordx4(dst: u32, base: u32) -> [u32; 2] {
        [0x3D << 26 | 0x02 << 18 | dst << 6 | base >> 1, 125 << 25]
    }

    const fn vop1(op: u32, vdst: u32, src0: u32) -> u32 {
        0x7E00_0000 | vdst << 17 | op << 9 | src0
    }

    const fn vop3(op: u32, vdst: u32, src0: u32, src1: u32, src2: u32) -> [u32; 2] {
        [0xD400_0000 | op << 16 | vdst, src0 | src1 << 9 | src2 << 18]
    }

    const fn buffer_store_dword(vdata: u32, srsrc: u32) -> [u32; 2] {
        [0x38 << 26 | 0x1C << 18, 0x80 << 24 | (srsrc >> 2 & 0x1F) << 16 | vdata << 8]
    }

    /// A console wave64 compute program in a group of 64 threads (root constants in `s0..s3`,
    /// the table of a raw buffer in `s4`), then `body`, then `v1` stored: through
    /// [`super::emit`] on a host of 32-lane waves (`host_wave32`) or 64, the lane fixes on.
    fn translated_on(body: &[u32], host_wave32: bool) -> Result<HostShader, ShaderError> {
        let mut words = vec![s_mov_b32(5, 0x80)];
        words.extend_from_slice(&s_load_dwordx4(8, 4));
        words.extend_from_slice(body);
        words.extend_from_slice(&buffer_store_dword(1, 8));
        words.push(S_ENDPGM);
        let native = NativeProgram {
            stage: HwStage::Cs,
            wave64: true,
            vgprs: 16,
            layout: vec![
                RootParam { root: RootType::Constants, table_offset_dwords: 0, sgprs: 4, base_register: 0, user_data: 0, slot: 0 },
                RootParam { root: RootType::Table, table_offset_dwords: 0, sgprs: 1, base_register: 0, user_data: 4, slot: 1 },
            ],
            used: vec![UsedResource {
                kind: ResourceType::Uav,
                root: RootType::Table,
                table_offset_dwords: 0,
                lower_bound: 0,
                stride: 0,
                dwords: 4,
                user_data: 4,
                slot: 1,
            }],
            io: StageIo::Cs(ComputeIo { rsrc2: 5 << 1, threads: [64, 1, 1] }),
            code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
        };
        let was = lower::TEST_HOST_WAVE32.replace(Some(host_wave32));
        let fixes = lower::TEST_LANE_FIXES.replace(Some(true));
        let r = (|| {
            let p = ir::build(&native.code, native.wave64, native.vgprs)?;
            let st = structure::structure(&p)?;
            let res = resource::track(&p, &native.layout, native.stage, Some(&st))?;
            let io = io::raise(&p, &native)?;
            let c = Container { digest: [0; 16], version: (0, 0), size: 0, parts: Vec::new(), raw: &[] };
            super::emit(&c, &native, &p, &st, &io, &res)
        })();
        lower::TEST_LANE_FIXES.set(fixes);
        lower::TEST_HOST_WAVE32.set(was);
        r
    }

    /// The wave size range `PSV0` declares (its info block): the wave size the shader requires
    /// of the host's waves, or 0 and the maximum where it requires none.
    fn wave_size_range(dxil: &[u8]) -> (u32, u32) {
        let psv = Container::parse(dxil).expect("a container").part(FourCC::PSV0).expect("PSV0").data;
        (
            u32::from_le_bytes(psv[20..24].try_into().expect("the minimum")),
            u32::from_le_bytes(psv[24..28].try_into().expect("the maximum")),
        )
    }

    /// A move, the two permlane instructions, the move of the result: nothing else reads lanes.
    fn permlane_only() -> Vec<u32> {
        let mut body = vec![vop1(0x01, 6, 256)]; // v_mov_b32 v6, v0
        body.extend_from_slice(&vop3(0x377, 7, 256 + 6, 128, 128)); // v_permlane16_b32 v7, v6, 0, 0
        body.extend_from_slice(&vop3(0x378, 8, 256 + 7, 128, 128)); // v_permlanex16_b32 v8, v7, 0, 0
        body.push(vop1(0x01, 1, 256 + 8)); // v_mov_b32 v1, v8
        body
    }

    /// The two permlane instructions alone decide the wave size: on a host of 32-lane waves the
    /// wave64 program runs as waves of 32, each one half of a console wave; on a host of 64 it
    /// declares 64.
    #[test]
    fn a_permlane_only_wave64_program_takes_the_console_lanes() {
        let shader = translated_on(&permlane_only(), true).expect("on 32 lanes");
        assert_eq!(wave_size_range(&shader.dxil), (32, 32), "32-lane host");
        let shader = translated_on(&permlane_only(), false).expect("on 64 lanes");
        assert_eq!(wave_size_range(&shader.dxil), (64, 64), "64-lane host");
    }

    /// The lane-pair capture keeps only a refusal naming a descriptor read only as data, at
    /// its place; [`settled`] prefers it over any other `Unsupported` refusal, and leaves a
    /// success and other errors as they are.
    #[test]
    fn a_lane_pair_data_refusal_reaches_the_retry() {
        let data = Err(ShaderError::Unsupported { offset: 0x2F, what: lower::ONLY_DATA });
        assert_eq!(lane_pair_data_refusal(&data), Some((0x2F, lower::ONLY_DATA)));
        let other = Err(ShaderError::Unsupported { offset: 0x18, what: lower::MASK_ELSEWHERE });
        assert_eq!(lane_pair_data_refusal(&other), None);
        let shader = translated_on(&permlane_only(), true).expect("a translation");
        assert_eq!(lane_pair_data_refusal(&Ok((shader.clone(), Some(32)))), None);
        let paired = Some((0x2F, lower::ONLY_DATA));
        let own = || Err(ShaderError::Unsupported { offset: 0x18, what: lower::MASK_ELSEWHERE });
        assert_eq!(settled(own(), paired), Err(ShaderError::Unsupported { offset: 0x2F, what: lower::ONLY_DATA }));
        assert_eq!(settled(own(), None), own());
        assert_eq!(settled(Ok(shader.clone()), paired), Ok(shader));
        let isa = || Err(ShaderError::Isa { offset: 4, reason: "bad isa" });
        assert_eq!(settled(isa(), paired), isa());
    }
}
// NVIDIA-ONLY END

#[cfg(test)]
thread_local! {
    /// `HLE_HELPER_WAVES` as a test on this thread gives it, in place of the environment's.
    static TEST_HELPER_WAVES: std::cell::Cell<Option<u8>> = const { std::cell::Cell::new(None) };
}

/// `HLE_HELPER_WAVES` and `HLE_LEAN_STAGES=shadows` on synthetic console programs, packed in
/// containers as the title's are and translated by [`translate`].
#[cfg(test)]
mod stage_tests {
    use super::*;

    const END: u32 = 0xBF81_0000;
    /// `v_readfirstlane_b32 s12, v0`
    const FIRST_LANE: u32 = 0x7E00_0000 | 12 << 17 | 0x02 << 9 | 256;
    /// `s_bcnt1_i32_b32 s12, exec_lo`
    const COUNT_LANES: u32 = 0xBE80_0000 | 12 << 16 | 0x0F << 8 | 126;
    /// `v_mov_b32 v1, s12`
    const TAKE: u32 = 0x7E00_0000 | 1 << 17 | 0x01 << 9 | 12;
    /// `exp mrt0 v1, v1, v1, v1 done vm`
    const COLOUR: [u32; 2] = [0xF800_180F, 0x0101_0101];
    /// `s_mov_b32 s5, 0x80; s_load_dwordx4 s[8:11], s[4:5]`
    const VIEW: [u32; 3] = [0xBE85_0380, 0xF408_0202, 0xFA00_0000];
    /// `buffer_store_dword v1, s[8:11]`
    const STORE: [u32; 2] = [0xE070_0000, 0x8002_0100];
    /// `v_max_f32 v1, v0, v0`
    const MAXIMUM: u32 = 0x10 << 25 | 1 << 17 | 256;
    /// `exp pos0 v1, v1, v1, v1 done`
    const POSITION: [u32; 2] = [0xF800_08CF, 0x0101_0101];

    fn put(bytes: &mut [u8], at: usize, value: u64, n: usize) {
        bytes[at..at + n].copy_from_slice(&value.to_le_bytes()[..n]);
    }

    /// A container with one program of `stage` (the layouts of `native.rs`); `view`: with a
    /// table (user data `s4`) that holds one UAV.
    fn container(stage: HwStage, code: &[u32], view: bool) -> Vec<u8> {
        const RECORD: usize = 0x68;
        const DATA: usize = RECORD + 0x54;
        const LAYOUT: usize = DATA + 0x14c + 8 * (4 + 10 * 10 * 4);
        const USED: usize = LAYOUT + 2 * 20;
        const CODE: usize = USED + 20;
        let mut p = vec![0u8; CODE];
        put(&mut p, 0, 6, 8);
        for slot in [0x08, 0x10, 0x18, 0x20, 0x28, 0x30, 0x48, 0x60] {
            put(&mut p, slot, 0xDEAD_BEEF_DEAD_BEEF, 8);
        }
        put(&mut p, if stage == HwStage::Ps { 0x30 } else { 0x28 }, RECORD as u64, 8);
        put(&mut p, RECORD, CODE as u64, 8);
        put(&mut p, RECORD + 8, 4 * code.len() as u64, 8);
        put(&mut p, RECORD + 0x14, 1 << 5, 4); // wave32
        put(&mut p, RECORD + 0x50, 8, 4); // VGPRs
        if view {
            put(&mut p, RECORD + 0x28, LAYOUT as u64, 8);
            put(&mut p, RECORD + 0x30, USED as u64, 8);
            put(&mut p, RECORD + 0x38, 2, 4);
            put(&mut p, RECORD + 0x3c, 1, 4);
            put(&mut p, LAYOUT + 8, 4, 4); // constants in s[0:3]
            put(&mut p, LAYOUT + 20, 3, 4); // a table
            put(&mut p, LAYOUT + 28, 1, 4);
            p[LAYOUT + 36] = 4;
            p[LAYOUT + 37] = 1;
            p[USED] = 3; // a UAV
            p[USED + 1] = 3;
            p[USED + 16] = 4;
            p[USED + 17] = 4;
            p[USED + 18] = 1;
        }
        if stage == HwStage::Ps {
            put(&mut p, DATA + 0x134, 1 << 8, 4); // v0 is the position's x
            for mrt in 0..8 {
                put(&mut p, DATA + 0x14c + mrt * (4 + 10 * 10 * 4), u64::from(u32::MAX), 4);
            }
            // (target 0 is exported by the three words before the end)
            put(&mut p, DATA + 0x14c, code.len() as u64 - 3, 4);
        }
        p.extend(code.iter().flat_map(|w| w.to_le_bytes()));

        let mut fssm = b"FSSM".to_vec();
        fssm.extend(0x101_u32.to_le_bytes());
        fssm.extend((p.len() as u64).to_le_bytes());
        fssm.extend(p);
        let mut packed = vec![0; zlib_rs::compress_bound(fssm.len())];
        let (packed, status) = zlib_rs::compress_slice(&mut packed, &fssm, Default::default());
        assert_eq!(status, zlib_rs::ReturnCode::Ok);

        const PART: usize = 44 + 8;
        const XDAT: usize = PART + 24;
        const BLOB: usize = XDAT + 24;
        let mut c = vec![0; BLOB];
        c[..4].copy_from_slice(b"DXBC");
        put(&mut c, 20, 1, 4);
        put(&mut c, 28, 3, 4); // parts: the program and its two signatures
        put(&mut c, 32, 44, 4);
        c[44..48].copy_from_slice(b"DXIL");
        c[PART + 8..PART + 12].copy_from_slice(b"DXIL");
        c[XDAT..XDAT + 4].copy_from_slice(b"XDAT");
        put(&mut c, XDAT + 4, 1, 4);
        put(&mut c, XDAT + 8, 0x24, 4);
        put(&mut c, XDAT + 12, 0x0d, 4);
        put(&mut c, XDAT + 16, (BLOB - PART) as u64, 4);
        put(&mut c, XDAT + 20, 24 + packed.len() as u64, 4);
        c.extend(b"XBCH");
        c.extend(3_u32.to_le_bytes());
        c.extend((packed.len() as u64).to_le_bytes());
        c.extend((fssm.len() as u64).to_le_bytes());
        c.extend_from_slice(packed);
        let size = c.len().next_multiple_of(4);
        c.resize(size, 0);
        put(&mut c, 48, (size - PART) as u64, 4);
        // the colour of target 0 or the position out; a pixel program's position in (`v0`)
        let element = |name: &str, kind: u8, interp: u8| container::SigElement {
            name: name.into(),
            index: 0,
            kind,
            comp: 9,
            interp,
            row: Some(0),
            col: 0,
            cols: 4,
            usage: 0xF,
            half: false,
        };
        let position = element("SV_Position", 3, 4);
        let output = if stage == HwStage::Ps { element("SV_Target", 16, 0) } else { position.clone() };
        for (at, name, e, input) in [(36, b"OSG1", output, false), (40, b"ISG1", position, true)] {
            let none = input && stage != HwStage::Ps;
            let part = container::signature(if none { &[] } else { std::slice::from_ref(&e) }, input, 6);
            let here = c.len();
            put(&mut c, at, here as u64, 4);
            c.extend(name);
            c.extend((part.len() as u32).to_le_bytes());
            c.extend(part);
        }
        let total = c.len();
        put(&mut c, 24, total as u64, 4);
        c
    }

    fn validated(dxil: &[u8]) {
        if let Ok(mut v) = validator::Validator::load(validator::Validator::default_path().as_deref()) {
            v.validate(&mut dxil.to_vec()).expect("DXIL validation failed");
        }
    }

    /// The shader model's minor number.
    fn minor(s: &HostShader) -> u32 {
        let c = Container::parse(&s.dxil).unwrap();
        u32::from(c.part(FourCC::DXIL).unwrap().data[0] & 0xF)
    }

    /// Whether the module has the function attribute `[WaveOpsIncludeHelperLanes]`: its name
    /// as the bitcode writes it, one 6-bit variable-width number per letter, at any bit.
    fn counts_helpers(s: &HostShader) -> bool {
        let mut want = Vec::new();
        for &b in b"waveops-include-helper-lanes" {
            let mut v = u32::from(b);
            loop {
                let chunk = v & 31 | if v > 31 { 32 } else { 0 };
                want.extend((0..6).map(|i| chunk >> i & 1 != 0));
                v >>= 5;
                if v == 0 {
                    break;
                }
            }
        }
        let bits: Vec<bool> = s.dxil.iter().flat_map(|&b| (0..8).map(move |i| b >> i & 1 != 0)).collect();
        bits.windows(want.len()).any(|w| w == want)
    }

    /// `code` translated with `HLE_HELPER_WAVES` at `form`, taken for the program of hash `h`.
    fn pixel(code: &[u32], view: bool, form: u8, h: Option<u64>) -> HostShader {
        lower::set_host_helper_waves(true);
        TEST_HELPER_WAVES.set(Some(form));
        by_hash::TEST_PROGRAM_HASH.set(h);
        let made = translate(&container(HwStage::Ps, code, view));
        by_hash::TEST_PROGRAM_HASH.set(None);
        TEST_HELPER_WAVES.set(None);
        let made = made.expect("translate");
        validated(&made.dxil);
        made
    }

    fn first_lane_program() -> Vec<u32> {
        [&[FIRST_LANE, TAKE][..], &COLOUR, &[END]].concat()
    }

    /// A pixel program that reads the first lane: with `HLE_HELPER_WAVES=2` it is one of shader
    /// model 6.7 that counts the helper lanes; off, it is what the environment without the
    /// switch gives, 6.6 without the mark.
    #[test]
    fn a_first_lane_program_counts_helper_lanes_only_when_asked() {
        let code = first_lane_program();
        let on = pixel(&code, false, 2, None);
        assert_eq!(minor(&on), 7);
        assert!(counts_helpers(&on));
        let off = pixel(&code, false, 0, None);
        assert_eq!(minor(&off), 6);
        assert!(!counts_helpers(&off));
        let plain = translate(&container(HwStage::Ps, &code, false)).expect("translate");
        assert_eq!(off.dxil, plain.dxil);
    }

    /// A pixel program that writes to memory what its lanes counted together stays without the
    /// helper lanes, byte for byte as with the switch off; without the write it takes them.
    #[test]
    fn counted_lanes_written_to_memory_leave_helper_lanes_out() {
        let writes = [&VIEW[..], &[COUNT_LANES, TAKE], &STORE, &COLOUR, &[END]].concat();
        let reads = [&VIEW[..], &[COUNT_LANES, TAKE], &COLOUR, &[END]].concat();
        let on = pixel(&writes, true, 2, None);
        assert_eq!(minor(&on), 6);
        assert!(!counts_helpers(&on));
        assert_eq!(on.dxil, pixel(&writes, true, 0, None).dxil);
        assert_eq!(minor(&pixel(&reads, true, 2, None)), 7);
    }

    /// The programs of `by_hash::REAL_LANES` stay in 6.6, byte for byte, with the switch at 2.
    #[test]
    fn the_listed_programs_leave_helper_lanes_out() {
        let code = first_lane_program();
        let off = pixel(&code, false, 0, None);
        for &h in by_hash::REAL_LANES {
            let on = pixel(&code, false, 2, Some(h));
            assert_eq!(minor(&on), 6, "{h:016x}");
            assert_eq!(on.dxil, off.dxil, "{h:016x}");
        }
        assert_eq!(minor(&pixel(&code, false, 2, Some(by_hash::REAL_LANES[0] ^ 1))), 7);
    }

    /// The quad mask's variant kills pixels as it begins, and they go on as helper lanes: it stays in 6.6, byte for
    /// byte, with the switch at 2.
    #[test]
    fn the_quad_mask_variant_leaves_helper_lanes_out() {
        let made = |form| {
            lower::set_host_helper_waves(true);
            TEST_HELPER_WAVES.set(Some(form));
            let made = translate_quad_masked(&container(HwStage::Ps, &first_lane_program(), false));
            TEST_HELPER_WAVES.set(None);
            made.expect("translate")
        };
        let on = made(2);
        assert_eq!(minor(&on), 6);
        assert!(!counts_helpers(&on));
        assert_eq!(on.dxil, made(0).dxil);
    }

    /// A vertex program translated with `HLE_LEAN_STAGES` as `stages` `(all, shadows)`, taken
    /// for the program of hash `h`, on an AMD host, with the parts `arith` of `HLE_ARITH_LEAN`
    /// wherever they are not left out: what was chosen, and the translation.
    fn vertex(stages: (bool, bool), h: u64, arith: u32) -> ((bool, bool), Vec<u8>) {
        let code = [&[MAXIMUM][..], &POSITION, &[END]].concat();
        lower::TEST_HOST_AMD.set(Some(true));
        lower::TEST_LEAN_STAGES.set(Some(stages));
        by_hash::TEST_PROGRAM_HASH.set(Some(h));
        // (the parts are given here, never read from the environment)
        lower::TEST_ARITH_LEAN.set(Some(arith));
        let made = translate(&container(HwStage::Vs, &code, false));
        let chosen = lower::TEST_ENTERED.get();
        lower::TEST_ARITH_LEAN.set(None);
        by_hash::TEST_PROGRAM_HASH.set(None);
        lower::TEST_LEAN_STAGES.set(None);
        lower::TEST_HOST_AMD.set(None);
        let made = made.expect("translate");
        validated(&made.dxil);
        (chosen, made.dxil)
    }

    /// `HLE_LEAN_STAGES=shadows`: a vertex program of `by_hash::SHADOW_ONLY` takes the shorter
    /// forms, without the arithmetic ones; one outside the list takes none.
    #[test]
    fn only_listed_vertex_programs_take_the_shorter_forms() {
        let listed = by_hash::SHADOW_ONLY[0];
        let other = listed ^ 1;
        assert!(by_hash::SHADOW_ONLY.binary_search(&other).is_err());
        assert_eq!(vertex((false, true), listed, 0).0, (true, true));
        assert_eq!(vertex((false, true), other, 0).0, (false, false));
        assert_eq!(vertex((false, false), listed, 0).0, (false, false));
        assert_eq!(vertex((true, false), other, 0).0, (true, false));
    }

    /// With `HLE_ARITH_LEAN=max,med,mul,norm` a shadow program's arithmetic stays as it was,
    /// inside and outside [`translate`].
    #[test]
    fn shadow_programs_keep_their_arithmetic() {
        use lower::lean::{MAX, MED, MUL, NORM};
        let parts = MAX | MED | MUL | NORM;
        let listed = by_hash::SHADOW_ONLY[0];
        let shadow = vertex((false, true), listed, 0).1;
        assert_eq!(vertex((false, true), listed, parts).1, shadow);
        // (the program does tell the two apart: `all` gives it the arithmetic forms)
        assert_ne!(vertex((true, false), listed, parts).1, vertex((true, false), listed, 0).1);
    }
}
