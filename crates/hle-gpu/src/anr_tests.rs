use super::*;
use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};

#[test]
fn a_picture_goes_by_its_format_and_the_ten_bit_one_by_its_colours() {
    assert_eq!(transfer(DXGI_FORMAT_R16G16B16A16_FLOAT, false), TRANSFER_SCRGB);
    assert_eq!(transfer(DXGI_FORMAT_R10G10B10A2_UNORM, true), TRANSFER_PQ);
    assert_eq!(transfer(DXGI_FORMAT_R10G10B10A2_UNORM, false), TRANSFER_SRGB);
    assert_eq!(transfer(DXGI_FORMAT_R8G8B8A8_UNORM, true), TRANSFER_SRGB);
}

#[test]
fn a_field_of_the_library_ends_at_its_zero_or_its_size() {
    let text = |t: &str| t.bytes().map(|b| b as c_char).collect::<Vec<_>>();
    assert_eq!(field(&text("ampere\0rest")), "ampere");
    assert_eq!(field(&text("whole")), "whole");
    assert_eq!(field(&text("\0")), "");
}

const W: usize = 1280;
const H: usize = 720;
/// The square that moves: its side, its first left edge, its top, and how far it goes each frame.
const SIDE: usize = 320;
const LEFT: usize = 320;
const TOP: usize = 200;
const STEP: usize = 16;
const FRAMES: usize = 8;
/// Times the first picture is given before the square moves.
const STILL: usize = 130;

/// A soft pattern, the same for the same place: what a picture of a wall has.
fn pattern(x: usize, y: usize, seed: f32) -> [u8; 4] {
    let (x, y) = (x as f32, y as f32);
    let wave = |a: f32, b: f32, c: f32| ((x * a + y * b + seed * c).sin() * 0.5 + 0.5) * 255.0;
    [wave(0.11, 0.05, 1.0) as u8, wave(0.03, 0.13, 2.0) as u8, wave(0.07, -0.09, 3.0) as u8, 255]
}

/// The picture with the square's left edge at `left`, rows one after the other.
fn picture(left: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(W * H * 4);
    for y in 0..H {
        for x in 0..W {
            let inside = (left..left + SIDE).contains(&x) && (TOP..TOP + SIDE).contains(&y);
            let p = if inside { pattern(x - left, y, 40.0) } else { pattern(x / 2, y / 2, 7.0).map(|v| v / 3) };
            out.extend_from_slice(&[p[0], p[1], p[2], 255]);
        }
    }
    out
}

/// How far two pictures are around the square's path, a channel on average (0..255).
fn apart(a: &[u8], b: &[u8]) -> f64 {
    let (mut sum, mut n) = (0u64, 0u64);
    for y in TOP - 20..TOP + SIDE + 20 {
        for x in LEFT..LEFT + SIDE + STEP * FRAMES {
            for c in 0..3 {
                let i = (y * W + x) * 4 + c;
                sum += u64::from(a[i].abs_diff(b[i]));
                n += 1;
            }
        }
    }
    sum as f64 / n as f64
}

struct Card {
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    fence: ID3D12Fence,
    at: std::cell::Cell<u64>,
}

impl Card {
    fn open() -> Card {
        let device = crate::host::host().expect("a D3D12 device").device.clone();
        // SAFETY: plain objects of a live device.
        unsafe {
            let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let list = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
            let fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            Card { device, queue, allocator, list, fence, at: std::cell::Cell::new(0) }
        }
    }

    /// Runs what the list holds, waits for it and opens it again.
    fn run(&self) {
        // SAFETY: an open list of this queue's device; the card is waited for before its memory is used again.
        unsafe {
            self.list.Close().expect("the list is right");
            self.queue.ExecuteCommandLists(&[Some(self.list.cast().unwrap())]);
            let at = self.at.get() + 1;
            self.at.set(at);
            self.queue.Signal(&self.fence, at).unwrap();
            let event = CreateEventW(None, false, false, None).unwrap();
            self.fence.SetEventOnCompletion(at, event).unwrap();
            WaitForSingleObject(event, INFINITE);
            self.device.GetDeviceRemovedReason().expect("the card still answers");
            self.allocator.Reset().unwrap();
            self.list.Reset(&self.allocator, None).unwrap();
        }
    }

    fn resource(&self, heap: D3D12_HEAP_TYPE, desc: &D3D12_RESOURCE_DESC, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
        let heap = D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() };
        let mut made = None;
        // SAFETY: a filled description.
        unsafe { self.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, desc, state, None, &mut made) }.unwrap();
        made.unwrap()
    }

    fn buffer(&self, heap: D3D12_HEAP_TYPE, bytes: u64, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: bytes,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        self.resource(heap, &desc, state)
    }

    fn texture(&self, format: DXGI_FORMAT, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: W as u64,
            Height: H as u32,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        self.resource(D3D12_HEAP_TYPE_DEFAULT, &desc, state)
    }

    /// The copy between a texture of four bytes a pixel and a buffer, either way.
    fn copy(&self, texture: &ID3D12Resource, buffer: &ID3D12Resource, format: DXGI_FORMAT, up: bool) {
        let of = |r: &ID3D12Resource, kind, place| D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: the same pointer, held by the caller through the call, its count untouched.
            pResource: unsafe { std::mem::transmute_copy(r) },
            Type: kind,
            Anonymous: place,
        };
        let texture = of(texture, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX, D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 });
        let footprint = D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: W as u32, Height: H as u32, Depth: 1, RowPitch: PITCH as u32 };
        let placed = D3D12_PLACED_SUBRESOURCE_FOOTPRINT { Offset: 0, Footprint: footprint };
        let buffer = of(buffer, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT, D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: placed });
        let (to, from) = if up { (&texture, &buffer) } else { (&buffer, &texture) };
        // SAFETY: an open list; both live until it has run (the callers run it at once).
        unsafe { self.list.CopyTextureRegion(to, 0, 0, 0, from, None) };
    }

    fn turn(&self, r: &ID3D12Resource, before: D3D12_RESOURCE_STATES, after: D3D12_RESOURCE_STATES) {
        let barrier = D3D12_RESOURCE_BARRIER {
            Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
            Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
            Anonymous: D3D12_RESOURCE_BARRIER_0 {
                Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                    // SAFETY: as in `copy`.
                    pResource: unsafe { std::mem::transmute_copy(r) },
                    Subresource: 0,
                    StateBefore: before,
                    StateAfter: after,
                }),
            },
        };
        // SAFETY: an open list and a live texture in the state said.
        unsafe { self.list.ResourceBarrier(&[barrier]) };
    }

    /// A texture that holds `pixels` (four bytes each), in the state of a shader's read.
    fn filled(&self, format: DXGI_FORMAT, pixels: &[u8]) -> ID3D12Resource {
        let texture = self.texture(format, D3D12_RESOURCE_STATE_COPY_DEST);
        let buffer = self.buffer(D3D12_HEAP_TYPE_UPLOAD, (PITCH * H) as u64, D3D12_RESOURCE_STATE_GENERIC_READ);
        let mut at = std::ptr::null_mut();
        // SAFETY: the mapping holds H rows of PITCH bytes, and each row copied is shorter.
        unsafe {
            buffer.Map(0, None, Some(&mut at)).unwrap();
            for (y, row) in pixels.chunks_exact(W * 4).enumerate() {
                std::ptr::copy_nonoverlapping(row.as_ptr(), at.cast::<u8>().add(y * PITCH), row.len());
            }
            buffer.Unmap(0, None);
        }
        self.copy(&texture, &buffer, format, true);
        self.turn(&texture, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE);
        self.run();
        texture
    }

    /// What a texture in the state of unordered access holds.
    fn read(&self, texture: &ID3D12Resource, format: DXGI_FORMAT) -> Vec<u8> {
        let buffer = self.buffer(D3D12_HEAP_TYPE_READBACK, (PITCH * H) as u64, D3D12_RESOURCE_STATE_COPY_DEST);
        self.turn(texture, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE);
        self.copy(texture, &buffer, format, false);
        self.turn(texture, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
        self.run();
        let mut at = std::ptr::null_mut();
        let mut out = Vec::with_capacity(W * H * 4);
        // SAFETY: the mapping holds H rows of PITCH bytes.
        unsafe {
            buffer.Map(0, None, Some(&mut at)).unwrap();
            for y in 0..H {
                out.extend_from_slice(std::slice::from_raw_parts(at.cast::<u8>().add(y * PITCH), W * 4));
            }
            buffer.Unmap(0, None);
        }
        out
    }
}

/// A row in a copy's buffer: 1280 pixels of four bytes are a multiple of 256 as they are.
const PITCH: usize = W * 4;

/// One half-float of a whole number or a simple fraction.
fn half(v: f32) -> u16 {
    if v == 0.0 {
        return 0;
    }
    let bits = v.to_bits();
    let sign = (bits >> 16) & 0x8000;
    let exponent = ((bits >> 23) & 0xff) as i32 - 127 + 15;
    (sign | ((exponent as u32) << 10) | ((bits >> 13) & 0x3ff)) as u16
}

/// An eight-bit picture in the game's own format, ten bits a colour (`R10G10B10A2`), and back.
fn to_ten(picture: &[u8]) -> Vec<u8> {
    let wide = |v: u8| (u32::from(v) * 1023 + 127) / 255;
    picture
        .chunks_exact(4)
        .flat_map(|p| (wide(p[0]) | wide(p[1]) << 10 | wide(p[2]) << 20 | 3 << 30).to_le_bytes())
        .collect()
}

fn from_ten(picture: &[u8]) -> Vec<u8> {
    let narrow = |v: u32| (((v & 1023) * 255 + 511) / 1023) as u8;
    picture
        .chunks_exact(4)
        .flat_map(|p| {
            let v = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
            [narrow(v), narrow(v >> 10), narrow(v >> 20), 255]
        })
        .collect()
}

#[test]
fn ten_bits_a_colour_and_back_is_the_same_picture() {
    let all: Vec<u8> = (0..=255u8).flat_map(|v| [v, 255 - v, v / 2, 255]).collect();
    assert_eq!(from_ten(&to_ten(&all)), all);
}

/// On this PC's card, without the title: a square crosses a still wall, and the picture Apex's library makes between two
/// frames has it half way. It is so with the motion vectors as the title gives them (from a pixel to where it was, in
/// pixels), and worse with them turned round: the convention of [`Context::generate`] is the library's. Then three frames
/// to one, in the format the title presents (ten bits a colour): each has the square a quarter further on.
#[test]
#[ignore = "requires a D3D12 card Apex's SDK runs on, and HLE_ANR_PATH"]
fn the_picture_between_two_frames_has_the_square_half_way() {
    let most = prepare().unwrap_or_else(|why| panic!("{why}"));
    println!("{}; up to {} frames to one", said().unwrap(), most);
    let card = Card::open();
    let inside = |i: usize, p: usize| {
        let (x, y, left) = (p % W, p / W, LEFT + STEP * i);
        (left..left + SIDE).contains(&x) && (TOP..TOP + SIDE).contains(&y)
    };
    let depths: Vec<_> = (0..FRAMES)
        .map(|i| {
            let d: Vec<u8> = (0..W * H).flat_map(|p| (if inside(i, p) { 0.05f32 } else { 0.005 }).to_le_bytes()).collect();
            card.filled(DXGI_FORMAT_R32_FLOAT, &d)
        })
        .collect();
    let still = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
    let try_with = |name: &str, x: f32, ten: bool, count: usize| {
        let format = if ten { DXGI_FORMAT_R10G10B10A2_UNORM } else { DXGI_FORMAT_R8G8B8A8_UNORM };
        let pictures: Vec<_> = (0..FRAMES)
            .map(|i| {
                let p = picture(LEFT + STEP * i);
                card.filled(format, &if ten { to_ten(&p) } else { p })
            })
            .collect();
        let vectors: Vec<_> = (0..FRAMES)
            .map(|i| {
                let v: Vec<u8> = (0..W * H)
                    .flat_map(|p| {
                        let [a, b] = half(if inside(i, p) { x } else { 0.0 }).to_le_bytes();
                        [a, b, 0, 0]
                    })
                    .collect();
                card.filled(DXGI_FORMAT_R16G16_FLOAT, &v)
            })
            .collect();
        let outputs: Vec<_> = (0..count).map(|_| card.texture(format, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)).collect();
        let size = [W as u32, H as u32];
        let context = Context::make(&card.list, size, format, true, false, true).unwrap_or_else(|why| panic!("{why}"));
        card.run();
        // The first picture again and again: enough frames for the library to say what one costs the card.
        for (turn, i) in std::iter::repeat_n(0, STILL).chain(0..FRAMES).enumerate() {
            let frame = Frame {
                depth: &depths[i],
                vectors: &vectors[i],
                picture: &pictures[i],
                hudless: None,
                outputs: &outputs,
                render: size,
                vectors_size: size,
                vectors_scale: [1.0, 1.0],
                jitter: [0.0, 0.0],
                near: 0.1,
                far: 10000.0,
                depth_inverted: true,
                vectors_jittered: false,
                reset: turn == 0,
                clip_to_earlier: still,
                earlier_to_clip: still,
                right: [1.0, 0.0, 0.0],
                up: [0.0, 1.0, 0.0],
                forward: [0.0, 0.0, 1.0],
            };
            context.generate(&card.list, &frame).unwrap_or_else(|why| panic!("{name}, frame {i}: {why}"));
            card.run();
        }
        let made: Vec<_> = outputs
            .iter()
            .map(|o| {
                let p = card.read(o, format);
                if ten { from_ten(&p) } else { p }
            })
            .collect();
        let Some(Ok(api)) = API.get() else { unreachable!() };
        println!("{name}: {}", context.report(api));
        let last = LEFT + STEP * (FRAMES - 1);
        (1..).zip(&made).map(|(n, made)| {
            let at = |left: usize| apart(made, &picture(left));
            let here = last - STEP + (STEP * n + count.div_ceil(2)) / (count + 1); // (to the nearest pixel)
            let found = [at(last - STEP), at(here), at(last)];
            println!("{name}, {n} of {count}: from the frame before {:.2}, from its place {:.2}, from the last {:.2}", found[0], found[1], found[2]);
            if let Some(to) = std::env::var_os("HLE_ANR_TEST_OUT") {
                let to = std::path::Path::new(&to).join(format!("anr-{name}-{n}-{W}x{H}.rgba"));
                std::fs::write(&to, made).unwrap();
            }
            found
        }).collect::<Vec<_>>()
    };
    let step = STEP as f32;
    let right = try_with("to-where-it-was", -step, false, 1)[0];
    let wrong = try_with("turned-round", step, false, 1)[0];
    let none = try_with("no-vectors", 0.0, false, 1)[0];
    println!("half way: {:.2} as the title gives them, {:.2} turned round, {:.2} without", right[1], wrong[1], none[1]);
    assert!(right[1] < right[0] && right[1] < right[2], "the square is not half way: {right:?}");
    assert!(right[1] < wrong[1], "the vectors turned round do better: {right:?} against {wrong:?}");
    for (n, found) in (1..).zip(try_with("ten-bits", -step, true, most.min(3) as usize)) {
        assert!(found[1] < found[0] && found[1] < found[2], "frame {n} in ten bits is not in its place: {found:?}");
        assert!(found[1] < 2.0 * right[1] + 1.0, "frame {n} in ten bits is worse: {found:?} against {right:?}");
    }
}
