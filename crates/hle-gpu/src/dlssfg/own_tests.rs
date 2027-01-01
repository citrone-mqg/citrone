use super::*;

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

#[test]
fn only_who_asks_for_it_gets_it() {
    assert!(asked(Some(true)) && !asked(Some(false)) && !asked(None));
}

#[test]
fn a_frames_pictures_are_at_even_steps_of_the_cards_interval() {
    let made = Instant::now();
    for each in 0..=5u32 {
        let interval = ms(48);
        let times: Vec<Duration> = (0..=each).map(|k| due(made, interval, k, each).duration_since(made)).collect();
        assert_eq!(times[0], Duration::ZERO);
        // The next frame's first is a step after the last of this one.
        for pair in times.windows(2) {
            assert_eq!(pair[1] - pair[0], interval / (each + 1), "{each}");
        }
        assert_eq!(interval - times[each as usize], interval / (each + 1), "{each}");
    }
}

#[test]
fn a_stop_is_no_frames_time() {
    assert_eq!(smoothed(ms(40), ms(50)), ms(45));
    assert_eq!(smoothed(ms(40), ms(4000)), ms(40));
    // As `clamp_step`: a hitch counts for no more than 160 ms.
    assert_eq!(smoothed(ms(40), ms(200)), ms(100));
}

#[test]
fn the_queue_is_given_up_only_when_it_stays_late() {
    let run = |took: &[u64], step: Duration| {
        let mut late = Lateness::default();
        took.iter().flat_map(|&t| std::iter::repeat_n(ms(t), Lateness::OF)).position(|t| late.add(t, step).is_some())
    };
    // Let ahead: a copy's time, or a piece of work's, under a third of the step.
    assert_eq!(run(&[1, 1, 1, 1, 1], ms(22)), None);
    assert_eq!(run(&[7, 7, 7, 7, 7], ms(22)), None);
    // Small steps: 3 ms are never too late.
    assert_eq!(run(&[3, 3, 3, 3, 3], ms(4)), None);
    // Behind the title's work: given up at the third time in a row.
    assert_eq!(run(&[20, 20, 20, 20], ms(22)), Some(3 * Lateness::OF - 1));
    // A loading screen's stretch does not count with a later one.
    assert_eq!(run(&[20, 20, 1, 20, 20, 1], ms(22)), None);
}

#[test]
fn the_cards_line_says_the_steps_and_the_delay() {
    let t = Instant::now();
    let mut screen = Screen::new();
    for i in 0..40u32 {
        let at = t + ms(20) * i;
        let shown = if i % 2 == 0 { Shown::Generated(0) } else { Shown::Kept };
        screen.shown(&Sent { shown, since: at - ms(45), at: at - ms(1) }, at);
    }
    let line = screen.summary(ms(800)).unwrap();
    assert!(line.contains("5th percentile 20.0 ms, median 20.0, 95th 20.0, 99th 20.0"), "{line}");
    assert!(line.contains("into a generated one 20.0 ms, into the title's 20.0 ms"), "{line}");
    assert!(line.contains("1.0 ms after being sent") && line.ends_with("the title's own 45.0 ms after its present"), "{line}");
    assert!(Screen::new().summary(ms(800)).is_none());
}

// ---- On the card, with the engine's own code from the title's present on. ----

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;

/// What the pictures of the title's that were shown held as they were shown: a texel of each, in a buffer the card
/// writes. (The title of these tests paints each of its pictures in one value.)
static SEEN: Mutex<Option<(ID3D12Resource, u32)>> = Mutex::new(None);
const MOST_SEEN: u32 = 4096;

/// Beside the copy of a picture into the window ([`show`]).
pub(super) fn seen(list: &ID3D12GraphicsCommandList, pictures: &Pictures, shown: Shown) {
    let mut seen = held(&SEEN);
    let Some((buffer, at)) = seen.as_mut().filter(|(_, at)| *at < MOST_SEEN && shown == Shown::Kept) else { return };
    let from = D3D12_TEXTURE_COPY_LOCATION {
        pResource: std::mem::ManuallyDrop::new(Some(pictures.kept.clone())),
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
    };
    let to = D3D12_TEXTURE_COPY_LOCATION {
        pResource: std::mem::ManuallyDrop::new(Some(buffer.clone())),
        Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
            PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                Offset: u64::from(*at) * 256,
                Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: DXGI_FORMAT_R8G8B8A8_UNORM, Width: 1, Height: 1, Depth: 1, RowPitch: 256 },
            },
        },
    };
    let texel = D3D12_BOX { left: 5, top: 5, front: 0, right: 6, bottom: 6, back: 1 };
    // SAFETY: an open list; the picture in its state of rest, a copy's source; a place of the buffer's.
    unsafe { list.CopyTextureRegion(&to, 0, 0, 0, &from, Some(&texel)) };
    *at += 1;
    for held in [from, to] {
        drop(std::mem::ManuallyDrop::into_inner(held.pResource));
    }
}

/// The Agility SDK of the `D3D12` folder beside the test program, with its debug layer (`HLE_D3D12_DEBUG=1`), where the
/// program is linked to say so: `cargo rustc -p hle-gpu --lib --profile test -- -C link-arg=/EXPORT:D3D12SDKVersion,DATA
/// -C link-arg=/EXPORT:D3D12SDKPath,DATA`.
#[used]
#[unsafe(no_mangle)]
pub static D3D12SDKVersion: u32 = 620;
#[used]
#[unsafe(no_mangle)]
pub static D3D12SDKPath: SdkPath = SdkPath(c".\\D3D12\\".as_ptr());
/// A `const char*`, as the loader reads it.
#[repr(transparent)]
pub struct SdkPath(*const std::ffi::c_char);
// SAFETY: a pointer to a constant.
unsafe impl Sync for SdkPath {}

const LOAD: &str = "RWTexture2D<float4> t : register(u0); cbuffer c : register(b0) { uint n; }
[numthreads(8, 8, 1)] void main(uint3 id : SV_DispatchThreadID) {
    float4 v = id.xyxy * 0.001; for (uint i = 0; i < n; i++) v = frac(v * 1.37 + v.yzwx * 0.61);
    t[id.xy] = v; }";

/// What the engine says of frame generation, printed.
struct Said;

impl tracing::Subscriber for Said {
    fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
        *metadata.level() <= tracing::Level::INFO
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        struct Text(String);
        impl tracing::field::Visit for Text {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                if field.name() == "message" {
                    self.0 = format!("{value:?}");
                }
            }
        }
        let mut text = Text(String::new());
        event.record(&mut text);
        if text.0.contains("frame generation") || *event.metadata().level() <= tracing::Level::WARN {
            println!("  [{}] {}", event.metadata().level(), text.0);
        }
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

/// A stand-in of the title: it fills the card, paints its picture in a value of the frame's, and presents through
/// [`present`] as `crate::host` does.
struct Title {
    host: &'static Host,
    swap_chain: IDXGISwapChain3,
    size: [u32; 2],
    own_queue: bool,
    shown: crate::resource::HostTexture,
    copies: Arc<InputCopies>,
    views: ID3D12DescriptorHeap,
    plain: ID3D12DescriptorHeap,
    root: ID3D12RootSignature,
    load: ID3D12PipelineState,
    lists: Vec<(ID3D12CommandAllocator, ID3D12GraphicsCommandList, u64)>,
    fence: ID3D12Fence,
    sent: u64,
    /// Loops for a millisecond of the card's.
    loops: f64,
}

const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;
const BUFFERS: u32 = 3;
const FLAGS: DXGI_SWAP_CHAIN_FLAG = DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING;

fn plane(size: [u32; 2], format: DXGI_FORMAT, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: size[0].into(),
        Height: size[1],
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    texture(&desc, state).expect("a texture")
}

impl Title {
    fn open(size: [u32; 2], generator: Generator) -> Title {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let _ = tracing::subscriber::set_global_default(Said);
        let host = crate::host::host().expect("a D3D12 device");
        let _ = set_camera_source(camera);
        for line in prepare() {
            println!("{line}");
        }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            // SAFETY: a small window of this thread's, which takes no focus.
            unsafe {
                let style = WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
                let (class, name) = (windows::core::w!("STATIC"), windows::core::w!("pace check"));
                let hwnd = CreateWindowExW(style, class, name, WS_POPUP | WS_VISIBLE, 30, 30, 384, 216, None, None, None, None).unwrap();
                tx.send(hwnd.0 as usize).unwrap();
                let mut m = MSG::default();
                while GetMessageW(&mut m, None, 0, 0).as_bool() {
                    DispatchMessageW(&m);
                }
            }
        });
        let hwnd = windows::Win32::Foundation::HWND(rx.recv().unwrap() as *mut c_void);
        // SAFETY: plain object creation on a live device.
        unsafe {
            let device = &host.device;
            let factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).unwrap();
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: size[0],
                Height: size[1],
                Format: FORMAT,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: BUFFERS,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                Flags: FLAGS.0 as u32,
                ..Default::default()
            };
            let swap_chain = factory.CreateSwapChainForHwnd(host.graphics_queue(), hwnd, &desc, None, None).unwrap().cast().unwrap();
            let range = D3D12_DESCRIPTOR_RANGE { RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_UAV, NumDescriptors: 1, ..Default::default() };
            let params = [
                D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                    Anonymous: D3D12_ROOT_PARAMETER_0 { Constants: D3D12_ROOT_CONSTANTS { Num32BitValues: 1, ..Default::default() } },
                    ..Default::default()
                },
                D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                    Anonymous: D3D12_ROOT_PARAMETER_0 {
                        DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 1, pDescriptorRanges: &range },
                    },
                    ..Default::default()
                },
            ];
            let root = D3D12_ROOT_SIGNATURE_DESC { NumParameters: 2, pParameters: params.as_ptr(), ..Default::default() };
            let (mut blob, mut code) = (None, None);
            D3D12SerializeRootSignature(&root, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).unwrap();
            let bytes = |b: &windows::Win32::Graphics::Direct3D::ID3DBlob| {
                std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize()).to_vec()
            };
            let root: ID3D12RootSignature = device.CreateRootSignature(0, &bytes(&blob.unwrap())).unwrap();
            windows::Win32::Graphics::Direct3D::Fxc::D3DCompile(
                LOAD.as_ptr().cast(), LOAD.len(), None, None, None, windows::core::s!("main"), windows::core::s!("cs_5_1"), 0, 0, &mut code, None,
            )
            .unwrap();
            let code = bytes(&code.unwrap());
            let load = device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                })
                .unwrap();
            let heap = |flags| -> ID3D12DescriptorHeap {
                device
                    .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                        Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, NumDescriptors: 2, Flags: flags, NodeMask: 0,
                    })
                    .unwrap()
            };
            let (views, plain) = (heap(D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE), heap(D3D12_DESCRIPTOR_HEAP_FLAG_NONE));
            let render = [size[0] / 2, size[1] / 2];
            let copies = Arc::new(InputCopies {
                depth: plane(render, DXGI_FORMAT_R32_FLOAT, INPUT_REST),
                vectors: plane(render, DXGI_FORMAT_R16G16_FLOAT, INPUT_REST),
                made_for: [(0, 0, 0); 2],
            });
            let mut title = Title {
                host,
                swap_chain,
                size,
                own_queue: false,
                shown: crate::resource::HostTexture::of_test(plane(size, FORMAT, D3D12_RESOURCE_STATE_COMMON), 0),
                copies,
                views,
                plain,
                root,
                load,
                lists: Vec::new(),
                fence: device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap(),
                sent: 0,
                loops: 1.0,
            };
            title.viewed();
            // The card's clocks come up over the first rounds.
            for round in 0..14 {
                title.loops = if round == 0 { 20.0 } else { title.loops };
                let begun = Instant::now();
                let sent = title.work(20.0, None);
                wait_for(&title.fence, sent, ms(3000));
                title.loops *= 20.0 / (begun.elapsed().as_secs_f64() * 1e3).max(0.05);
            }
            ask_generator(Some(generator.index() as u32 + 1));
            title
        }
    }

    /// The views of the picture it paints, after it is made.
    fn viewed(&self) {
        // SAFETY: our heaps and texture.
        unsafe {
            for heap in [&self.views, &self.plain] {
                self.host.device.CreateUnorderedAccessView(&self.shown.texture, None, None, heap.GetCPUDescriptorHandleForHeapStart());
            }
        }
    }

    fn run(&mut self, record: impl FnOnce(&Title, &ID3D12GraphicsCommandList)) -> u64 {
        // SAFETY: lists of ours, each used again once it has run.
        unsafe {
            let done = self.fence.GetCompletedValue();
            let at = self.lists.iter().position(|l| l.2 <= done).unwrap_or_else(|| {
                let allocator: ID3D12CommandAllocator = self.host.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                let list: ID3D12GraphicsCommandList =
                    self.host.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                list.Close().unwrap();
                self.lists.push((allocator, list, 0));
                self.lists.len() - 1
            });
            let (allocator, list, _) = self.lists[at].clone();
            allocator.Reset().unwrap();
            list.Reset(&allocator, None).unwrap();
            record(self, &list);
            list.Close().unwrap();
            self.sent += 1;
            self.lists[at].2 = self.sent;
            self.host.run_own(&list, &self.fence, self.sent).unwrap();
            self.sent
        }
    }

    /// `for_ms` of the card's time in pieces of about a millisecond, then the picture painted in `value`.
    fn work(&mut self, for_ms: f64, value: Option<u8>) -> u64 {
        self.run(|t, list| {
            // SAFETY: an open list; our objects.
            unsafe {
                list.SetDescriptorHeaps(&[Some(t.views.clone())]);
                list.SetComputeRootSignature(&t.root);
                list.SetPipelineState(&t.load);
                list.SetComputeRootDescriptorTable(1, t.views.GetGPUDescriptorHandleForHeapStart());
                let (rest, written) = (D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
                list.ResourceBarrier(&[transition(&t.shown.texture, rest, written)]);
                let barrier = D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() };
                let pieces = for_ms.ceil().max(1.0);
                for _ in 0..pieces as u32 {
                    list.SetComputeRoot32BitConstant(0, (t.loops * for_ms / pieces).max(1.0) as u32, 0);
                    list.Dispatch(t.size[0] / 8, t.size[1] / 8, 1);
                    list.ResourceBarrier(std::slice::from_ref(&barrier));
                }
                if let Some(value) = value {
                    let (gpu, cpu) = (t.views.GetGPUDescriptorHandleForHeapStart(), t.plain.GetCPUDescriptorHandleForHeapStart());
                    list.ClearUnorderedAccessViewFloat(gpu, cpu, &t.shown.texture, &[f32::from(value) / 255.0; 4], &[]);
                }
                list.ResourceBarrier(&[transition(&t.shown.texture, written, rest)]);
            }
        })
    }

    fn to_queue(&mut self, own: bool) {
        before_resize(self.host);
        let sent = self.sent;
        wait_for(&self.fence, sent, ms(3000));
        assert!(put_on(self.host, &self.swap_chain, own, self.size, FORMAT, (BUFFERS, FLAGS)));
        self.own_queue = own;
    }

    /// As `crate::host` presents a frame: the swap chain put on the queue asked for, then [`present`], then, where
    /// that left it to the caller, a copy of its own. Whether [`present`] showed it.
    fn present(&mut self, inputs: bool, plain: bool) -> bool {
        let own = !plain && wanted();
        if own != self.own_queue {
            self.to_queue(own);
        }
        let render = [self.size[0] / 2, self.size[1] / 2];
        *held(&SUBMITTED) = inputs.then(|| Inputs {
            copies: self.copies.clone(),
            render,
            vectors_size: render,
            vectors_scale: [render[0] as f32, render[1] as f32],
            jitter: [0.0; 2],
            reset: false,
            planes: [0.1, 1000.0],
            fov: 1.0,
            depth_inverted: false,
            vectors_jittered: false,
            vectors_at_output: false,
            camera: camera(),
        });
        let ours = present(self.host, &self.swap_chain.clone(), &self.shown, &[], self.size, (self.size, FORMAT), plain, self.own_queue);
        if !ours {
            if self.own_queue {
                self.to_queue(false);
            }
            // SAFETY: the swap chain's current buffer, nothing of whose is waiting; the picture in its state of rest.
            unsafe {
                let back: ID3D12Resource = self.swap_chain.GetBuffer(self.swap_chain.GetCurrentBackBufferIndex()).unwrap();
                self.run(|t, list| {
                    list.ResourceBarrier(&[transition(&back, D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_COPY_DEST)]);
                    list.CopyResource(&back, &t.shown.texture);
                    list.ResourceBarrier(&[transition(&back, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_PRESENT)]);
                });
                let shown = self.swap_chain.Present(0, DXGI_PRESENT_ALLOW_TEARING);
                assert!(shown.is_ok(), "{shown:?}: {:?}", self.host.device.GetDeviceRemovedReason());
            }
        }
        ours
    }

    /// Everything it sent, and everything shown, has run.
    fn end(mut self) {
        ask(0);
        self.present(false, false);
        let sent = self.run(|_, _| {});
        assert!(wait_for(&self.fence, sent, ms(3000)), "the card stands");
        // SAFETY: plain queries; each message's bytes are as long as the layer says.
        unsafe {
            self.host.device.GetDeviceRemovedReason().expect("the card still answers");
            // (With `HLE_D3D12_DEBUG=1`: what the debug layer says against it.)
            let Ok(layer) = self.host.device.cast::<ID3D12InfoQueue>() else { return };
            let mut against = Vec::new();
            for at in 0..layer.GetNumStoredMessages() {
                let mut bytes = 0;
                let _ = layer.GetMessage(at, None, &mut bytes);
                let mut room = vec![0u64; bytes.div_ceil(8)];
                let message = room.as_mut_ptr().cast::<D3D12_MESSAGE>();
                if layer.GetMessage(at, Some(message), &mut bytes).is_ok()
                    && matches!((*message).Severity, D3D12_MESSAGE_SEVERITY_CORRUPTION | D3D12_MESSAGE_SEVERITY_ERROR)
                {
                    against.push(std::ffi::CStr::from_ptr((*message).pDescription.cast()).to_string_lossy().into_owned());
                }
            }
            println!("the debug layer: {} messages, {} errors", layer.GetNumStoredMessages(), against.len());
            against.dedup();
            assert!(against.is_empty(), "{:#?}", &against[..against.len().min(4)]);
        }
    }
}

fn camera() -> Option<Camera> {
    let matrix = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
    Some(Camera { matrix, near: 0.1, far: 1000.0, fov_degrees: 1f32.to_degrees(), aspect: 16.0 / 9.0 })
}

fn told_of(name: &str, or: f64) -> f64 {
    std::env::var("HLE_TEST_PACE")
        .ok()
        .and_then(|all| all.split(',').find_map(|one| one.split_once('=').filter(|(n, _)| *n == name)?.1.parse().ok()))
        .unwrap_or(or)
}

fn generator_told() -> Generator {
    Generator::ALL[told_of("by", 3.0) as usize - 1]
}

fn watch(host: &Host) {
    *held(&SEEN) = host.readback_for_test(u64::from(MOST_SEEN) * 256).map(|b| (b, 0));
}

/// The values of the title's pictures shown since [`watch`], in order.
fn watched() -> Vec<u8> {
    let Some((buffer, count)) = held(&SEEN).take() else { return Vec::new() };
    let mut at = std::ptr::null_mut();
    // SAFETY: a buffer of `MOST_SEEN` places, which the card has written by now.
    unsafe {
        buffer.Map(0, None, Some(&mut at)).unwrap();
        (0..count as usize).map(|i| at.cast::<u8>().add(i * 256).read_volatile()).collect()
    }
}

/// The check of the checks: a window's buffer written on a queue the swap chain is not on. On the software adapter
/// only (on a card it can take the driver down).
#[test]
#[ignore = "shows a small window on the software adapter"]
fn a_buffer_written_on_another_queue_is_found_out() {
    assert!(std::env::var_os("HLE_TEST_WARP").is_some_and(|v| v == "1"), "never on the card");
    let mut title = Title::open([1280, 720], Generator::Mvfg);
    title.to_queue(true);
    title.work(1.0, Some(7));
    // SAFETY: a buffer of ours, in its state of rest.
    unsafe {
        let back: ID3D12Resource = title.swap_chain.GetBuffer(title.swap_chain.GetCurrentBackBufferIndex()).unwrap();
        let sent = title.run(|t, list| {
            list.ResourceBarrier(&[transition(&back, D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_COPY_DEST)]);
            list.CopyResource(&back, &t.shown.texture);
            list.ResourceBarrier(&[transition(&back, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_PRESENT)]);
        });
        wait_for(&title.fence, sent, ms(3000));
        let shown = title.swap_chain.Present(0, DXGI_PRESENT_ALLOW_TEARING);
        println!("the present says {shown:?}, the device {:?}", title.host.device.GetDeviceRemovedReason());
    }
    let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| title.end()));
    assert!(found.is_err(), "nothing found it out");
}

/// How even the pictures come out with the card full, by the card's own clock; `HLE_FG_OWN_QUEUE` `0` and `1` are the
/// two ways, `HLE_TEST_PACE` the load (`gpu=40,cpu=28,each=1,deep=1,secs=4,by=3`: by the generator's number). Every
/// one of the title's pictures is shown, once, in order, holding what the title painted.
#[test]
#[ignore = "shows a small window and fills the card for some six seconds"]
fn the_pictures_come_at_even_steps_with_the_card_full() {
    let (gpu, cpu, each, deep) = (told_of("gpu", 40.0), told_of("cpu", 28.0), told_of("each", 1.0) as u32, told_of("deep", 1.0) as usize);
    let size = [told_of("w", 2560.0) as u32, told_of("h", 1440.0) as u32];
    let mut title = Title::open(size, generator_told());
    assert_eq!(ask(each), each, "{:?}", offered());
    const PARTS: usize = 8;
    let (mut behind, mut frames, mut counted) = (VecDeque::new(), 0u32, 0u32);
    let (warm, secs) = (ms(1200), told_of("secs", 4.0));
    let begun = Instant::now();
    let (mut from, mut blocked) = (None, Duration::ZERO);
    while from.is_none_or(|f: Instant| f.elapsed().as_secs_f64() < secs) {
        if behind.len() >= deep {
            wait_for(&title.fence, behind.pop_front().unwrap(), ms(3000));
        }
        for part in 0..PARTS {
            std::thread::sleep(Duration::from_secs_f64(cpu / PARTS as f64 / 1e3));
            let value = (part == PARTS - 1).then_some(frames as u8);
            let sent = title.work(gpu / PARTS as f64, value);
            if value.is_some() {
                behind.push_back(sent);
            }
        }
        let called = Instant::now();
        assert!(
            title.present(true, false) || frames == 0,
            "frame {frames} went the plain way: {:?}; no inputs {}, no camera {}, failed {:?}",
            offered(),
            NO_INPUTS.load(Relaxed),
            NO_CAMERA.load(Relaxed),
            FAILED.each_ref().map(|f| f.load(Relaxed))
        );
        blocked += called.elapsed();
        frames += 1;
        if from.is_none() && begun.elapsed() > warm {
            from = Some(Instant::now());
            (blocked, counted) = (Duration::ZERO, frames);
            if let Some(p) = held(&PRESENTING).as_mut() {
                p.screen = Screen::new();
            }
            watch(title.host);
        }
    }
    let took = from.unwrap().elapsed();
    let line = held(&PRESENTING).as_mut().and_then(|p| p.screen.summary(took)).unwrap_or_default();
    let own = title.own_queue;
    let lists = held(&PRESENTING).as_ref().map_or(0, |p| p.own.as_ref().map_or(p.lists.len(), |o| o.lists.len()));
    println!("{lists} lists made for {frames} frames");
    assert!(lists < 40, "the lists are not taken again");
    title.end();
    let counted = frames - counted;
    println!(
        "{}: {:.1} of the title's frames a second; its present takes {:.2} ms; {line}",
        if own { "on its own queue" } else { "on the graphics queue" },
        f64::from(counted) / took.as_secs_f64(),
        blocked.as_secs_f64() * 1e3 / f64::from(counted)
    );
    if own {
        let seen = watched();
        assert!(seen.len() + 3 >= counted as usize, "{} of {counted} shown", seen.len());
        for pair in seen.windows(2) {
            assert_eq!(pair[1], pair[0].wrapping_add(1), "a picture left out, shown twice or painted over: {seen:?}");
        }
    }
}

/// Whatever changes between two frames (the count, off and on, no inputs, a frame read back, another size), every
/// one of the title's pictures handed to us is shown in order, none painted over, and nothing stands still.
#[test]
#[ignore = "shows a small window for some seconds"]
fn what_changes_between_two_frames_loses_no_picture() {
    let mut title = Title::open([1280, 720], generator_told());
    let most = ask(5);
    assert!(most >= 1, "{:?}", offered());
    let own = wanted();
    watch(title.host);
    let (mut ours, mut longest, mut changes) = (Vec::new(), Duration::ZERO, 1);
    for frame in 0..420u32 {
        match frame {
            0 | 200 => drop(ask(1)),
            60 => drop(ask(most)),
            120 | 300 => drop(ask(0)),
            140 | 310 => drop(ask(1)),
            // The swap chain's buffers made again for another size, as `crate::host` does it.
            250 | 350 => {
                before_resize(title.host);
                title.size = if frame == 250 { [1600, 900] } else { [1280, 720] };
                let sent = title.run(|_, _| {});
                wait_for(&title.fence, sent, ms(3000));
                title.shown = crate::resource::HostTexture::of_test(plane(title.size, FORMAT, D3D12_RESOURCE_STATE_COMMON), 0);
                title.viewed();
                if title.own_queue {
                    assert!(put_on(title.host, &title.swap_chain, true, title.size, FORMAT, (BUFFERS, FLAGS)));
                } else {
                    // SAFETY: nothing names a buffer.
                    unsafe { title.swap_chain.ResizeBuffers(BUFFERS, title.size[0], title.size[1], FORMAT, FLAGS) }.unwrap();
                }
            }
            _ => {}
        }
        title.work(3.0, Some(frame as u8));
        let (inputs, plain) = (!(80..90).contains(&frame), (100..103).contains(&frame));
        let (called, on) = (Instant::now(), title.own_queue);
        if title.present(inputs, plain) && (title.own_queue || !own) {
            ours.push(frame as u8);
        }
        longest = longest.max(called.elapsed());
        if called.elapsed() > ms(60) {
            println!("frame {frame}: its present took {:.0} ms", called.elapsed().as_secs_f64() * 1e3);
            // (Where nothing is made anew: frames without inputs, a menu's.)
            assert!(!(81..100).contains(&frame) || std::env::var_os("HLE_TEST_WARP").is_some(), "frame {frame} stood");
        }
        changes += usize::from(on != title.own_queue || matches!(frame, 250 | 350));
        std::thread::sleep(ms(if frame % 7 == 0 { 9 } else { 2 }));
    }
    title.end();
    let seen = watched();
    println!("{} pictures handed over, {} shown; the longest present {:.1} ms", ours.len(), seen.len(), longest.as_secs_f64() * 1e3);
    // (Apex's library is a second or two being loaded, whichever the queue. The software adapter takes a second for what a card does in milliseconds.)
    let most = if std::env::var_os("HLE_TEST_WARP").is_some() { ms(5000) } else if generator_told() == Generator::Anr { ms(3000) } else { ms(1000) };
    assert!(longest < most, "a present stood for {longest:?}");
    assert!(ours.len() > 300, "{}", ours.len());
    if own {
        // (Those still waiting when the buffers are made again, or it goes off, go with them.)
        let mut left = ours.iter();
        for value in &seen {
            assert!(left.any(|o| o == value), "{value} out of order, twice, or painted over: {seen:?}");
        }
        assert!(seen.len() + SETS * changes >= ours.len(), "{} of {} shown", seen.len(), ours.len());
    }
}
