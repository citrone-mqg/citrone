// 39f0e9aeb156a61c, compute: CS_ScreenProbes_ActivateRays. One group (one wave of 32) is one screen probe: it takes the probe's neighbours of
// the last frame, decides how many rays and how many more probes the tile needs, places those, and writes the rays' directions.
//
// Why a replacement: the console compiler unrolled the search below into some 1,300 blocks of early exits, twice. The translation keeps that
// shape and the host's compiler answers with a state machine (97,752 instructions, 256 vector registers, 4,790 scratch accesses, 25,818
// first-lane reads). This file: 8,014 instructions, 88 registers, no scratch.
//
// The text: the layer's translation turned into structured HLSL instruction by instruction, every name vN the translation's value N, every
// block marked with its number. What is not the translation's:
// - the two searches (blocks 3224-7454 and 8849-12996) are one call each of `cell_valid`: whether at least one of the 8 cells around the
//   point, (x + 0..1, y + 0..1, z + 0..1), is inside the level's grid and has bit 0x20000000 clear. Shown by running the translation's own
//   blocks over every class of coordinates and grid sizes, and at each every path (each cell read valid or not): the cells read are those 8,
//   at those indices, and the answer is that one. No cell has a priority: only the yes or no is used;
// - the chains of compares on the 5-bit material kind (blocks 1993-2052, 7675-7734) are the table KINDS;
// - block pairs ending in the same test share it (7454/7456, 13387/13389, and the edges into 2965 and 8605).
// Lanes: both searches lie where every branch above them is the same for the whole wave, and their inputs are first-lane reads, so all
// 32 lanes are there: lane i tests corner i & 7 and the wave joins the answers.
// Floats: to give the translation's bits, every one, its `mad` must stay fused (v_fma_f32) and its products and sums must stay apart.
// `precise` cannot say that: it reaches every `mad` that feeds a precise value, and AMD's compiler then does it as a product and a sum. Without
// `precise` dxc marks products and sums `fast` and the driver fuses them. Either way about 1 packed ray in 10,000 differs, by a unit or
// a few in the last place or, rarely, by a whole other ray. So every product and sum here is itself a fused `mad`, with a 1.0 or a -0.0 that no compiler can see through
// (mul_, add_, sub_, rcp_ below): one rounding, the same value and sign of zero as the plain product or sum.
// Do not put a `[noinline]` function around a `mad` instead: AMD's compiler fails on it and the device is lost.
// Caps: the translation's 4,096 passes on every loop stay.
#include "view_heap_layout.hlsli"
cbuffer UserData : register(b0, space0) { uint4 ud[2]; }
ByteAddressBuffer T252 : register(t252, space1);
ByteAddressBuffer T253 : register(t253, space1);
SamplerState s0 : register(s0, space0);
SamplerState s1 : register(s1, space0);
groupshared uint lds[128];
static const uint KINDS[32] = { 0u, 1u, 4u, 2u, 64u, 16u, 128u, 8u, 4096u, 512u, 16384u, 32768u, 98304u, 5u, 32769u, 98305u, 3u, 4097u, 12u, 44u, 10u, 1058u, 1570u, 576u, 32832u, 33280u, 135168u, 135184u, 262144u, 8224u, 0u, 0u };

static float one, zero, nil; // 1.0 and -0.0, set in main from a value the compilers cannot know
float mul_(float a, float b) { return mad(a, b, zero); }
float add_(float a, float b) { return mad(a, one, b); }
float sub_(float a, float b) { return mad(-b, one, a); }
float rcp_(float a) { return 1.0f / mad(a, one, zero); } // apart from what made `a`: else 1 / sqrt becomes one v_rsq
uint raw_load(uint h, uint o) { ByteAddressBuffer b = ResourceDescriptorHeap[h]; return b.Load(o); }
uint2 raw_load2(uint h, uint o) { ByteAddressBuffer b = ResourceDescriptorHeap[h]; return b.Load2(o); }
uint3 raw_load3(uint h, uint o) { ByteAddressBuffer b = ResourceDescriptorHeap[h]; return b.Load3(o); }
uint4 raw_load4(uint h, uint o) { ByteAddressBuffer b = ResourceDescriptorHeap[h]; return b.Load4(o); }
uint3 rw_load3(uint h, uint o) { RWByteAddressBuffer b = ResourceDescriptorHeap[h]; return b.Load3(o); }
void rw_store3(uint h, uint o, uint3 v) { RWByteAddressBuffer b = ResourceDescriptorHeap[h]; b.Store3(o, v); }
void rw_add(uint h, uint o, uint v) { RWByteAddressBuffer b = ResourceDescriptorHeap[h]; b.InterlockedAdd(o, v); }
float4 buf_load(uint h, uint i) { Buffer<float4> b = ResourceDescriptorHeap[h]; return b[i]; }
void buf_store(uint h, uint i, float4 v) { RWBuffer<float4> b = ResourceDescriptorHeap[h]; b[i] = v; }
float4 tex_load(uint h, uint x, uint y) { Texture2D<float4> t = ResourceDescriptorHeap[h]; return t.Load(int3(x, y, 0)); }
uint4 tex_load_u(uint h, uint x, uint y) { Texture2D<uint4> t = ResourceDescriptorHeap[h]; return t.Load(int3(x, y, 0)); }
float4 tex_level(uint h, SamplerState s, float2 uv, float l) { Texture2D<float4> t = ResourceDescriptorHeap[h]; return t.SampleLevel(s, uv, l); }
float4 tex_gather(uint h, SamplerState s, float2 uv) { Texture2D<float4> t = ResourceDescriptorHeap[h]; return t.GatherRed(s, uv); }

#ifdef COPERTURA
void copri(uint n) { rw_add(min(T252.Load(((ud[1].y + 448u) >> 5u) << 2u), NULL_SLOT), 131072u + 4u * n, 1u); } // tests only: lanes per block
#endif
// Whether one of the 8 cells around (x, y, z) in grid `level` (side * side * height cells a level) is inside it and valid, one corner a lane.
bool cell_valid(uint x, uint y, uint z, uint level, uint side, uint height, uint entry, uint lane)
{
    uint X = x + (lane & 1u), Y = y + ((lane >> 1u) & 1u), Z = z + ((lane >> 2u) & 1u);
    bool inside = X < side && Y < side && Z < height && (int)(X | Y | Z) >= 0;
    uint h = min(T252.Load((entry >> 5u) << 2u), NULL_SLOT);
    uint i = min(level * side * side * height + X * height * side + Y * height + Z, 134217727u);
    uint c = asuint(buf_load(h, i).x);
    return WaveActiveAnyTrue(inside && (c & 0x20000000u) == 0u);
}

[WaveSize(32)]
[numthreads(32, 1, 1)]
void main(uint3 gid : SV_GroupID, uint lane : SV_GroupThreadID)
{
    uint group = gid.x;
    one = asfloat(0x3f800000u | (gid.x >> 16u)); // a group's number is under 65,536: always 1.0 and -0.0
    zero = asfloat(0x80000000u | (gid.x >> 16u)); nil = asfloat(asuint(zero) & 0x7FFFFFFFu);
    uint v180 = (uint)0, v181 = (uint)0, v240 = (uint)0, v390 = (uint)0, v391 = (uint)0, v396 = (uint)0, v401 = (uint)0, v402 = (uint)0, v407 = (uint)0, v725 = (uint)0, v730 = (uint)0, v984 = (uint)0, v985 = (uint)0, v1012 = (uint)0, v1013 = (uint)0, v1014 = (uint)0;
    uint v1035 = (uint)0, v1127 = (uint)0, v1386 = (uint)0, v1613 = (uint)0, v1614 = (uint)0, v1615 = (uint)0, v1616 = (uint)0, v1617 = (uint)0, v2220 = (uint)0, v2329 = (uint)0, v2356 = (uint)0, v2357 = (uint)0, v2358 = (uint)0, v2544 = (uint)0, v2545 = (uint)0, v2546 = (uint)0;
    uint v2549 = (uint)0, v2550 = (uint)0, v2551 = (uint)0, v2556 = (uint)0, v2557 = (uint)0, v2558 = (uint)0, v2561 = (uint)0, v2562 = (uint)0, v2563 = (uint)0, v2564 = (uint)0, v2619 = (uint)0, v2620 = (uint)0, v2621 = (uint)0, v2622 = (uint)0, v2687 = (uint)0, v2702 = (uint)0;
    uint v2703 = (uint)0, v2706 = (uint)0, v2707 = (uint)0, v2709 = (uint)0, v2710 = (uint)0, v2712 = (uint)0, v2713 = (uint)0, v2718 = (uint)0, v2719 = (uint)0, v2720 = (uint)0, v2721 = (uint)0, v2722 = (uint)0, v2723 = (uint)0, v2726 = (uint)0, v2727 = (uint)0, v2728 = (uint)0;
    uint v2729 = (uint)0, v2732 = (uint)0, v2733 = (uint)0, v2735 = (uint)0, v2736 = (uint)0, v2737 = (uint)0, v2802 = (uint)0, v2803 = (uint)0, v2804 = (uint)0, v2925 = (uint)0, v2962 = (uint)0, v2966 = (uint)0, v3034 = (uint)0, v3038 = (uint)0, v3150 = (uint)0, v3154 = (uint)0;
    uint v3178 = (uint)0, v3179 = (uint)0, v3180 = (uint)0, v3181 = (uint)0, v3182 = (uint)0, v3209 = (uint)0, v7458 = (uint)0, v7484 = (uint)0, v7486 = (uint)0, v7487 = (uint)0, v7488 = (uint)0, v7552 = (uint)0, v7553 = (uint)0, v7888 = (uint)0, v7997 = (uint)0, v8024 = (uint)0;
    uint v8025 = (uint)0, v8026 = (uint)0, v8233 = (uint)0, v8234 = (uint)0, v8237 = (uint)0, v8239 = (uint)0, v8240 = (uint)0, v8241 = (uint)0, v8245 = (uint)0, v8246 = (uint)0, v8249 = (uint)0, v8250 = (uint)0, v8252 = (uint)0, v8253 = (uint)0, v8254 = (uint)0, v8308 = (uint)0;
    uint v8309 = (uint)0, v8310 = (uint)0, v8313 = (uint)0, v8376 = (uint)0, v8391 = (uint)0, v8392 = (uint)0, v8395 = (uint)0, v8396 = (uint)0, v8398 = (uint)0, v8399 = (uint)0, v8401 = (uint)0, v8402 = (uint)0, v8407 = (uint)0, v8408 = (uint)0, v8409 = (uint)0, v8410 = (uint)0;
    uint v8411 = (uint)0, v8412 = (uint)0, v8415 = (uint)0, v8416 = (uint)0, v8417 = (uint)0, v8418 = (uint)0, v8421 = (uint)0, v8423 = (uint)0, v8424 = (uint)0, v8425 = (uint)0, v8426 = (uint)0, v8491 = (uint)0, v8492 = (uint)0, v8493 = (uint)0, v8567 = (uint)0, v8602 = (uint)0;
    uint v8606 = (uint)0, v8674 = (uint)0, v8678 = (uint)0, v8790 = (uint)0, v8794 = (uint)0, v8803 = (uint)0, v8804 = (uint)0, v8805 = (uint)0, v8806 = (uint)0, v8807 = (uint)0, v8834 = (uint)0, v12999 = (uint)0, v13016 = (uint)0, v13084 = (uint)0, v13085 = (uint)0, v13086 = (uint)0;
    uint v13087 = (uint)0, v13088 = (uint)0, v13089 = (uint)0, v13090 = (uint)0, v13095 = (uint)0, v13096 = (uint)0, v13097 = (uint)0, v13098 = (uint)0, v13365 = (uint)0, v13366 = (uint)0, v13367 = (uint)0, v13372 = (uint)0, v13373 = (uint)0, v13392 = (uint)0, v13393 = (uint)0, v13437 = (uint)0;
    uint v13438 = (uint)0, v13441 = (uint)0, v13442 = (uint)0, v13443 = (uint)0, v13456 = (uint)0, v13457 = (uint)0, v13458 = (uint)0, v13522 = (uint)0, v13523 = (uint)0, v13525 = (uint)0, v13539 = (uint)0, v13552 = (uint)0, v13554 = (uint)0, v13742 = (uint)0, v13743 = (uint)0, v13843 = (uint)0;
    uint v13844 = (uint)0, v90003 = (uint)0, v90021 = (uint)0, v90022 = (uint)0, v90023 = (uint)0;
    float v392 = (float)0, v393 = (float)0, v394 = (float)0, v395 = (float)0, v397 = (float)0, v398 = (float)0, v403 = (float)0, v404 = (float)0, v405 = (float)0, v406 = (float)0, v408 = (float)0, v409 = (float)0, v726 = (float)0, v727 = (float)0, v728 = (float)0, v729 = (float)0;
    float v731 = (float)0, v732 = (float)0, v787 = (float)0, v788 = (float)0, v789 = (float)0, v1015 = (float)0, v1016 = (float)0, v1036 = (float)0, v1618 = (float)0, v2148 = (float)0, v2243 = (float)0, v2513 = (float)0, v2514 = (float)0, v2515 = (float)0, v2547 = (float)0, v2548 = (float)0;
    float v2552 = (float)0, v2559 = (float)0, v2560 = (float)0, v2565 = (float)0, v2623 = (float)0, v2624 = (float)0, v2625 = (float)0, v2715 = (float)0, v2716 = (float)0, v2717 = (float)0, v2730 = (float)0, v2731 = (float)0, v2734 = (float)0, v7821 = (float)0, v7911 = (float)0, v8202 = (float)0;
    float v8203 = (float)0, v8204 = (float)0, v8235 = (float)0, v8236 = (float)0, v8238 = (float)0, v8247 = (float)0, v8248 = (float)0, v8251 = (float)0, v8311 = (float)0, v8312 = (float)0, v8314 = (float)0, v8404 = (float)0, v8405 = (float)0, v8406 = (float)0, v8419 = (float)0, v8420 = (float)0;
    float v8422 = (float)0, v13091 = (float)0, v13092 = (float)0, v13093 = (float)0, v13094 = (float)0, v13099 = (float)0, v13368 = (float)0, v13394 = (float)0, v13439 = (float)0, v13444 = (float)0, v13459 = (float)0, v13744 = (float)0, v13845 = (float)0, v90024 = (float)0;
    bool v8568 = (bool)0;
    // 0
    uint4 v4 = ud[1u];
    uint v6 = (group + v4.z);
    uint v9 = (v6 * 12u);
    uint v16 = T252.Load(min((((v4.y + 320u) >> 5u) << 2u), 0x7fffffc0u));
    uint v27 = T253.Load(min((min(v16, 2097151u) << 2u), 0x7fffffc0u));
    uint v30 = select(((v16 >> 31u) != 0u), (v16 << 4u), v27);
    uint v31 = (v9 + v30);
    uint v37 = min(select((v31 < v30), v9, v31), 0x7fffffc0u);
    uint3 v38 = rw_load3(min(v16, NULL_SLOT), v37);
    uint v49 = T252.Load(min((((v4.y + 512u) >> 5u) << 2u), 0x7fffffc0u));
    bool v53 = ((v49 >> 31u) != 0u);
    uint v56 = select(v53, (v49 << 4u), 0u);
    uint4 v62 = raw_load4(min(select(v53, HEAP_VIEW_SLOT, v49), NULL_SLOT), min((v56 + 496u), 0x7fffffc0u));
    uint v69 = T252.Load(min((((v4.y + 128u) >> 5u) << 2u), 0x7fffffc0u));
    bool v73 = ((v69 >> 31u) != 0u);
    uint v82 = T253.Load(min((min(v69, 2097151u) << 2u), 0x7fffffc0u));
    uint v85 = select(v73, (v69 << 4u), v82);
    uint v86 = (76u + v85);
    uint v89 = min(select((v86 < v85), 76u, v86), 0x7fffffc0u);
    uint2 v90 = raw_load2(min(select(v73, HEAP_VIEW_SLOT, v69), NULL_SLOT), v89);
    uint v93 = WaveReadLaneFirst(v38.z);
    uint v94 = WaveReadLaneFirst(v38.x);
    uint v95 = WaveReadLaneFirst(v38.y);
    float v98 = (float)((v93 >> 8u) & 255u);
    float v100 = (float)(v93 & 255u);
    float v103 = (float)((v93 >> 16u) & 255u);
    uint v105 = ((v94 >> 13u) & 8191u);
    uint v106 = (v94 & 8191u);
    float v107 = mul_(0.003921569f, v98);
    float v108 = mul_(0.003921569f, v100);
    float v109 = mul_(0.003921569f, v103);
    float v112 = mul_(v107, 2.0f);
    float v113 = add_(v112, -1.0f);
    float v114 = mul_(v108, 2.0f);
    float v115 = add_(v114, -1.0f);
    float v116 = mul_(v109, 2.0f);
    float v117 = add_(v116, -1.0f);
    uint v118 = ((v105 * 0x915f77f5u) + 0x3c6ef35fu);
    float v119 = (float)v106;
    float v120 = mul_(v113, v113);
    float v123 = mul_(v115, v115);
    float v124 = add_(v123, v120);
    uint v125 = (((v118 * 0x915f77f5u) + (v106 * 0x915f77f5u)) + 0x3c6ef35fu);
    float v127 = mul_(v117, v117);
    float v128 = add_(v127, v124);
    uint v129 = ((v125 * 0x915f77f5u) + v118);
    float v131 = rsqrt(v128);
    uint v132 = ((v129 >> 16u) ^ v129);
    uint v136 = ((v132 * 0x915f77f5u) + ((v125 >> 16u) ^ v125));
    float v138 = mul_(v117, v131);
    float v140 = mul_(v115, v131);
    float v141 = mul_(v113, v131);
    uint v142 = WaveReadLaneFirst(asuint(v138));
    float v143 = add_(0.5f, v119);
    uint v144 = ((v136 * 0x915f77f5u) + v132);
    float v149 = select((asfloat(v142) >= 0.0f), 1.0f, -1.0f);
    float v150 = mad(v117, v131, v149);
    float v151 = (float)v105;
    float v152 = mul_(v149, v140);
    bool v153 = (v149 == 0.0f);
    bool v154 = (v140 == 0.0f);
    float v155 = select(v153, 0.0f, v152);
    float v156 = rcp_(v150);
    float v157 = mul_(v141, v156);
    bool v159 = (v156 == 0.0f);
    float v161 = select(or((v141 == 0.0f), v159), 0.0f, v157);
    float v163 = mul_(v156, v140);
    float v165 = select(or(v159, v154), 0.0f, v163);
    float v166 = add_(0.5f, v151);
    float v167 = mul_(asfloat(v90.x), v143);
    float v168 = mul_(v161, v140);
    float v171 = select(or((v161 == 0.0f), v154), 0.0f, v168);
    float v172 = mad(v165, v155, -1.0f);
    float v173 = mul_(asfloat(v90.y), v166);
    float v174 = -v149;
    float v175 = mad(v161, v141, v174);
    float v176 = mul_(v149, v171);
    float v177 = select(v153, 0.0f, v176);
    if (v62.y == 0u)
    {
        v240 = asuint(v161);
    }
    else
    {
        v180 = 0u;
        v181 = 0u;
        [loop] for (;;)
        {
            // 179
            uint v186 = T252.Load(min((((v4.x + 896u) >> 5u) << 2u), 0x7fffffc0u));
            bool v190 = ((v186 >> 31u) != 0u);
            uint v199 = T253.Load(min((min(v186, 2097151u) << 2u), 0x7fffffc0u));
            uint v202 = select(v190, (v186 << 4u), v199);
            uint v203 = (1796u + v202);
            uint2 v207 = raw_load2(min(select(v190, HEAP_VIEW_SLOT, v186), NULL_SLOT), min(select((v203 < v202), 1796u, v203), 0x7fffffc0u));
            uint v213 = (v181 + 1u);
            uint v218 = (((((v207.x * v181) * v207.y) + v6) << 7u) + lane);
            uint v226 = T252.Load(min((((v4.y + 416u) >> 5u) << 2u), 0x7fffffc0u));
            buf_store(min(v226, NULL_SLOT), min(v218, 134217727u), float4(asfloat(0x0000ffffu), asfloat(0x0000ffffu), asfloat(0x0000ffffu), asfloat(0x0000ffffu)));
            buf_store(min(v226, NULL_SLOT), min((32u + v218), 134217727u), float4(asfloat(0x0000ffffu), asfloat(0x0000ffffu), asfloat(0x0000ffffu), asfloat(0x0000ffffu)));
            buf_store(min(v226, NULL_SLOT), min((64u + v218), 134217727u), float4(asfloat(0x0000ffffu), asfloat(0x0000ffffu), asfloat(0x0000ffffu), asfloat(0x0000ffffu)));
            buf_store(min(v226, NULL_SLOT), min((96u + v218), 134217727u), float4(asfloat(0x0000ffffu), asfloat(0x0000ffffu), asfloat(0x0000ffffu), asfloat(0x0000ffffu)));
            uint v236 = (v180 + 1u);
            if (or((v213 >= v62.y), (v236 >= 4096u)))
            {
                v240 = 65535u;
                break;
            }
            v180 = v236;
            v181 = v213;
        }
    }
    // 239
    uint v243 = ((v144 >> 16u) ^ v144);
    uint v245 = (v93 >> 24u);
    uint v246 = (v94 >> 26u);
    if (!(asfloat(v95) >= 0.0f))
    {
        // 14121
        return;
    }
    else
    {
        // 247
        bool v248 = (0u == lane);
        uint v249 = select(v248, 0u, v240);
        if (v248)
        {
            // 250
            lds[(v249 >> 2u)] = v249;
            lds[((v249 + 4u) >> 2u)] = v249;
        }
        // 256
        uint v257 = reversebits(lane);
        uint4 v261 = raw_load4(min(select(v53, HEAP_VIEW_SLOT, v49), NULL_SLOT), min((v56 + 256u), 0x7fffffc0u));
        uint v264 = (v245 & 7u);
        bool v266 = ((v245 & 3u) == 1u);
        bool v267 = (v264 == 2u);
        uint v272 = T252.Load(min((((v4.x + 2080u) >> 5u) << 2u), 0x7fffffc0u));
        float4 v278 = tex_load(min(v272, NULL_SLOT), v106, v105);
        float v281 = (float)lane;
        float v283 = add_(0.5f, v281);
        float v284 = mul_(0.03125f, v283);
        float v285 = (float)(v243 ^ v257);
        float v286 = (float)((v136 >> 16u) ^ (v136 & 65535u));
        uint2 v287 = raw_load2(min(select(v73, HEAP_VIEW_SLOT, v69), NULL_SLOT), v89);
        uint v294 = T252.Load(min((((v4.x + 896u) >> 5u) << 2u), 0x7fffffc0u));
        bool v298 = ((v294 >> 31u) != 0u);
        uint v307 = T253.Load(min((min(v294, 2097151u) << 2u), 0x7fffffc0u));
        uint v310 = select(v298, (v294 << 4u), v307);
        uint v311 = (1796u + v310);
        uint4 v315 = raw_load4(min(select(v298, HEAP_VIEW_SLOT, v294), NULL_SLOT), min(select((v311 < v310), 1796u, v311), 0x7fffffc0u));
        float v322 = mul_(asfloat(0x2f800000u), v285);
        float v323 = mul_(asfloat(0x37800000u), v286);
        float v324 = mad(asfloat(0x37800000u), v286, v284);
        float v325 = trunc(v322);
        float v326 = frac(v324);
        float v328 = select((v326 >= 1.0f), 0.99999994f, v326);
        float v329 = -v325;
        float v330 = mad(asfloat(0x2f800000u), v285, v329);
        float v331 = sqrt(v328);
        float v332 = sub_(1.0f, v328);
        float v333 = (float)v315.x;
        float v334 = round(v330);
        float v335 = sub_(v330, v334);
        float v337 = select((v330 == 0.0f), v330, v335);
        float v338 = mul_(v337, 6.2831855f);
        float v339 = cos(v338);
        float v340 = abs(v337);
        float v342 = select((v340 == 0.25f), 0.0f, v339);
        float v343 = (float)v315.y;
        float v344 = sin(v338);
        float v346 = select((v340 == 0.5f), 0.0f, v344);
        float v347 = mul_(v342, v331);
        float v349 = select((v342 == 0.0f), 0.0f, v347);
        float v351 = sqrt(v332);
        float v352 = mul_(v346, v331);
        float v354 = select((v346 == 0.0f), 0.0f, v352);
        float v356 = mul_(v349, v172);
        bool v357 = (v349 == 0.0f);
        bool v358 = (v172 == 0.0f);
        float v360 = select(or(v357, v358), 0.0f, v356);
        float v361 = mul_(v349, v177);
        bool v362 = (v177 == 0.0f);
        float v364 = select(or(v357, v362), 0.0f, v361);
        float v365 = mul_(v349, v155);
        bool v366 = (v155 == 0.0f);
        float v368 = select(or(v357, v366), 0.0f, v365);
        float v369 = mad(v354, v171, v360);
        float v370 = mad(v354, v175, v364);
        float v371 = mad(v354, v141, v368);
        float v372 = mad(v351, v140, v369);
        float v374 = mad(v351, v141, v370);
        float v376 = mad(asfloat(v142), v351, v371);
        float v377 = mul_(asfloat(v287.x), v278.x);
        float v378 = add_(v377, v167);
        float v379 = mul_(asfloat(v287.y), v278.y);
        float v380 = add_(v379, v173);
        float v381 = mul_(v378, v333);
        float v382 = add_(v381, -0.5f);
        float v383 = mul_(v380, v343);
        float v384 = add_(v383, -0.5f);
        uint v387 = WaveReadLaneFirst(((uint)(int)v382));
        uint v388 = WaveReadLaneFirst(((uint)(int)v384));
        v390 = 0u;
        v391 = 0u;
        v392 = 0.0f;
        v393 = 0.0f;
        v394 = 0.0f;
        v395 = 0.0f;
        v396 = 0u;
        v397 = 0.0f;
        v398 = 0.0f;
        [loop] for (;;)
        {
            // 389
            uint v399 = (v390 + v387);
            v401 = 0u;
            v402 = v391;
            v403 = v392;
            v404 = v393;
            v405 = v394;
            v406 = v395;
            v407 = v396;
            v408 = v397;
            v409 = v398;
            [loop] for (;;)
            {
                // 400
                uint v410 = (v401 + v388);
                if ((int)(v410 | v399) < (int)0u)
                {
                    v725 = v402;
                    v726 = v403;
                    v727 = v404;
                    v728 = v405;
                    v729 = v406;
                    v730 = v407;
                    v731 = v408;
                    v732 = v409;
                }
                else
                {
                    // 413
                    if (or((v315.y <= v410), (v315.x <= v399)))
                    {
                        v725 = v402;
                        v726 = v403;
                        v727 = v404;
                        v728 = v405;
                        v729 = v406;
                        v730 = v407;
                        v731 = v408;
                        v732 = v409;
                    }
                    else
                    {
                        // 417
                        uint v419 = ((v315.x * v410) + v399);
                        uint v420 = (v419 * 12u);
                        uint v425 = T252.Load(min((((v4.y + 160u) >> 5u) << 2u), 0x7fffffc0u));
                        bool v429 = ((v425 >> 31u) != 0u);
                        uint v438 = T253.Load(min((min(v425, 2097151u) << 2u), 0x7fffffc0u));
                        uint v441 = select(v429, (v425 << 4u), v438);
                        uint v442 = (v420 + v441);
                        uint4 v446 = raw_load4(min(select(v429, HEAP_VIEW_SLOT, v425), NULL_SLOT), min(select((v442 < v441), v420, v442), 0x7fffffc0u));
                        if (!(asfloat(v446.y) >= 0.0f))
                        {
                            v725 = v402;
                            v726 = v403;
                            v727 = v404;
                            v728 = v405;
                            v729 = v406;
                            v730 = v407;
                            v731 = v408;
                            v732 = v409;
                        }
                        else
                        {
                            // 453
                            float v456 = (float)((v446.z >> 8u) & 255u);
                            float v458 = (float)(v446.z & 255u);
                            float v461 = (float)((v446.z >> 16u) & 255u);
                            uint v462 = (v446.z >> 24u);
                            float v465 = mul_(0.003921569f, v456);
                            float v466 = mul_(0.003921569f, v458);
                            float v467 = mul_(0.003921569f, v461);
                            float v471 = mul_(v465, 2.0f);
                            float v472 = add_(v471, -1.0f);
                            float v473 = mul_(v466, 2.0f);
                            float v474 = add_(v473, -1.0f);
                            float v475 = mul_(v467, 2.0f);
                            float v476 = add_(v475, -1.0f);
                            float v478 = max(asfloat(0x3727c5acu), asfloat(v95));
                            float v483 = asfloat((0x3727c5acu & v95));
                            float v484 = select((((0x3727c5acu | v95) & 0x7fffffffu) == 0u), v483, v478);
                            float v485 = mul_(v472, v472);
                            float v487 = add_(asfloat(v446.y), asfloat(v261.w));
                            float v488 = mul_(v474, v474);
                            float v489 = add_(v488, v485);
                            float v491 = rcp_(v484);
                            float v493 = sub_(v487, asfloat(v95));
                            float v494 = mul_(v476, v476);
                            float v495 = add_(v494, v489);
                            float v496 = sub_(asfloat(v446.y), asfloat(v95));
                            float v497 = rsqrt(v495);
                            float v498 = abs(v493);
                            float v499 = mul_(v498, v491);
                            float v501 = abs(v496);
                            float v502 = mul_(v501, v491);
                            float v504 = mul_(v476, v497);
                            float v505 = mul_(v474, v497);
                            float v506 = mul_(v472, v497);
                            float v508 = mul_(v505, v372);
                            bool v509 = (v505 == 0.0f);
                            bool v510 = (v372 == 0.0f);
                            float v512 = select(or(v509, v510), 0.0f, v508);
                            float v513 = mad(v506, v374, v512);
                            float v514 = select((0.0f <= v504), 1.0f, -1.0f);
                            float v515 = mad(v476, v497, v514);
                            float v516 = mul_(v514, v505);
                            bool v517 = (v514 == 0.0f);
                            float v518 = select(v517, 0.0f, v516);
                            float v519 = mad(v504, v376, v513);
                            float v520 = rcp_(v515);
                            float v521 = abs(v519);
                            float v522 = sub_(1.0f, v521);
                            float v523 = sqrt(v522);
                            float v524 = mul_(v506, v520);
                            bool v526 = (v520 == 0.0f);
                            float v528 = select(or((v506 == 0.0f), v526), 0.0f, v524);
                            float v529 = mul_(v520, v505);
                            float v531 = select(or(v526, v509), 0.0f, v529);
                            float v532 = mul_(v528, v505);
                            float v535 = select(or((v528 == 0.0f), v509), 0.0f, v532);
                            float v536 = mad(v531, v518, -1.0f);
                            float v537 = -v514;
                            float v538 = mad(v528, v506, v537);
                            float v539 = mul_(v141, v506);
                            float v540 = mul_(v514, v535);
                            float v542 = select(v517, 0.0f, v540);
                            float v543 = mul_(v536, v372);
                            float v546 = select(or((v536 == 0.0f), v510), 0.0f, v543);
                            float v547 = mul_(v535, v372);
                            float v549 = select(or((v535 == 0.0f), v510), 0.0f, v547);
                            float v550 = mul_(v140, v505);
                            float v551 = add_(v550, v539);
                            float v552 = mad(v542, v374, v546);
                            float v553 = mad(v538, v374, v549);
                            float v554 = mul_(asfloat(v142), v504);
                            float v555 = add_(v554, v551);
                            float v557 = mad(v518, v376, v552);
                            float v559 = mad(v506, v376, v553);
                            float v561 = max(0.0f, v555);
                            float v564 = select(((asuint(v555) & 0x7fffffffu) == 0u), 0.0f, v561);
                            float v565 = abs(v557);
                            float v566 = abs(v559);
                            float v567 = max(v565, v566);
                            uint v570 = (asuint(v565) | asuint(v566));
                            bool v572 = ((v570 & 0x7fffffffu) == 0u);
                            float v574 = asfloat((asuint(v565) & asuint(v566)));
                            float v575 = select(v572, v574, v567);
                            float v576 = min(v565, v566);
                            float v578 = select(v572, asfloat(v570), v576);
                            float v582 = add_(asfloat(0x1f800000u), v575);
                            float v583 = rcp_(v582);
                            float v584 = mul_(v578, v583);
                            float v588 = select(or((v578 == 0.0f), (v583 == 0.0f)), 0.0f, v584);
                            float v589 = mad(v588, -0.025139097f, 0.041903883f);
                            float v590 = mad(v589, v588, 0.08817707f);
                            float v591 = mad(v590, v588, -0.24733374f);
                            float v592 = mad(v591, v588, 0.0061572017f);
                            float v593 = mad(v592, v588, 0.63622653f);
                            float v594 = -v593;
                            float v595 = mad(v594, v588, 0.99999595f);
                            float v596 = mad(v593, v588, asfloat(0x36887c4bu));
                            bool v597 = (0.0f > v519);
                            float v598 = select((v565 < v566), v595, v596);
                            float v599 = -v598;
                            float v600 = mad(v523, v599, v523);
                            float v602 = mad(v599, v523, 1.0f);
                            float v604 = mul_(v598, v523);
                            float v608 = select(or((v598 == 0.0f), (v523 == 0.0f)), 0.0f, v604);
                            float v610 = (float)(v446.x & 8191u);
                            float v611 = sub_(1.0f, v600);
                            float v614 = add_(0.5f, v610);
                            float v618 = (float)((v446.x >> 13u) & 8191u);
                            float v621 = -v614;
                            float v622 = mad(asfloat(v287.x), v621, v167);
                            float v624 = add_(0.5f, v618);
                            float v625 = asfloat((select(v597, asuint(v602), asuint(v600)) ^ (0x80000000u & asuint(v557))));
                            float v626 = asfloat((select(v597, asuint(v611), asuint(v608)) ^ (0x80000000u & asuint(v559))));
                            float v627 = sub_(v625, v626);
                            float v628 = add_(v626, v625);
                            float v629 = mul_(v333, v622);
                            float v630 = -v624;
                            float v631 = mad(asfloat(v287.y), v630, v173);
                            float v632 = mad(v627, 4.0f, 4.0f);
                            float v633 = mad(v628, 4.0f, 4.0f);
                            uint v638 = T252.Load(min((((v4.y + 96u) >> 5u) << 2u), 0x7fffffc0u));
                            uint v644 = min(v419, 134217727u);
                            float4 v645 = buf_load(min(v638, NULL_SLOT), v644);
                            uint v652 = T252.Load(min((((v4.y + 64u) >> 5u) << 2u), 0x7fffffc0u));
                            float4 v658 = buf_load(min(v652, NULL_SLOT), v644);
                            float v661 = mul_(v343, v631);
                            uint v662 = (uint)v632;
                            uint v663 = (uint)v633;
                            float v664 = mul_(v661, v661);
                            bool v671 = select(v267, false, !v266);
                            uint v674 = select(select(((v462 & 7u) == 2u), v671, select(((v462 & 3u) == 1u), v671, or(v267, v266))), v402, 0x3f800000u);
                            float v675 = mad(v629, v629, v664);
                            float v678 = min(v502, v499);
                            uint v679 = (asuint(v502) | asuint(v499));
                            float v683 = select(((v679 & 0x7fffffffu) == 0u), asfloat(v679), v678);
                            float v684 = mad(0.25f, v675, 1.0f);
                            uint v689 = T252.Load(min((((v4.y + 224u) >> 5u) << 2u), 0x7fffffc0u));
                            float4 v695 = tex_load(min(v689, NULL_SLOT), (((v419 << 3u) & 2040u) | select((7u < v663), 7u, v663)), (((v419 >> 5u) & 0x07fffff8u) | select((7u < v662), 7u, v662)));
                            float v699 = mul_(v683, 4.0f);
                            float v700 = saturate(v699);
                            float v701 = rcp_(v684);
                            float v702 = sub_(1.0f, v700);
                            float v703 = mul_(v702, v564);
                            float v704 = add_(v406, v702);
                            float v705 = mul_(v701, v702);
                            float v707 = select((v702 == 0.0f), 0.0f, v705);
                            float v708 = select((0.0f < v519), 1.0f, 0.0f);
                            float v709 = mul_(v707, v708);
                            float v711 = select((v708 == 0.0f), 0.0f, v709);
                            float v712 = mad(v707, v708, v408);
                            float v713 = (float)asuint(v645.y);
                            float v714 = (float)asuint(v658.x);
                            float v716 = mul_(v702, v713);
                            float v717 = add_(v716, asfloat(v407));
                            float v719 = mul_(v714, v703);
                            float v720 = add_(v719, v409);
                            float v721 = mad(v711, v695.z, v403);
                            float v722 = mad(v711, v695.y, v404);
                            float v723 = mad(v711, v695.x, v405);
                            v725 = v674;
                            v726 = v721;
                            v727 = v722;
                            v728 = v723;
                            v729 = v704;
                            v730 = asuint(v717);
                            v731 = v712;
                            v732 = v720;
                        }
                    }
                }
                // 724
                uint v733 = (v401 + 1u);
                if (v733 == 2u)
                {
                    break;
                }
                v401 = v733;
                v402 = v725;
                v403 = v726;
                v404 = v727;
                v405 = v728;
                v406 = v729;
                v407 = v730;
                v408 = v731;
                v409 = v732;
            }
            // 735
            uint v736 = (v390 + 1u);
            if (v736 == 2u)
            {
                break;
            }
            v390 = v736;
            v391 = v725;
            v392 = v726;
            v393 = v727;
            v394 = v728;
            v395 = v729;
            v396 = v730;
            v397 = v731;
            v398 = v732;
        }
        // 738
        bool v739 = (0.0f < v731);
        if (v739)
        {
            // 740
            uint v745 = T252.Load(min((((v4.x + 1216u) >> 5u) << 2u), 0x7fffffc0u));
            bool v749 = ((v745 >> 31u) != 0u);
            uint v758 = T253.Load(min((min(v745, 2097151u) << 2u), 0x7fffffc0u));
            uint v763 = raw_load(min(select(v749, HEAP_VIEW_SLOT, v745), NULL_SLOT), min(select(v749, (v745 << 4u), v758), 0x7fffffc0u));
            float v765 = rcp_(v731);
            float v766 = mul_(v728, v765);
            bool v768 = (v765 == 0.0f);
            float v770 = select(or((v728 == 0.0f), v768), 0.0f, v766);
            float v771 = mul_(v727, v765);
            float v774 = select(or((v727 == 0.0f), v768), 0.0f, v771);
            float v775 = mul_(v726, v765);
            float v778 = select(or((v726 == 0.0f), v768), 0.0f, v775);
            float v779 = mul_(asfloat(v763), v770);
            bool v780 = (asfloat(v763) == 0.0f);
            float v781 = select(v780, 0.0f, v779);
            float v782 = mul_(asfloat(v763), v774);
            float v783 = select(v780, 0.0f, v782);
            float v784 = mul_(asfloat(v763), v778);
            float v785 = select(v780, 0.0f, v784);
            v787 = v785;
            v788 = v783;
            v789 = v781;
        }
        else
        {
            v787 = v726;
            v788 = v727;
            v789 = v728;
        }
        // 786
        float v790 = rcp_(v729);
        float v791 = mul_(0.25f, v732);
        float v792 = add_(v791, 0.5f);
        float v795 = mul_(v729, v790);
        uint v796 = WaveReadLaneFirst(((uint)v792));
        float v797 = rcp_(v795);
        float v799 = mul_(asfloat(v730), v797);
        float v800 = mul_(0.003921569f, v799);
        float v803 = mul_(0.7154f, v788);
        float v805 = select((v788 == 0.0f), 0.0f, v803);
        float v806 = select(v739, v805, v788);
        float v807 = mad(0.2125f, v789, v806);
        float v808 = select(v739, v807, v788);
        float v809 = (float)v796;
        float v810 = select(v739, v809, v789);
        float v811 = mad(0.0721f, v787, v808);
        float v812 = select(v739, v811, v788);
        float v813 = mul_(0.125f, v810);
        float v815 = select((v810 == 0.0f), 0.0f, v813);
        float v816 = saturate(v815);
        float v817 = select(v739, v816, 0.0f);
        float v818 = mul_(v812, v351);
        float v822 = select(or((v812 == 0.0f), (v351 == 0.0f)), 0.0f, v818);
        float v823 = select(v739, v822, v351);
        if (0.0f < v823)
        {
            // 826
            float v827 = abs(v349);
            float v828 = abs(v354);
            float v829 = max(v827, v828);
            uint v832 = (asuint(v827) | asuint(v828));
            bool v834 = ((v832 & 0x7fffffffu) == 0u);
            float v836 = asfloat((asuint(v827) & asuint(v828)));
            float v837 = select(v834, v836, v829);
            float v838 = min(v827, v828);
            float v840 = select(v834, asfloat(v832), v838);
            float v841 = sub_(1.0f, v351);
            float v843 = add_(asfloat(0x1f800000u), v837);
            float v846 = sqrt(v841);
            float v847 = rcp_(v843);
            float v848 = mul_(v840, v847);
            float v852 = select(or((v840 == 0.0f), (v847 == 0.0f)), 0.0f, v848);
            float v853 = mad(v852, -0.025139097f, 0.041903883f);
            float v854 = mad(v853, v852, 0.08817707f);
            float v855 = mad(v854, v852, -0.24733374f);
            float v856 = mad(v855, v852, 0.0061572017f);
            float v857 = mad(v856, v852, 0.63622653f);
            float v858 = mad(v857, v852, asfloat(0x36887c4bu));
            float v859 = -v857;
            float v860 = mad(v859, v852, 0.99999595f);
            float v861 = select((v827 < v828), v860, v858);
            float v862 = mul_(v861, v846);
            float v866 = select(or((v861 == 0.0f), (v846 == 0.0f)), 0.0f, v862);
            float v868 = -v861;
            float v869 = mad(v868, v846, v846);
            uint v872 = (asuint(v869) ^ (0x80000000u & asuint(v349)));
            uint v874; InterlockedAdd(lds[1u], 1u, v874);
            float v876 = asfloat((asuint(v866) ^ (0x80000000u & asuint(v354))));
            float v877 = sub_(asfloat(v872), v876);
            float v878 = add_(v876, asfloat(v872));
            float v880 = mad(v877, 0.5f, 0.5f);
            uint v884 = (asuint(v880) & 0x7fffffffu);
            uint v885 = (v884 - 0x38000000u);
            uint v890 = (((v885 + 4095u) + ((v885 >> 13u) & 1u)) >> 13u);
            uint v895 = (v884 >> 23u);
            uint v896 = (126u - v895);
            uint v898 = select((v896 > 31u), 31u, v896);
            uint v902 = select((v895 == 0u), 0u, ((v884 & 0x007fffffu) | 0x00800000u));
            uint v903 = (v902 >> v898);
            uint v904 = (v898 - 1u);
            uint v914 = (((v902 >> v904) & 1u) & (select(((v902 & ((1u << v904) - 1u)) != 0u), 1u, 0u) | (v903 & 1u)));
            uint v917 = select((v884 < 0x38800000u), (v903 + v914), select((v884 == 0x7f800000u), 31744u, select((v890 >= 31744u), 31744u, v890)));
            uint v923 = (select((v884 > 0x7f800000u), (((v884 >> 13u) & 1023u) | 32256u), v917) | ((asuint(v880) >> 16u) & 32768u));
            float v926 = mad(v878, 0.5f, 0.5f);
            uint v930 = (asuint(v926) & 0x7fffffffu);
            uint v931 = (v930 - 0x38000000u);
            uint v936 = (((v931 + 4095u) + ((v931 >> 13u) & 1u)) >> 13u);
            uint v941 = (v930 >> 23u);
            uint v942 = (126u - v941);
            uint v944 = select((v942 > 31u), 31u, v942);
            uint v948 = select((v941 == 0u), 0u, ((v930 & 0x007fffffu) | 0x00800000u));
            uint v949 = (v948 >> v944);
            uint v950 = (v944 - 1u);
            uint v960 = (((v948 >> v950) & 1u) & (select(((v948 & ((1u << v950) - 1u)) != 0u), 1u, 0u) | (v949 & 1u)));
            uint v963 = select((v930 < 0x38800000u), (v949 + v960), select((v930 == 0x7f800000u), 31744u, select((v936 >= 31744u), 31744u, v936)));
            uint v969 = (select((v930 > 0x7f800000u), (((v930 >> 13u) & 1023u) | 32256u), v963) | ((asuint(v926) >> 16u) & 32768u));
            uint v975 = ((((v872 & 0xffff0000u) | v923) << 16u) | ((((asuint(v878) & 0xffff0000u) | v969) << 16u) >> 16u));
            uint v976 = (v874 << 3u);
            lds[((v976 + 8u) >> 2u)] = asuint(v823);
            lds[((v976 + 12u) >> 2u)] = v975;
            v984 = v975;
            v985 = v976;
        }
        else
        {
            v984 = asuint(v354);
            v985 = asuint(v349);
        }
        // 983
        bool v986 = (0.0f < v817);
        float v987 = mul_(255.0f, v817);
        float v989 = select(v986, v987, asfloat(v984));
        if (v986)
        {
            // 996
            uint v997; InterlockedAdd(lds[(select(v986, 0u, v985) >> 2u)], select(v986, ((uint)v989), asuint(v989)), v997);
        }
        // 998
        uint v1000 = lds[0u];
        uint v1002 = lds[1u];
        float v1003 = (float)v1000;
        float v1004 = mul_(0.00012254903f, v1003);
        if (v248)
        {
            // 1005
            uint v1008 = lds[2u];
            float v1010 = mul_(asfloat(v1008), asfloat(v1008));
            if (2u > v1002)
            {
                v1035 = v1008;
                v1036 = v1010;
            }
            else
            {
                v1012 = 0u;
                v1013 = 1u;
                v1014 = v1008;
                v1015 = v1010;
                v1016 = 0.0f;
                [loop] for (;;)
                {
                    // 1011
                    uint v1018 = (v1013 + 1u);
                    uint v1023 = lds[(((v1013 << 3u) + 8u) >> 2u)];
                    float v1025 = add_(asfloat(v1023), v1016);
                    float v1027 = mad(asfloat(v1023), asfloat(v1023), v1015);
                    float v1029 = add_(asfloat(v1023), asfloat(v1014));
                    lds[(((v1013 << 3u) + 8u) >> 2u)] = asuint(v1025);
                    uint v1031 = (v1012 + 1u);
                    if (or((v1018 == v1002), (v1031 >= 4096u)))
                    {
                        v1035 = asuint(v1029);
                        v1036 = v1027;
                        break;
                    }
                    v1012 = v1031;
                    v1013 = v1018;
                    v1014 = asuint(v1029);
                    v1015 = v1027;
                    v1016 = v1025;
                }
            }
            // 1034
            float v1037 = (float)v1002;
            float v1038 = rcp_(v1037);
            float v1040 = mul_(asfloat(v1035), v1038);
            bool v1042 = (v1038 == 0.0f);
            float v1044 = select(or((asfloat(v1035) == 0.0f), v1042), 0.0f, v1040);
            float v1045 = mul_(v1036, v1038);
            float v1048 = select(or((v1036 == 0.0f), v1042), 0.0f, v1045);
            float v1049 = -v1044;
            float v1050 = mad(v1049, v1044, v1048);
            float v1051 = abs(v1050);
            float v1052 = sqrt(v1051);
            lds[66u] = asuint(v1052);
        }
        // 1055
        float v1057 = sub_(1.0f, v1004);
        float v1059 = max(0.0f, v1057);
        float v1062 = select(((asuint(v1057) & 0x7fffffffu) == 0u), 0.0f, v1059);
        if (0.0f >= v1004)
        {
            v1127 = asuint(v1062);
        }
        else
        {
            // 1064
            uint v1069 = T252.Load(min((((v4.x + 2560u) >> 5u) << 2u), 0x7fffffc0u));
            float4 v1075 = tex_load(min(v1069, NULL_SLOT), 0u, 0u);
            uint v1078 = lds[66u];
            uint v1083 = T252.Load(min((((v4.x + 1216u) >> 5u) << 2u), 0x7fffffc0u));
            bool v1087 = ((v1083 >> 31u) != 0u);
            uint v1096 = T253.Load(min((min(v1083, 2097151u) << 2u), 0x7fffffc0u));
            uint v1101 = raw_load(min(select(v1087, HEAP_VIEW_SLOT, v1083), NULL_SLOT), min(select(v1087, (v1083 << 4u), v1096), 0x7fffffc0u));
            uint4 v1105 = raw_load4(min(select(v53, HEAP_VIEW_SLOT, v49), NULL_SLOT), min((v56 + 448u), 0x7fffffc0u));
            float v1108 = mul_(-1.442695f, asfloat(v1078));
            float v1110 = select((asfloat(v1078) == 0.0f), 0.0f, v1108);
            float v1111 = mul_(asfloat(v1101), v1110);
            float v1113 = select((asfloat(v1101) == 0.0f), 0.0f, v1111);
            float v1114 = mul_(v1113, v1075.x);
            float v1116 = select((v1075.x == 0.0f), 0.0f, v1114);
            float v1117 = mul_(asfloat(v1105.y), v1116);
            float v1119 = select((asfloat(v1105.y) == 0.0f), 0.0f, v1117);
            float v1120 = exp2(v1119);
            float v1121 = sub_(1.0f, v1120);
            float v1122 = mul_(v1121, v1062);
            float v1124 = select((v1062 == 0.0f), 0.0f, v1122);
            v1127 = asuint(v1124);
        }
        // 1126
        uint v1128 = (68u + v85);
        uint4 v1132 = raw_load4(min(select(v73, HEAP_VIEW_SLOT, v69), NULL_SLOT), min(select((v1128 < v85), 68u, v1128), 0x7fffffc0u));
        float v1137 = mad(v173, 2.0f, -1.0f);
        float v1138 = mad(v167, 2.0f, -1.0f);
        float v1139 = (float)v315.z;
        uint4 v1143 = raw_load4(min(select(v53, HEAP_VIEW_SLOT, v49), NULL_SLOT), min((v56 + 432u), 0x7fffffc0u));
        float v1147 = abs(v1137);
        float v1148 = add_(-0.85f, v1147);
        float v1149 = rcp_(asfloat(v1132.y));
        float v1150 = mul_(asfloat(v1132.y), v1148);
        float v1151 = (float)v1143.z;
        float v1152 = mad(-0.15f, asfloat(v1132.y), asfloat(v1132.x));
        float v1154 = mul_(6.6666665f, v1149);
        bool v1155 = (v1149 == 0.0f);
        float v1156 = select(v1155, 0.0f, v1154);
        float v1158 = mul_(6.666668f, v1149);
        float v1159 = select(v1155, 0.0f, v1158);
        float v1161 = abs(v1138);
        float v1162 = -v1152;
        float v1163 = mad(asfloat(v1132.x), v1161, v1162);
        float v1164 = mul_(0.010416667f, v1151);
        uint v1168 = ((asuint(v1156) >> 23u) & 255u);
        bool v1172 = (v1168 == 255u);
        bool v1173 = ((asuint(v1156) & 0x007fffffu) == 0u);
        uint v1178 = select(v1172, 9u, select((v1168 == 0u), select(v1173, 6u, 7u), 8u));
        uint v1185 = select(and(!v1173, v1172), select(((asuint(v1156) & 0x00400000u) != 0u), 1u, 0u), select(((asuint(v1156) >> 31u) != 0u), (11u - v1178), v1178));
        uint v1192 = ((asuint(v1159) >> 23u) & 255u);
        bool v1196 = (v1192 == 255u);
        bool v1197 = ((asuint(v1159) & 0x007fffffu) == 0u);
        uint v1202 = select(v1196, 9u, select((v1192 == 0u), select(v1197, 6u, 7u), 8u));
        uint v1209 = select(and(!v1197, v1196), select(((asuint(v1159) & 0x00400000u) != 0u), 1u, 0u), select(((asuint(v1159) >> 31u) != 0u), (11u - v1202), v1202));
        float v1213 = asfloat(select((((516u >> v1185) & 1u) != 0u), (0x7fffffffu & asuint(v1156)), asuint(v1156)));
        float v1214 = mul_(v1213, v1163);
        float v1216 = select((v1163 == 0.0f), 0.0f, v1214);
        float v1217 = saturate(v1216);
        float v1219 = mul_(0.5f, v1217);
        float v1221 = asfloat(select((((516u >> v1209) & 1u) != 0u), (0x7fffffffu & asuint(v1159)), asuint(v1159)));
        float v1222 = mul_(v1221, v1150);
        float v1224 = select((v1150 == 0.0f), 0.0f, v1222);
        float v1225 = saturate(v1224);
        float v1226 = mul_(0.5f, v1225);
        float v1228 = max(v1219, v1226);
        float v1233 = asfloat((asuint(v1219) & asuint(v1226)));
        float v1234 = select((((asuint(v1219) | asuint(v1226)) & 0x7fffffffu) == 0u), v1233, v1228);
        float v1236 = rcp_(v1139);
        float v1239 = max(asfloat(v1127), v1164);
        float v1244 = asfloat((v1127 & asuint(v1164)));
        float v1245 = select((((v1127 | asuint(v1164)) & 0x7fffffffu) == 0u), v1244, v1239);
        float v1246 = max(v1245, v1234);
        float v1252 = asfloat((asuint(v1245) & asuint(v1234)));
        float v1253 = select((((asuint(v1245) | asuint(v1234)) & 0x7fffffffu) == 0u), v1252, v1246);
        float v1254 = mul_(asfloat(0x4f7ffffeu), v1236);
        float v1256 = select((v1236 == 0.0f), 0.0f, v1254);
        uint v1258 = WaveReadLaneFirst(((uint)v1256));
        float v1260 = add_(-4.0f, v809);
        uint64_t v1267 = (uint64_t)v106;
        uint64_t v1268 = (uint64_t)(v1258 + ((uint)((((uint64_t)v1258) * ((uint64_t)((0u - v315.z) * v1258))) >> 32u)));
        uint v1271 = (uint)((v1267 * v1268) >> 32u);
        uint v1274 = (v106 - (v1271 * v315.z));
        bool v1275 = (v315.z <= v1274);
        uint v1276 = select(v1275, (v1271 + 1u), v1271);
        uint v1281 = select((v315.z <= select(v1275, (v1274 - v315.z), v1274)), (v1276 + 1u), v1276);
        uint64_t v1282 = (uint64_t)v105;
        uint v1285 = (uint)((v1282 * v1268) >> 32u);
        uint v1288 = (v105 - (v1285 * v315.z));
        bool v1289 = (v315.z <= v1288);
        uint v1290 = select(v1289, (v1285 + 1u), v1285);
        uint v1295 = select((v315.z <= select(v1289, (v1288 - v315.z), v1288)), (v1290 + 1u), v1290);
        float v1299 = mul_(v1260, -0.5f);
        float v1300 = saturate(v1299);
        float v1301 = asfloat(select((0.0f < v729), asuint(v800), v730));
        float v1302 = add_(-0.5f, v1301);
        float v1303 = mul_(0.5f, v1300);
        float v1305 = add_(v1302, v1302);
        float v1306 = saturate(v1305);
        float v1308 = max(v1306, v1303);
        float v1313 = asfloat((asuint(v1306) & asuint(v1303)));
        float v1314 = select((((asuint(v1306) | asuint(v1303)) & 0x7fffffffu) == 0u), v1313, v1308);
        float v1317 = sub_(1.0f, asfloat(v725));
        float v1319 = max(v1314, v1317);
        float v1324 = asfloat((asuint(v1314) & asuint(v1317)));
        float v1325 = select((((asuint(v1314) | asuint(v1317)) & 0x7fffffffu) == 0u), v1324, v1319);
        float v1326 = select((v796 > 1u), v1325, v1314);
        if ((v246 & 2u) != 0u)
        {
            v1386 = 0u;
        }
        else
        {
            // 1328
            uint v1336 = T252.Load(min((((v4.y + 192u) >> 5u) << 2u), 0x7fffffc0u));
            float4 v1342 = tex_load(min(v1336, NULL_SLOT), v1281, v1295);
            uint v1349 = T252.Load(min((((v4.y + 256u) >> 5u) << 2u), 0x7fffffc0u));
            float4 v1355 = tex_load(min(v1349, NULL_SLOT), v1281, v1295);
            float v1357 = max(0.0001f, v1342.x);
            float v1362 = asfloat((0x38d1b717u & asuint(v1342.x)));
            float v1363 = select((((0x38d1b717u | asuint(v1342.x)) & 0x7fffffffu) == 0u), v1362, v1357);
            float v1364 = sub_(v1342.x, v1355.x);
            float v1365 = rcp_(v1363);
            float v1366 = mul_(v1364, v1365);
            float v1367 = saturate(v1366);
            float v1368 = mul_(6.6666665f, v1367);
            float v1369 = saturate(v1368);
            float v1370 = mul_(0.5f, v1369);
            float v1372 = (float)v62.y;
            float v1373 = select(or(((v245 & 23u) == 3u), (v264 == 3u)), v1370, v1369);
            float v1374 = max(v1373, v1326);
            float v1381 = asfloat((asuint(v1373) & asuint(v1326)));
            float v1382 = select((((asuint(v1373) | asuint(v1326)) & 0x7fffffffu) == 0u), v1381, v1374);
            float v1383 = mul_(v1382, v1372);
            uint v1384 = (uint)(int)v1383;
            v1386 = v1384;
        }
        // 1385
        float v1387 = abs(v372);
        float v1388 = abs(v374);
        float v1389 = max(v1387, v1388);
        uint v1392 = (asuint(v1387) | asuint(v1388));
        bool v1394 = ((v1392 & 0x7fffffffu) == 0u);
        float v1396 = asfloat((asuint(v1387) & asuint(v1388)));
        float v1397 = select(v1394, v1396, v1389);
        float v1398 = min(v1387, v1388);
        float v1400 = select(v1394, asfloat(v1392), v1398);
        float v1402 = add_(asfloat(v1143.w), v1253);
        float v1403 = saturate(v1402);
        float v1406 = add_(asfloat(0x1f800000u), v1397);
        float v1410 = (float)(((8u & ((v246 << 3u) ^ 0xffffffffu)) + 88u) & 255u);
        float v1411 = rcp_(v1406);
        uint4 v1414 = raw_load4(min(select(v53, HEAP_VIEW_SLOT, v49), NULL_SLOT), min((v56 + 64u), 0x7fffffc0u));
        float v1421 = mul_(v1403, v1410);
        uint v1422 = (v6 << 7u);
        float v1424 = mul_(v1400, v1411);
        float v1428 = select(or((v1400 == 0.0f), (v1411 == 0.0f)), 0.0f, v1424);
        uint v1429 = WaveReadLaneFirst(((uint)v1421));
        float v1430 = abs(v376);
        float v1431 = sub_(1.0f, v1430);
        float v1432 = mad(-0.025139097f, v1428, 0.041903883f);
        float v1433 = sqrt(v1431);
        float v1434 = mad(v1432, v1428, 0.08817707f);
        float v1435 = mad(v1434, v1428, -0.24733374f);
        float v1436 = mad(v1435, v1428, 0.0061572017f);
        float v1437 = mad(v1436, v1428, 0.63622653f);
        float v1438 = mad(v1437, v1428, asfloat(0x36887c4bu));
        float v1439 = -v1437;
        float v1440 = mad(v1439, v1428, 0.99999595f);
        bool v1441 = (0.0f > v376);
        float v1442 = select((v1387 < v1388), v1440, v1438);
        float v1443 = -v1442;
        float v1444 = mad(v1433, v1443, v1433);
        float v1446 = mad(v1443, v1433, 1.0f);
        float v1448 = mul_(v1442, v1433);
        float v1452 = select(or((v1442 == 0.0f), (v1433 == 0.0f)), 0.0f, v1448);
        float v1454 = sub_(1.0f, v1444);
        float v1462 = asfloat((select(v1441, asuint(v1454), asuint(v1452)) ^ (0x80000000u & asuint(v374))));
        float v1463 = mad(v1462, 0.5f, 0.5f);
        float v1464 = asfloat((select(v1441, asuint(v1446), asuint(v1444)) ^ (0x80000000u & asuint(v372))));
        float v1465 = mad(v1464, 0.5f, 0.5f);
        bool v1466 = (0.5f < v1463);
        bool v1467 = (0.5f < v1465);
        float v1474 = abs(v1464);
        float v1475 = add_(v1474, -0.5f);
        float v1476 = abs(v1462);
        float v1477 = add_(v1476, -0.5f);
        float v1478 = mul_(v1477, 0.5f);
        float v1479 = mad(4095.5f, v1462, 4095.5f);
        float v1480 = mad(4095.5f, v1464, 4095.5f);
        uint v1483 = select(and((0.5f > v1463), v1467), 3u, select(and((0.5f > v1465), v1466), 2u, select(and(v1467, v1466), 1u, 0u)));
        float v1484 = mad(0.5f, v1475, v1478);
        bool v1487 = (31u < lane);
        uint v1494 = (((((uint)v1479) << 13u) | ((uint)v1480)) | (select((0.0f < v1484), (4u | v1483), v1483) << 26u));
        uint v1502 = T252.Load(min((((v4.y + 384u) >> 5u) << 2u), 0x7fffffc0u));
        float v1508 = asfloat(select(v1487, (0x80000000u | v1494), v1494));
        buf_store(min(v1502, NULL_SLOT), min((v1422 + lane), 134217727u), float4(v1508, v1508, v1508, v1508));
        if (v62.y < 2u)
        {
            // 13389
            v90021 = v1386;
            v90022 = asuint(v372);
            v90023 = asuint(v374);
            v90024 = v376;
        }
        else
        {
            // 1510
            uint v1512 = (32u + lane);
            uint4 v1515 = raw_load4(min(select(v53, HEAP_VIEW_SLOT, v49), NULL_SLOT), min((v56 + 32u), 0x7fffffc0u));
            uint4 v1520 = raw_load4(min(select(v53, HEAP_VIEW_SLOT, v49), NULL_SLOT), min((v56 + 96u), 0x7fffffc0u));
            uint v1526 = T252.Load(min((((v4.y + 480u) >> 5u) << 2u), 0x7fffffc0u));
            bool v1530 = ((v1526 >> 31u) != 0u);
            uint4 v1539 = raw_load4(min(select(v1530, HEAP_VIEW_SLOT, v1526), NULL_SLOT), min((select(v1530, (v1526 << 4u), 0u) + 192u), 0x7fffffc0u));
            uint v1545 = T252.Load(min((((v4.x + 3936u) >> 5u) << 2u), 0x7fffffc0u));
            bool v1549 = ((v1545 >> 31u) != 0u);
            uint v1552 = select(v1549, (v1545 << 4u), 0u);
            uint4 v1558 = raw_load4(min(select(v1549, HEAP_VIEW_SLOT, v1545), NULL_SLOT), min((v1552 + 1856u), 0x7fffffc0u));
            uint4 v1563 = raw_load4(min(select(v1549, HEAP_VIEW_SLOT, v1545), NULL_SLOT), min((v1552 + 2512u), 0x7fffffc0u));
            uint4 v1570 = raw_load4(min(select(v1549, HEAP_VIEW_SLOT, v1545), NULL_SLOT), min((v1552 + 2352u), 0x7fffffc0u));
            uint v1580 = T252.Load(min((((v4.x + 3904u) >> 5u) << 2u), 0x7fffffc0u));
            bool v1584 = ((v1580 >> 31u) != 0u);
            uint4 v1593 = raw_load4(min(select(v1584, HEAP_VIEW_SLOT, v1580), NULL_SLOT), min((select(v1584, (v1580 << 4u), 0u) + 48u), 0x7fffffc0u));
            uint4 v1598 = raw_load4(min(select(v1549, HEAP_VIEW_SLOT, v1545), NULL_SLOT), min((v1552 + 2832u), 0x7fffffc0u));
            bool v1600 = (v1563.z == 0u);
            bool v1603 = or((asfloat(v1570.x) < -1.0f), (asfloat(v1570.x) > -1.0f));
            bool v1604 = (v1563.w == 0u);
            uint v1608 = ((v1515.z * 0x915f77f5u) + 0x3c6ef35fu);
            bool v1611 = or((asfloat(v1598.y) < -1.0f), (asfloat(v1598.y) > -1.0f));
            v1613 = 0u;
            v1614 = 1u;
            v1615 = v1386;
            v1616 = asuint(v372);
            v1617 = asuint(v374);
            v1618 = v376;
            [loop] for (;;)
            {
                // 1612
                uint v1621 = (((v1414.y * v1414.x) * v1614) + v6);
                if (v1614 >= v1615)
                {
                    v13365 = v1615;
                    v13366 = v1616;
                    v13367 = v1617;
                    v13368 = v1618;
                }
                else
                {
                    // 1622
                    float v1623 = add_(asfloat(v1132.y), -1.0f);
                    uint v1625 = (v315.z * v1281);
                    float v1626 = add_(asfloat(v1132.x), -1.0f);
                    float v1628 = (float)(v315.z * (v1281 + 1u));
                    float v1630 = (float)(v315.z * (v1295 + 1u));
                    float v1632 = (float)v1625;
                    uint v1633 = (v315.z * v1295);
                    float v1634 = min(v1628, v1626);
                    uint v1635 = (asuint(v1628) | asuint(v1626));
                    float v1639 = select(((v1635 & 0x7fffffffu) == 0u), asfloat(v1635), v1634);
                    float v1640 = min(v1630, v1623);
                    uint v1641 = (asuint(v1630) | asuint(v1623));
                    float v1645 = select(((v1641 & 0x7fffffffu) == 0u), asfloat(v1641), v1640);
                    float v1646 = (float)v1633;
                    float v1647 = sub_(v1639, v1632);
                    float v1648 = sub_(v1645, v1646);
                    float v1649 = mul_(0.5f, v1647);
                    float v1650 = mul_(0.5f, v1648);
                    uint v1652 = WaveReadLaneFirst(((uint)v1649));
                    uint v1655 = WaveReadLaneFirst(((uint)v1650));
                    float v1656 = (float)(v1652 + v1625);
                    float v1658 = (float)v1652;
                    uint v1661 = WaveReadLaneFirst(asuint(v1656));
                    float v1663 = (float)(v1655 + v1633);
                    uint v1665 = ((v1295 * 0x915f77f5u) + 0x3c6ef35fu);
                    uint v1670 = ((v1614 * 0x915f77f5u) + 0x3c6ef35fu);
                    uint v1671 = (((v1665 * v1608) + (v1281 * 0x915f77f5u)) + 0x3c6ef35fu);
                    uint v1672 = WaveReadLaneFirst(asuint(v1663));
                    uint v1674 = WaveReadLaneFirst(asuint(v1658));
                    uint v1675 = ((v1671 * v1670) + v1665);
                    float v1676 = (float)v1655;
                    uint v1683 = ((v1675 * ((v1671 * v1675) + v1670)) + v1608);
                    uint v1686 = ((v1671 >> 16u) ^ v1671);
                    uint v1688 = WaveReadLaneFirst(asuint(v1676));
                    float v1693 = (float)((((((v1675 >> 16u) ^ v1675) * ((v1683 >> 16u) ^ v1683)) + v1686) & 63u) & 255u);
                    float v1694 = mul_(0.7548776f, v1693);
                    float v1695 = add_(v1694, 0.5f);
                    float v1696 = mul_(0.56984025f, v1693);
                    float v1697 = add_(v1696, 0.5f);
                    float v1698 = frac(v1695);
                    float v1700 = select((v1698 >= 1.0f), 0.99999994f, v1698);
                    float v1701 = frac(v1697);
                    float v1703 = select((v1701 >= 1.0f), 0.99999994f, v1701);
                    float v1704 = mul_(v1700, 2.0f);
                    float v1705 = add_(v1704, -1.0f);
                    float v1706 = mul_(v1703, 2.0f);
                    float v1707 = add_(v1706, -1.0f);
                    float v1708 = mul_(asfloat(v1520.x), v1705);
                    float v1709 = mul_(asfloat(v1520.x), v1707);
                    uint v1710 = (8u + v85);
                    uint v1713 = min(select((v1710 < v85), 8u, v1710), 0x7fffffc0u);
                    uint4 v1714 = raw_load4(min(select(v73, HEAP_VIEW_SLOT, v69), NULL_SLOT), v1713);
                    uint v1717 = (24u + v85);
                    uint v1720 = min(select((v1717 < v85), 24u, v1717), 0x7fffffc0u);
                    uint4 v1721 = raw_load4(min(select(v73, HEAP_VIEW_SLOT, v69), NULL_SLOT), v1720);
                    uint v1726 = (40u + v85);
                    uint4 v1730 = raw_load4(min(select(v73, HEAP_VIEW_SLOT, v69), NULL_SLOT), min(select((v1726 < v85), 40u, v1726), 0x7fffffc0u));
                    float v1736 = mul_(asfloat(v1674), v1708);
                    float v1737 = add_(v1736, asfloat(v1661));
                    float v1741 = mul_(asfloat(v1688), v1709);
                    float v1742 = add_(v1741, asfloat(v1672));
                    float v1744 = min(v1737, v1626);
                    uint v1745 = (asuint(v1737) | asuint(v1626));
                    float v1749 = select(((v1745 & 0x7fffffffu) == 0u), asfloat(v1745), v1744);
                    float v1750 = min(v1742, v1623);
                    uint v1751 = (asuint(v1742) | asuint(v1623));
                    float v1755 = select(((v1751 & 0x7fffffffu) == 0u), asfloat(v1751), v1750);
                    uint v1758 = WaveReadLaneFirst(((uint)v1749));
                    uint v1759 = WaveReadLaneFirst(((uint)v1755));
                    float v1760 = (float)v1758;
                    float v1761 = (float)v1759;
                    uint v1762 = (v1759 >> 4u);
                    float v1763 = add_(v1760, 0.5f);
                    float v1764 = mul_(v1763, 2.0f);
                    float v1765 = add_(v1761, 0.5f);
                    float v1766 = mul_(v1765, 2.0f);
                    float v1767 = mad(v1764, asfloat(v1132.z), -1.0f);
                    float v1768 = -v1766;
                    float v1769 = mad(v1768, asfloat(v1132.w), 1.0f);
                    float v1770 = mad(asfloat(v1714.w), v1769, asfloat(v1721.x));
                    float v1771 = mad(asfloat(v1721.z), v1769, asfloat(v1721.w));
                    float v1772 = mad(asfloat(v1730.y), v1769, asfloat(v1730.z));
                    float v1773 = mad(asfloat(v1714.z), v1767, v1770);
                    float v1774 = mad(asfloat(v1721.y), v1767, v1771);
                    float v1775 = mad(asfloat(v1730.x), v1767, v1772);
                    uint v1780 = T252.Load(min((((v4.x + 2752u) >> 5u) << 2u), 0x7fffffc0u));
                    float4 v1786 = tex_load(min(v1780, NULL_SLOT), v1758, v1759);
                    uint v1792 = T252.Load(min((((v4.x + 992u) >> 5u) << 2u), 0x7fffffc0u));
                    bool v1796 = ((v1792 >> 31u) != 0u);
                    uint v1805 = T253.Load(min((min(v1792, 2097151u) << 2u), 0x7fffffc0u));
                    uint v1808 = select(v1796, (v1792 << 4u), v1805);
                    uint v1809 = (900u + v1808);
                    uint2 v1813 = raw_load2(min(select(v1796, HEAP_VIEW_SLOT, v1792), NULL_SLOT), min(select((v1809 < v1808), 900u, v1809), 0x7fffffc0u));
                    uint v1818 = (v1813.y + 0xffffffffu);
                    uint v1819 = (v1813.x + 0xffffffffu);
                    uint v1828 = T252.Load(min((((v4.x + 1952u) >> 5u) << 2u), 0x7fffffc0u));
                    uint4 v1834 = tex_load_u(min(v1828, NULL_SLOT), select((v1819 < v1758), v1819, v1758), select((v1818 < v1762), v1818, v1762));
                    uint v1839 = WaveReadLaneFirst(v1834.x);
                    uint v1846 = T252.Load(min((((v4.x + 1856u) >> 5u) << 2u), 0x7fffffc0u));
                    uint4 v1852 = tex_load_u(min(v1846, NULL_SLOT), v1758, v1759);
                    uint v1858 = T252.Load(min((((v4.x + 2240u) >> 5u) << 2u), 0x7fffffc0u));
                    float4 v1864 = tex_load(min(v1858, NULL_SLOT), v1758, v1759);
                    uint v1866 = WaveReadLaneFirst(v1852.y);
                    uint v1871 = T252.Load(min((((v4.x + 3456u) >> 5u) << 2u), 0x7fffffc0u));
                    float4 v1877 = tex_load(min(v1871, NULL_SLOT), v1758, v1759);
                    float v1881 = mul_(255.0f, v1864.w);
                    uint v1886 = T252.Load(min((((v4.x + 2496u) >> 5u) << 2u), 0x7fffffc0u));
                    float4 v1892 = tex_load(min(v1886, NULL_SLOT), v1758, v1759);
                    uint v1902 = T252.Load(min((((v4.x + 3040u) >> 5u) << 2u), 0x7fffffc0u));
                    float4 v1908 = tex_load(min(v1902, NULL_SLOT), v1758, v1759);
                    uint v1917 = T252.Load(min((((v4.x + 3616u) >> 5u) << 2u), 0x7fffffc0u));
                    float4 v1923 = tex_load(min(v1917, NULL_SLOT), v1758, v1759);
                    uint v1929 = WaveReadLaneFirst(((uint)v1881));
                    uint v1930 = (v1929 & 31u);
                    float v1931 = mul_(255.0f, v1877.y);
                    float v1932 = mul_(255.0f, v1877.z);
                    float v1933 = mul_(255.0f, v1877.w);
                    uint v1935 = WaveReadLaneFirst(((uint)v1931));
                    uint v1937 = WaveReadLaneFirst(((uint)v1932));
                    uint v1940 = ((v1937 << 8u) | v1935);
                    uint v1941 = WaveReadLaneFirst(((uint)v1933));
                    float v1947 = (float)(v1940 & 4095u);
                    float v1948 = (float)(((v1940 | (v1941 << 16u)) >> 12u) & 4095u);
                    float v1949 = mul_(0.00024420026f, v1947);
                    float v1950 = mul_(0.00024420026f, v1948);
                    float v1951 = mul_(v1949, 2.0f);
                    float v1952 = add_(v1951, -1.0f);
                    float v1953 = mul_(v1950, 2.0f);
                    float v1954 = add_(v1953, -1.0f);
                    float v1955 = abs(v1952);
                    float v1956 = sub_(1.0f, v1955);
                    float v1958 = abs(v1954);
                    float v1959 = sub_(v1956, v1958);
                    float v1960 = -v1959;
                    float v1961 = max(v1960, v1960);
                    float v1965 = select(((asuint(v1960) & 0x7fffffffu) == 0u), v1960, v1961);
                    float v1966 = saturate(v1965);
                    float v1967 = -v1966;
                    float v1968 = select((0.0f <= v1952), v1967, v1966);
                    float v1970 = add_(v1952, v1968);
                    float v1971 = select((0.0f <= v1954), v1967, v1966);
                    float v1972 = add_(v1954, v1971);
                    float v1973 = mul_(v1972, v1972);
                    float v1974 = mul_(v1970, v1970);
                    float v1975 = add_(v1974, v1973);
                    float v1976 = mul_(v1959, v1959);
                    float v1977 = add_(v1976, v1975);
                    float v1978 = rsqrt(v1977);
                    float v1979 = mul_(255.0f, v1908.z);
                    float v1981 = mul_(v1970, v1978);
                    uint v1983 = WaveReadLaneFirst(((uint)v1979));
                    float v1984 = mul_(255.0f, v1908.w);
                    float v1985 = mul_(v1972, v1978);
                    float v1987 = mul_(v1959, v1978);
                    uint v1990 = WaveReadLaneFirst(((uint)v1984));
                    // 2055
                    uint v2056 = KINDS[v1930];
                    uint v2057 = ((v1990 << 8u) | v1983);
                    float v2059 = sub_(1.0f, v1908.y);
                    uint v2061 = (1804u + v1808);
                    uint v2065 = raw_load(min(select(v1796, HEAP_VIEW_SLOT, v1792), NULL_SLOT), min(select((v2061 < v1808), 1804u, v2061), 0x7fffffc0u));
                    bool v2069 = ((v2065 & 0x00200000u) == 0u);
                    if (v2069)
                    {
                        v2148 = 0.0f;
                    }
                    else
                    {
                        // 2070
                        uint v2071 = (v1866 & 7u);
                        if (v2071 != 2u)
                        {
                            // 2078
                            if (and(((v1866 & 3u) != 1u), (v2071 != 0u)))
                            {
                                v2148 = 0.0f;
                            }
                            else
                            {
                                // 2082
                                uint v2084 = ((v2057 * 48u) | 12u);
                                uint v2089 = T252.Load(min((((v4.x + 1568u) >> 5u) << 2u), 0x7fffffc0u));
                                bool v2093 = ((v2089 >> 31u) != 0u);
                                uint v2102 = T253.Load(min((min(v2089, 2097151u) << 2u), 0x7fffffc0u));
                                uint v2105 = select(v2093, (v2089 << 4u), v2102);
                                uint v2106 = (v2084 + v2105);
                                uint v2110 = raw_load(min(select(v2093, HEAP_VIEW_SLOT, v2089), NULL_SLOT), min(select((v2106 < v2105), v2084, v2106), 0x7fffffc0u));
                                uint v2115 = (((v2110 >> 16u) << 5u) | 24u);
                                uint v2120 = T252.Load(min((((v4.x + 256u) >> 5u) << 2u), 0x7fffffc0u));
                                bool v2124 = ((v2120 >> 31u) != 0u);
                                uint v2133 = T253.Load(min((min(v2120, 2097151u) << 2u), 0x7fffffc0u));
                                uint v2136 = select(v2124, (v2120 << 4u), v2133);
                                uint v2137 = (v2115 + v2136);
                                uint v2141 = raw_load(min(select(v2124, HEAP_VIEW_SLOT, v2120), NULL_SLOT), min(select((v2137 < v2136), v2115, v2137), 0x7fffffc0u));
                                float v2145 = (float)(v2141 & 255u);
                                float v2146 = mul_(0.003921569f, v2145);
                                v2148 = v2146;
                            }
                        }
                        else
                        {
                            // 2074
                            float v2077 = (float)(((v1929 & 128u) >> 7u) & 255u);
                            v2148 = v2077;
                        }
                    }
                    // 2147
                    uint2 v2149 = raw_load2(min(select(v73, HEAP_VIEW_SLOT, v69), NULL_SLOT), v1713);
                    float v2152 = add_(asfloat(v2149.y), 1.0f);
                    uint v2154 = WaveReadLaneFirst(asuint(v2152));
                    float v2156 = sub_(asfloat(v2154), v1786.x);
                    float v2157 = rcp_(v2156);
                    float v2158 = mul_(asfloat(v2149.x), v2157);
                    float v2160 = mul_(v2158, v1773);
                    float v2162 = select((v1773 == 0.0f), 0.0f, v2160);
                    float v2163 = mul_(v2158, v1774);
                    float v2165 = select((v1774 == 0.0f), 0.0f, v2163);
                    float v2166 = mul_(v2158, v1775);
                    float v2168 = select((v1775 == 0.0f), 0.0f, v2166);
                    if ((v1839 & (1u << ((v1759 & 15u) & 31u))) != 0u)
                    {
                        // 2169
                        uint v2175 = T252.Load(min((((v4.x + 3712u) >> 5u) << 2u), 0x7fffffc0u));
                        float4 v2181 = tex_load(min(v2175, NULL_SLOT), v1758, v1759);
                        uint v2187 = T252.Load(min((((v4.x + 2336u) >> 5u) << 2u), 0x7fffffc0u));
                        float4 v2193 = tex_load(min(v2187, NULL_SLOT), v1758, v1759);
                        if (and(!(0.0f < v2193.x), !(0.0f < v2181.x)))
                        {
                            v2220 = 0xc47a0000u;
                        }
                        else
                        {
                            // 2198
                            if (!(v2193.x > v2181.x))
                            {
                                // 2208
                                uint v2209 = raw_load(min(select(v73, HEAP_VIEW_SLOT, v69), NULL_SLOT), v1713);
                                float v2211 = sub_(asfloat(v2154), v2181.x);
                                float v2212 = rcp_(v2211);
                                float v2213 = mul_(asfloat(v2209), v2212);
                                float v2215 = select((asfloat(v2209) == 0.0f), 0.0f, v2213);
                                float v2216 = -asfloat(v1539.z);
                                float v2217 = mad(v2215, v1775, v2216);
                                v2220 = asuint(v2217);
                            }
                            else
                            {
                                // 2200
                                uint v2201 = (880u + v1808);
                                uint v2205 = raw_load(min(select(v1796, HEAP_VIEW_SLOT, v1792), NULL_SLOT), min(select((v2201 < v1808), 880u, v2201), 0x7fffffc0u));
                                v2220 = v2205;
                            }
                        }
                        // 2219
                        float v2225 = sub_(asfloat(v1539.z), v2168);
                        uint v2226 = select(or((asfloat(0xc47a0000u) < asfloat(v2220)), (asfloat(0xc47a0000u) > asfloat(v2220))), v2220, select(v1603, v1570.x, v1558.w));
                        float v2228 = add_(v2225, asfloat(v2226));
                        float v2230 = max(v2228, 0.0f);
                        float v2233 = select(((asuint(v2228) & 0x7fffffffu) == 0u), 0.0f, v2230);
                        float v2234 = max(v2233, 0.0001f);
                        float v2240 = asfloat((asuint(v2233) & 0x38d1b717u));
                        float v2241 = select((((asuint(v2233) | 0x38d1b717u) & 0x7fffffffu) == 0u), v2240, v2234);
                        v2243 = v2241;
                    }
                    else
                    {
                        v2243 = 0.0f;
                    }
                    // 2242
                    if ((v2056 & 128u) == 0u)
                    {
                        // 2281
                        if ((v2056 & 9216u) == 0u)
                        {
                            // 2626
                            if ((v2056 & 5u) != 5u)
                            {
                                // 2629
                                if ((v2056 & 32769u) != 32769u)
                                {
                                    // 2632
                                    if ((v2056 & 3u) != 3u)
                                    {
                                        // 2636
                                        if ((v2056 & 4097u) != 4097u)
                                        {
                                            // 2639
                                            if ((v2056 & 12u) != 12u)
                                            {
                                                // 2642
                                                if ((v2056 & 10u) != 10u)
                                                {
                                                    // 2649
                                                    if ((v2056 & 32832u) == 32832u)
                                                    {
                                                        v2709 = 0u;
                                                        v2710 = v2056;
                                                    }
                                                    else
                                                    {
                                                        // 2652
                                                        if ((v2056 & 4096u) == 0u)
                                                        {
                                                            // 2671
                                                            if ((v2056 & 16u) == 0u)
                                                            {
                                                                // 2688
                                                                if ((v2056 & 16896u) != 0u)
                                                                {
                                                                    v2702 = 0u;
                                                                    v2703 = v2056;
                                                                }
                                                                else
                                                                {
                                                                    // 2691
                                                                    if ((v2056 & 1u) == 0u)
                                                                    {
                                                                        // 2694
                                                                        bool v2698 = and((v2056 != 0u), (0.0f < v1892.w));
                                                                        uint v2699 = select(v2698, (v2056 | 16u), v2056);
                                                                        uint v2700 = select(v2698, asuint(v1892.w), 0u);
                                                                        v2702 = v2700;
                                                                        v2703 = v2699;
                                                                    }
                                                                    else
                                                                    {
                                                                        v2702 = 0u;
                                                                        v2703 = v2056;
                                                                    }
                                                                }
                                                                // 2701
                                                                uint v2704 = WaveReadLaneFirst(v2703);
                                                                v2706 = v2704;
                                                                v2707 = v2702;
                                                            }
                                                            else
                                                            {
                                                                // 2674
                                                                if (v1930 != 27u)
                                                                {
                                                                    v2687 = asuint(v1892.w);
                                                                }
                                                                else
                                                                {
                                                                    // 2676
                                                                    float v2677 = mul_(255.0f, v1892.w);
                                                                    uint v2679 = WaveReadLaneFirst(((uint)v2677));
                                                                    float v2683 = (float)(((v2679 >> 4u) & 15u) & 255u);
                                                                    float v2684 = mul_(0.06666667f, v2683);
                                                                    v2687 = asuint(v2684);
                                                                }
                                                                // 2686
                                                                v2706 = v2056;
                                                                v2707 = v2687;
                                                            }
                                                        }
                                                        else
                                                        {
                                                            // 2655
                                                            if (or(((v2056 & 16u) == 0u), ((v2056 & 0x00020000u) == 0u)))
                                                            {
                                                                v2706 = v2056;
                                                                v2707 = 0u;
                                                            }
                                                            else
                                                            {
                                                                // 2661
                                                                float v2662 = mul_(255.0f, v1892.w);
                                                                uint v2664 = WaveReadLaneFirst(((uint)v2662));
                                                                float v2668 = (float)(((v2664 >> 4u) & 15u) & 255u);
                                                                float v2669 = mul_(0.06666667f, v2668);
                                                                v2706 = v2056;
                                                                v2707 = asuint(v2669);
                                                            }
                                                        }
                                                        // 2705
                                                        v2709 = v2707;
                                                        v2710 = v2706;
                                                    }
                                                    // 2708
                                                    v2712 = v2710;
                                                    v2713 = v2709;
                                                }
                                                else
                                                {
                                                    // 2645
                                                    uint v2648 = select((0.0f < v1892.w), (v2056 | 16u), v2056);
                                                    v2712 = v2648;
                                                    v2713 = asuint(v1892.w);
                                                }
                                            }
                                            else
                                            {
                                                // 2645
                                                uint v2648 = select((0.0f < v1892.w), (v2056 | 16u), v2056);
                                                v2712 = v2648;
                                                v2713 = asuint(v1892.w);
                                            }
                                        }
                                        else
                                        {
                                            v2712 = v2056;
                                            v2713 = 0u;
                                        }
                                    }
                                    else
                                    {
                                        // 2635
                                        v2712 = v2056;
                                        v2713 = 0u;
                                    }
                                }
                                else
                                {
                                    // 2635
                                    v2712 = v2056;
                                    v2713 = 0u;
                                }
                                // 2711
                                v2715 = v1981;
                                v2716 = v1985;
                                v2717 = v1987;
                                v2718 = asuint(v1987);
                                v2719 = asuint(v2059);
                                v2720 = v2712;
                                v2721 = v2713;
                                v2722 = asuint(v1985);
                                v2723 = asuint(v1981);
                            }
                            else
                            {
                                v2715 = v1981;
                                v2716 = v1985;
                                v2717 = v1987;
                                v2718 = asuint(v1987);
                                v2719 = asuint(v2059);
                                v2720 = v2056;
                                v2721 = 0u;
                                v2722 = asuint(v1985);
                                v2723 = asuint(v1981);
                            }
                        }
                        else
                        {
                            // 2284
                            float v2285 = mul_(asfloat(v1132.x), v1761);
                            float v2286 = add_(v2285, v1760);
                            uint v2288 = WaveReadLaneFirst(((uint)v2286));
                            uint v2297 = T252.Load(min((((v4.x + 384u) >> 5u) << 2u), 0x7fffffc0u));
                            float4 v2304 = buf_load(min(v2297, NULL_SLOT), min((v2288 >> 5u), 134217727u));
                            uint v2307 = WaveReadLaneFirst(asuint(v2304.x));
                            uint v2308 = ((1u << ((v2288 & 31u) & 31u)) & v2307);
                            bool v2309 = (v2308 != 0u);
                            uint v2311 = select(v2309, asuint(v1981), 0u);
                            uint v2312 = select(v2309, asuint(v1987), 0x3f800000u);
                            uint v2313 = select(v2309, asuint(v1985), 0u);
                            if ((v2056 & 8192u) == 0u)
                            {
                                // 2359
                                if ((v2056 & 1024u) == 0u)
                                {
                                    v2544 = v2056;
                                    v2545 = 0u;
                                    v2546 = asuint(v2059);
                                    v2547 = v1985;
                                    v2548 = v1987;
                                    v2549 = v2312;
                                    v2550 = v2311;
                                    v2551 = v2313;
                                    v2552 = v1981;
                                }
                                else
                                {
                                    // 2362
                                    float v2363 = mul_(255.0f, v1908.x);
                                    uint v2366 = WaveReadLaneFirst(((uint)v2363));
                                    float v2367 = mul_(255.0f, v1923.x);
                                    uint v2369 = WaveReadLaneFirst(((uint)v2367));
                                    float v2370 = mul_(255.0f, v1923.y);
                                    uint v2372 = WaveReadLaneFirst(((uint)v2370));
                                    float v2373 = sub_(1.0f, v1892.w);
                                    uint v2377 = (((v2372 << 8u) & 1792u) | v2369);
                                    if (or((2047u == v2377), !(1.0f > v1923.z)))
                                    {
                                        v2513 = v1985;
                                        v2514 = v1987;
                                        v2515 = v1981;
                                    }
                                    else
                                    {
                                        // 2380
                                        float v2381 = mul_(asfloat(v1593.w), v1892.z);
                                        float v2382 = mul_(asfloat(v1593.w), v1892.y);
                                        float v2383 = sub_(1.0f, v1923.z);
                                        uint v2388 = T252.Load(min((((v4.x + 1696u) >> 5u) << 2u), 0x7fffffc0u));
                                        float4 v2396 = tex_level(min(v2388, NULL_SLOT), s0, float2(v2382, v2381), 0.0f);
                                        uint v2399 = (v2377 << 5u);
                                        uint v2400 = (v2399 | 12u);
                                        uint v2405 = T252.Load(min((((v4.x + 1280u) >> 5u) << 2u), 0x7fffffc0u));
                                        bool v2409 = ((v2405 >> 31u) != 0u);
                                        uint v2418 = T253.Load(min((min(v2405, 2097151u) << 2u), 0x7fffffc0u));
                                        uint v2421 = select(v2409, (v2405 << 4u), v2418);
                                        uint v2422 = (v2400 + v2421);
                                        uint4 v2426 = raw_load4(min(select(v2409, HEAP_VIEW_SLOT, v2405), NULL_SLOT), min(select((v2422 < v2421), v2400, v2422), 0x7fffffc0u));
                                        uint v2430 = (v2399 + v2421);
                                        uint4 v2434 = raw_load4(min(select(v2409, HEAP_VIEW_SLOT, v2405), NULL_SLOT), min(select((v2430 < v2421), v2399, v2430), 0x7fffffc0u));
                                        float v2438 = mul_(asfloat(v2434.y), asfloat(v2426.y));
                                        float v2439 = mul_(asfloat(v2434.x), asfloat(v2426.z));
                                        float v2440 = mul_(asfloat(v2434.z), asfloat(v2426.y));
                                        float v2441 = mul_(asfloat(v2434.y), asfloat(v2426.x));
                                        float v2442 = mul_(asfloat(v2434.x), asfloat(v2426.x));
                                        float v2443 = add_(v2442, v2438);
                                        float v2444 = -v2439;
                                        float v2445 = mul_(asfloat(v2434.z), asfloat(v2426.x));
                                        float v2446 = add_(v2445, v2444);
                                        float v2447 = -v2440;
                                        float v2448 = mul_(asfloat(v2434.y), asfloat(v2426.z));
                                        float v2449 = add_(v2448, v2447);
                                        float v2450 = -v2441;
                                        float v2451 = mul_(asfloat(v2434.x), asfloat(v2426.y));
                                        float v2452 = add_(v2451, v2450);
                                        float v2453 = mul_(asfloat(v2434.z), asfloat(v2426.z));
                                        float v2454 = add_(v2453, v2443);
                                        float v2455 = mul_(v2446, v2446);
                                        float v2456 = -asfloat(v2426.y);
                                        float v2457 = mul_(v2456, v2454);
                                        float v2458 = add_(v2457, asfloat(v2434.y));
                                        float v2459 = mul_(v2449, v2449);
                                        float v2460 = add_(v2459, v2455);
                                        float v2461 = -asfloat(v2426.x);
                                        float v2462 = mul_(v2461, v2454);
                                        float v2463 = add_(v2462, asfloat(v2434.x));
                                        float v2464 = -asfloat(v2426.z);
                                        float v2465 = mul_(v2464, v2454);
                                        float v2466 = add_(v2465, asfloat(v2434.z));
                                        float v2467 = mul_(v2458, v2458);
                                        float v2468 = mul_(v2452, v2452);
                                        float v2469 = add_(v2468, v2460);
                                        float v2470 = mul_(v2463, v2463);
                                        float v2471 = add_(v2470, v2467);
                                        float v2472 = rsqrt(v2469);
                                        float v2473 = mul_(v2466, v2466);
                                        float v2474 = add_(v2473, v2471);
                                        float v2475 = rsqrt(v2474);
                                        float v2476 = mul_(v2472, v2446);
                                        float v2477 = mul_(v2472, v2449);
                                        float v2478 = mul_(v2472, v2452);
                                        float v2479 = mul_(v2458, v2475);
                                        float v2480 = mul_(v2463, v2475);
                                        float v2481 = mul_(v2396.y, 2.0f);
                                        float v2482 = add_(v2481, -1.0f);
                                        float v2483 = mul_(v2396.x, 2.0f);
                                        float v2484 = add_(v2483, -1.0f);
                                        float v2485 = mul_(asfloat(v1593.z), v2482);
                                        float v2486 = mul_(asfloat(v1593.z), v2484);
                                        float v2487 = mul_(v2476, v2485);
                                        float v2488 = mul_(v2477, v2485);
                                        float v2489 = mul_(v2478, v2485);
                                        float v2490 = mul_(v2479, v2486);
                                        float v2491 = add_(v2490, v2487);
                                        float v2492 = mul_(v2480, v2486);
                                        float v2493 = add_(v2492, v2488);
                                        float v2494 = mul_(v2466, v2475);
                                        float v2495 = mul_(v2383, v2491);
                                        float v2496 = add_(v2495, v1985);
                                        float v2497 = mul_(v2383, v2493);
                                        float v2498 = add_(v2497, v1981);
                                        float v2499 = mul_(v2494, v2486);
                                        float v2500 = add_(v2499, v2489);
                                        float v2501 = mul_(v2496, v2496);
                                        float v2502 = mul_(v2383, v2500);
                                        float v2503 = add_(v2502, v1987);
                                        float v2504 = mul_(v2498, v2498);
                                        float v2505 = add_(v2504, v2501);
                                        float v2506 = mul_(v2503, v2503);
                                        float v2507 = add_(v2506, v2505);
                                        float v2508 = rsqrt(v2507);
                                        float v2509 = mul_(v2508, v2503);
                                        float v2510 = mul_(v2508, v2496);
                                        float v2511 = mul_(v2508, v2498);
                                        v2513 = v2510;
                                        v2514 = v2509;
                                        v2515 = v2511;
                                    }
                                    // 2512
                                    float v2516 = select(v2309, v1985, 0.0f);
                                    float v2517 = sub_(v2516, v2513);
                                    float v2518 = select(v2309, v1981, 0.0f);
                                    float v2519 = sub_(v2518, v2515);
                                    float v2520 = select(v2309, v1987, 1.0f);
                                    float v2521 = sub_(v2520, v2514);
                                    uint v2523 = ((v2366 >> 6u) & 1u);
                                    uint v2524 = (v2056 | 1u);
                                    float v2525 = mul_(nil, v2517);
                                    float v2526 = add_(v2525, v2513);
                                    float v2527 = mul_(nil, v2519);
                                    float v2528 = add_(v2527, v2515);
                                    float v2529 = mul_(nil, v2521);
                                    float v2530 = add_(v2529, v2514);
                                    float v2531 = mul_(v2526, v2526);
                                    float v2532 = mul_(v2528, v2528);
                                    float v2533 = add_(v2532, v2531);
                                    float v2534 = mul_(v2530, v2530);
                                    float v2535 = add_(v2534, v2533);
                                    float v2536 = rsqrt(v2535);
                                    float v2537 = mul_(v2528, v2536);
                                    float v2539 = mul_(v2526, v2536);
                                    float v2541 = mul_(v2530, v2536);
                                    v2544 = v2524;
                                    v2545 = v2523;
                                    v2546 = asuint(v2373);
                                    v2547 = v2513;
                                    v2548 = v2514;
                                    v2549 = asuint(v2541);
                                    v2550 = asuint(v2537);
                                    v2551 = asuint(v2539);
                                    v2552 = v2515;
                                }
                                // 2543
                                uint v2553 = WaveReadLaneFirst(v2545);
                                uint v2554 = WaveReadLaneFirst(v2544);
                                v2556 = v2554;
                                v2557 = v2553;
                                v2558 = v2546;
                                v2559 = v2547;
                                v2560 = v2548;
                                v2561 = 0u;
                                v2562 = v2549;
                                v2563 = v2550;
                                v2564 = v2551;
                                v2565 = v2552;
                            }
                            else
                            {
                                // 2315
                                float v2316 = mul_(255.0f, v1923.x);
                                uint v2318 = WaveReadLaneFirst(((uint)v2316));
                                if ((v2308 | (v2318 & 128u)) == 0u)
                                {
                                    v2329 = 0u;
                                }
                                else
                                {
                                    // 2322
                                    float v2323 = mul_(255.0f, v1908.x);
                                    uint v2325 = WaveReadLaneFirst(((uint)v2323));
                                    uint v2327 = ((v2325 >> 6u) & 1u);
                                    v2329 = v2327;
                                }
                                // 2328
                                float v2330 = sub_(1.0f, v1892.w);
                                uint v2332 = (v2056 | 16u);
                                if (v2309)
                                {
                                    // 2333
                                    float v2334 = sub_(v1985, v1985);
                                    float v2335 = sub_(v1981, v1981);
                                    float v2336 = sub_(v1987, v1987);
                                    float v2337 = mul_(nil, v2334);
                                    float v2338 = add_(v2337, v1985);
                                    float v2339 = mul_(nil, v2335);
                                    float v2340 = add_(v2339, v1981);
                                    float v2341 = mul_(nil, v2336);
                                    float v2342 = add_(v2341, v1987);
                                    float v2343 = mul_(v2338, v2338);
                                    float v2344 = mul_(v2340, v2340);
                                    float v2345 = add_(v2344, v2343);
                                    float v2346 = mul_(v2342, v2342);
                                    float v2347 = add_(v2346, v2345);
                                    float v2348 = rsqrt(v2347);
                                    float v2349 = mul_(v2340, v2348);
                                    float v2351 = mul_(v2338, v2348);
                                    float v2353 = mul_(v2342, v2348);
                                    v2356 = asuint(v2351);
                                    v2357 = asuint(v2353);
                                    v2358 = asuint(v2349);
                                }
                                else
                                {
                                    v2356 = 0u;
                                    v2357 = 0x3f800000u;
                                    v2358 = 0u;
                                }
                                // 2355
                                v2556 = v2332;
                                v2557 = v2329;
                                v2558 = asuint(v2330);
                                v2559 = v1985;
                                v2560 = v1987;
                                v2561 = asuint(v1923.w);
                                v2562 = v2357;
                                v2563 = v2358;
                                v2564 = v2356;
                                v2565 = v1981;
                            }
                            // 2555
                            uint v2566 = (v2556 & 1024u);
                            if ((v2566 | v2308) == 0u)
                            {
                                v2619 = asuint(v1981);
                                v2620 = asuint(v1985);
                                v2621 = asuint(v1987);
                                v2622 = v2558;
                                v2623 = v2559;
                                v2624 = v2560;
                                v2625 = v2565;
                            }
                            else
                            {
                                // 2570
                                float v2571 = sub_(1.0f, v1892.w);
                                uint v2574 = select((v2566 != 0u), asuint(v2571), v2558);
                                if (v2557 == 0u)
                                {
                                    v2619 = asuint(v1981);
                                    v2620 = asuint(v1985);
                                    v2621 = asuint(v1987);
                                    v2622 = v2574;
                                    v2623 = v2559;
                                    v2624 = v2560;
                                    v2625 = v2565;
                                }
                                else
                                {
                                    // 2575
                                    float v2577 = sub_(asfloat(v2564), v1985);
                                    float v2578 = sub_(asfloat(v2564), v2559);
                                    float v2580 = sub_(asfloat(v2563), v1981);
                                    float v2581 = sub_(asfloat(v2563), v2565);
                                    float v2583 = sub_(asfloat(v2562), v1987);
                                    float v2584 = mul_(nil, v2577);
                                    float v2585 = add_(v2584, v1985);
                                    float v2586 = mul_(nil, v2578);
                                    float v2587 = add_(v2586, v2559);
                                    float v2588 = sub_(asfloat(v2562), v2560);
                                    float v2589 = mul_(nil, v2580);
                                    float v2590 = add_(v2589, v1981);
                                    float v2591 = mul_(nil, v2581);
                                    float v2592 = add_(v2591, v2565);
                                    float v2593 = mul_(v2585, v2585);
                                    float v2594 = mul_(v2587, v2587);
                                    float v2595 = mul_(nil, v2583);
                                    float v2596 = add_(v2595, v1987);
                                    float v2597 = mul_(nil, v2588);
                                    float v2598 = add_(v2597, v2560);
                                    float v2599 = mul_(v2590, v2590);
                                    float v2600 = add_(v2599, v2593);
                                    float v2601 = mul_(v2592, v2592);
                                    float v2602 = add_(v2601, v2594);
                                    float v2603 = mul_(v2596, v2596);
                                    float v2604 = add_(v2603, v2600);
                                    float v2605 = mul_(v2598, v2598);
                                    float v2606 = add_(v2605, v2602);
                                    float v2607 = rsqrt(v2604);
                                    float v2608 = rsqrt(v2606);
                                    float v2609 = mul_(v2590, v2607);
                                    float v2611 = mul_(v2585, v2607);
                                    float v2613 = mul_(v2596, v2607);
                                    float v2615 = mul_(v2592, v2608);
                                    float v2616 = mul_(v2587, v2608);
                                    float v2617 = mul_(v2598, v2608);
                                    v2619 = asuint(v2609);
                                    v2620 = asuint(v2611);
                                    v2621 = asuint(v2613);
                                    v2622 = v2574;
                                    v2623 = v2616;
                                    v2624 = v2617;
                                    v2625 = v2615;
                                }
                            }
                            // 2618
                            v2715 = v2625;
                            v2716 = v2623;
                            v2717 = v2624;
                            v2718 = v2621;
                            v2719 = v2622;
                            v2720 = v2556;
                            v2721 = v2561;
                            v2722 = v2620;
                            v2723 = v2619;
                        }
                        // 2714
                        uint v2724 = WaveReadLaneFirst(v2720);
                        v2726 = v2724;
                        v2727 = v2723;
                        v2728 = v2722;
                        v2729 = v2718;
                        v2730 = v2715;
                        v2731 = v2717;
                        v2732 = v2721;
                        v2733 = v2719;
                        v2734 = v2716;
                        v2735 = 0x3f800000u;
                        v2736 = 0u;
                        v2737 = 0u;
                    }
                    else
                    {
                        // 2246
                        float v2247 = mul_(v1923.z, 2.0f);
                        float v2248 = add_(v2247, -1.0f);
                        float v2249 = mul_(v1923.w, 2.0f);
                        float v2250 = add_(v2249, -1.0f);
                        float v2251 = abs(v2248);
                        float v2252 = sub_(1.0f, v2251);
                        float v2254 = abs(v2250);
                        float v2255 = sub_(v2252, v2254);
                        float v2256 = -v2255;
                        float v2257 = max(v2256, v2256);
                        float v2261 = select(((asuint(v2256) & 0x7fffffffu) == 0u), v2256, v2257);
                        float v2262 = saturate(v2261);
                        float v2263 = -v2262;
                        float v2264 = select((0.0f <= v2248), v2263, v2262);
                        float v2266 = add_(v2248, v2264);
                        float v2267 = select((0.0f <= v2250), v2263, v2262);
                        float v2268 = add_(v2250, v2267);
                        float v2269 = mul_(v2268, v2268);
                        float v2270 = mul_(v2266, v2266);
                        float v2271 = add_(v2270, v2269);
                        float v2272 = mul_(v2255, v2255);
                        float v2273 = add_(v2272, v2271);
                        float v2274 = rsqrt(v2273);
                        float v2275 = mul_(v2266, v2274);
                        float v2277 = mul_(v2268, v2274);
                        float v2279 = mul_(v2255, v2274);
                        v2726 = v2056;
                        v2727 = asuint(v1981);
                        v2728 = asuint(v1985);
                        v2729 = asuint(v1987);
                        v2730 = v1981;
                        v2731 = v1987;
                        v2732 = asuint(v1892.w);
                        v2733 = asuint(v2059);
                        v2734 = v1985;
                        v2735 = asuint(v2279);
                        v2736 = asuint(v2275);
                        v2737 = asuint(v2277);
                    }
                    // 2725
                    float v2740 = mul_(asfloat(v2733), asfloat(v2732));
                    float v2741 = saturate(v2740);
                    uint v2745 = (v1866 & 7u);
                    bool v2751 = or((v2745 == 5u), ((v2726 & 128u) == 0u));
                    uint v2766 = select(and((1.0f > asfloat(v2733)), ((1u & (v2726 >> 10u)) == 1u)), (v2726 & 0xfffff7ffu), v2726);
                    bool v2767 = ((1u & (v2726 >> 7u)) == 1u);
                    uint v2768 = WaveReadLaneFirst(v2766);
                    uint v2769 = select(v2767, v2736, 0u);
                    uint v2770 = select(v2767, v2735, 0u);
                    uint v2771 = select(v2767, v2737, 0u);
                    uint v2772 = select(((v2726 & 160u) == 0u), select(((1u & (v2726 >> 4u)) == 1u), asuint(v2741), 0u), v2732);
                    bool v2774 = ((v2768 & 128u) == 0u);
                    uint v2775 = select(v2774, select(v2751, v2728, v2737), v2771);
                    uint v2776 = select(v2774, select(v2751, v2727, v2736), v2769);
                    uint v2777 = select(v2774, select(v2751, v2729, v2735), v2770);
                    if (or(v2774, (v2745 != 5u)))
                    {
                        v2802 = v2776;
                        v2803 = v2777;
                        v2804 = v2775;
                    }
                    else
                    {
                        // 2779
                        float v2781 = mul_(0.99f, v2734);
                        float v2782 = add_(v2781, asfloat(v2771));
                        float v2784 = mul_(0.99f, v2730);
                        float v2785 = add_(v2784, asfloat(v2769));
                        float v2787 = mul_(0.99f, v2731);
                        float v2788 = add_(v2787, asfloat(v2770));
                        float v2789 = mul_(v2782, v2782);
                        float v2790 = mul_(v2785, v2785);
                        float v2791 = add_(v2790, v2789);
                        float v2792 = mul_(v2788, v2788);
                        float v2793 = add_(v2792, v2791);
                        float v2794 = rsqrt(v2793);
                        float v2795 = mul_(v2785, v2794);
                        float v2797 = mul_(v2782, v2794);
                        float v2799 = mul_(v2788, v2794);
                        v2802 = asuint(v2795);
                        v2803 = asuint(v2799);
                        v2804 = asuint(v2797);
                    }
                    // 2801
                    bool v2807 = (0.0f != v1786.x);
                    uint v2809 = ((v1759 * 0x915f77f5u) + 0x3c6ef35fu);
                    float v2812 = select((0.0f <= asfloat(v2803)), 1.0f, -1.0f);
                    float v2813 = add_(v2812, asfloat(v2803));
                    uint v2815 = (((v2809 * 0x915f77f5u) + (v1758 * 0x915f77f5u)) + 0x3c6ef35fu);
                    float v2816 = rcp_(v2813);
                    float v2819 = mul_(v2812, asfloat(v2802));
                    bool v2820 = (v2812 == 0.0f);
                    bool v2821 = (asfloat(v2802) == 0.0f);
                    float v2822 = select(v2820, 0.0f, v2819);
                    uint v2823 = ((v2815 * 0x915f77f5u) + v2809);
                    uint v2825 = ((v2823 >> 16u) ^ v2823);
                    float v2829 = mul_(v2816, asfloat(v2804));
                    float v2833 = select(or((v2816 == 0.0f), (asfloat(v2804) == 0.0f)), 0.0f, v2829);
                    uint v2835 = ((v2825 * 0x915f77f5u) + ((v2815 >> 16u) ^ v2815));
                    float v2837 = mul_(v2833, asfloat(v2802));
                    float v2840 = select(or((v2833 == 0.0f), v2821), 0.0f, v2837);
                    uint v2841 = ((v2835 * 0x915f77f5u) + v2825);
                    bool v2844 = (v2745 == 2u);
                    float v2845 = mul_(v2840, v2812);
                    float v2846 = select(v2820, 0.0f, v2845);
                    float v2847 = -v2812;
                    float v2848 = mad(v2833, asfloat(v2804), v2847);
                    float v2849 = mul_(v2822, asfloat(v2802));
                    float v2852 = select(or((v2822 == 0.0f), v2821), 0.0f, v2849);
                    bool v2853 = (65535u == v2057);
                    float v2854 = mad(v2852, v2816, -1.0f);
                    uint v2855 = select(v2807, asuint(v2158), 0xbf800000u);
                    if (or(v2853, v2844))
                    {
                        v2925 = v1866;
                    }
                    else
                    {
                        // 2857
                        uint v2859 = ((v2057 * 48u) | 12u);
                        uint v2864 = T252.Load(min((((v4.x + 1568u) >> 5u) << 2u), 0x7fffffc0u));
                        bool v2868 = ((v2864 >> 31u) != 0u);
                        uint v2877 = T253.Load(min((min(v2864, 2097151u) << 2u), 0x7fffffc0u));
                        uint v2880 = select(v2868, (v2864 << 4u), v2877);
                        uint v2881 = (v2859 + v2880);
                        uint v2885 = raw_load(min(select(v2868, HEAP_VIEW_SLOT, v2864), NULL_SLOT), min(select((v2881 < v2880), v2859, v2881), 0x7fffffc0u));
                        uint v2890 = (((v2885 >> 16u) << 5u) | 24u);
                        uint v2895 = T252.Load(min((((v4.x + 256u) >> 5u) << 2u), 0x7fffffc0u));
                        bool v2899 = ((v2895 >> 31u) != 0u);
                        uint v2908 = T253.Load(min((min(v2895, 2097151u) << 2u), 0x7fffffc0u));
                        uint v2911 = select(v2899, (v2895 << 4u), v2908);
                        uint v2912 = (v2890 + v2911);
                        uint v2916 = raw_load(min(select(v2899, HEAP_VIEW_SLOT, v2895), NULL_SLOT), min(select((v2912 < v2911), v2890, v2912), 0x7fffffc0u));
                        uint v2923 = select(((v2916 & 0x00040000u) == 0u), v1866, ((v1866 & 0xfffffff8u) | 2u));
                        v2925 = v2923;
                    }
                    // 2924
                    uint v2926 = WaveReadLaneFirst(v2925);
                    bool v2927 = (0.0f < v2148);
                    uint v2928 = ((v2835 >> 16u) ^ v2835);
                    uint v2934 = ((v2841 >> 16u) ^ v2841);
                    uint v2935 = select(v2927, ((v2926 & 0xfffffff8u) | 2u), v2926);
                    uint v2936 = WaveReadLaneFirst(select(v2927, 16u, 0u));
                    if ((v2768 & 0x00040000u) != 0u)
                    {
                        v2966 = 1u;
                    }
                    else
                    {
                        // 2937
                        if ((v2768 & 16u) == 0u)
                        {
                            v2966 = 0u;
                        }
                        else
                        {
                            // 2940
                            if (or(v2844, or((v2745 == 4u), ((v1866 & 3u) == 1u))))
                            {
                                v2962 = 0u;
                            }
                            else
                            {
                                // 2946
                                uint v2947 = (2012u + v310);
                                uint v2951 = raw_load(min(select(v298, HEAP_VIEW_SLOT, v294), NULL_SLOT), min(select((v2947 < v310), 2012u, v2947), 0x7fffffc0u));
                                if (asfloat(v2951) < asfloat(v2772))
                                {
                                    v2962 = 0xffffffffu;
                                }
                                else
                                {
                                    // 2955
                                    uint v2960 = select(and(((v1866 & 23u) == 3u), (0.0f < asfloat(v2772))), 0xffffffffu, 0u);
                                    v2962 = v2960;
                                }
                            }
                            // 2961
                            if (0xffffffffu == v2962)
                            {
                                v2966 = 1u;
                            }
                            else
                            {
                                // 2964
                                v2966 = 0u;
                            }
                        }
                    }
                    // 2965
                    if (0u != v2966)
                    {
                        // 2968
                        if (v2853)
                        {
                            v3034 = 0u;
                        }
                        else
                        {
                            // 2969
                            uint v2971 = ((v2057 * 48u) | 12u);
                            uint v2976 = T252.Load(min((((v4.x + 1568u) >> 5u) << 2u), 0x7fffffc0u));
                            bool v2980 = ((v2976 >> 31u) != 0u);
                            uint v2989 = T253.Load(min((min(v2976, 2097151u) << 2u), 0x7fffffc0u));
                            uint v2992 = select(v2980, (v2976 << 4u), v2989);
                            uint v2993 = (v2971 + v2992);
                            uint v2997 = raw_load(min(select(v2980, HEAP_VIEW_SLOT, v2976), NULL_SLOT), min(select((v2993 < v2992), v2971, v2993), 0x7fffffc0u));
                            uint v3002 = (((v2997 >> 16u) << 5u) | 24u);
                            uint v3007 = T252.Load(min((((v4.x + 256u) >> 5u) << 2u), 0x7fffffc0u));
                            bool v3011 = ((v3007 >> 31u) != 0u);
                            uint v3020 = T253.Load(min((min(v3007, 2097151u) << 2u), 0x7fffffc0u));
                            uint v3023 = select(v3011, (v3007 << 4u), v3020);
                            uint v3024 = (v3002 + v3023);
                            uint v3028 = raw_load(min(select(v3011, HEAP_VIEW_SLOT, v3007), NULL_SLOT), min(select((v3024 < v3023), v3002, v3024), 0x7fffffc0u));
                            uint v3032 = ((v3028 >> 20u) & 1u);
                            v3034 = v3032;
                        }
                        // 3033
                        uint v3036 = ((v3034 | v2936) ^ 1u);
                        v3038 = v3036;
                    }
                    else
                    {
                        v3038 = v2936;
                    }
                    // 3037
                    uint v3039 = WaveReadLaneFirst(v3038);
                    float v3042 = select(v2807, v2158, -1.0f);
                    uint v3048 = WaveReadLaneFirst(select((0.0f < v2243), select(v1611, (v3039 | 2u), v3039), v3039));
                    if (!(0.0f <= v3042))
                    {
                        v3154 = v2855;
                    }
                    else
                    {
                        // 3049
                        if (v315.z > 16u)
                        {
                            // 3070
                            if (or(v1604, v1600))
                            {
                                v3150 = 0u;
                            }
                            else
                            {
                                // 3072
                                uint v3074 = ((asuint(v1139) & 0x007fffffu) | 0x00800000u);
                                float v3083 = asfloat((asuint(v1236) & 0x7fffffffu));
                                float v3085 = asfloat((asuint(v1139) & 0x7f800000u));
                                float v3086 = mul_(v3083, v3085);
                                float v3087 = mul_(v3086, asfloat(0x34000000u));
                                float v3088 = (float)(int)(v3074 * ((asuint(v1236) & 0x007fffffu) | 0x00800000u));
                                float v3089 = mul_(v3088, v3087);
                                float v3090 = round(v3089);
                                uint v3092 = (asuint(v1236) - ((uint)(int)v3090));
                                uint v3096 = ((v3074 * ((v3092 & 0x007fffffu) | 0x00800000u)) << 1u);
                                uint v3103 = ((v3092 - select(((int)v3096 > (int)v3074), 1u, 0u)) + select(((int)v3096 < (int)(0u - v3074)), 1u, 0u));
                                float v3105 = asfloat(select(((((asuint(v1139) >> 23u) & 255u) - 1u) <= 250u), v3103, asuint(v1236)));
                                float v3106 = mul_(v1760, v3105);
                                float v3107 = mul_(v1761, v3105);
                                float v3108 = floor(v3106);
                                float v3109 = floor(v3107);
                                float v3110 = add_(0.5f, v3108);
                                float v3111 = add_(0.5f, v3109);
                                float v3112 = mul_(v3110, v1139);
                                float v3113 = mul_(v3111, v1139);
                                float v3114 = mul_(asfloat(v1132.z), v3112);
                                float v3115 = mul_(asfloat(v1132.w), v3113);
                                uint v3120 = T252.Load(min((((v4.x + 1792u) >> 5u) << 2u), 0x7fffffc0u));
                                float4 v3128 = tex_gather(min(v3120, NULL_SLOT), s1, float2(v3114, v3115));
                                uint v3137 = WaveReadLaneFirst(asuint(v3128.x));
                                uint v3138 = WaveReadLaneFirst(asuint(v3128.y));
                                uint v3139 = WaveReadLaneFirst(asuint(v3128.z));
                                uint v3140 = WaveReadLaneFirst(asuint(v3128.w));
                                uint v3148 = select(and((v3140 == 1u), and((v3139 == 1u), and((v3138 == 1u), (v3137 == 1u)))), 1u, 0u);
                                v3150 = v3148;
                            }
                        }
                        else
                        {
                            // 3051
                            if (or(v1604, v1600))
                            {
                                v3150 = 0u;
                            }
                            else
                            {
                                // 3053
                                uint v3059 = T252.Load(min((((v4.x + 1792u) >> 5u) << 2u), 0x7fffffc0u));
                                uint4 v3065 = tex_load_u(min(v3059, NULL_SLOT), (v1758 >> 4u), v1762);
                                uint v3067 = WaveReadLaneFirst(v3065.x);
                                uint v3069 = select((v3067 != 0u), 1u, 0u);
                                v3150 = v3069;
                            }
                        }
                        // 3149
                        uint v3152 = select((0u == v3150), v2855, 0xbf800000u);
                        v3154 = v3152;
                    }
                    // 3153
                    uint v3155 = (v3048 | ((v1866 >> 1u) & 4u));
                    uint v3156 = (1200u + v310);
                    uint4 v3160 = raw_load4(min(select(v298, HEAP_VIEW_SLOT, v294), NULL_SLOT), min(select((v3156 < v310), 1200u, v3156), 0x7fffffc0u));
                    uint v3165 = (1292u + v310);
                    uint v3169 = raw_load(min(select(v298, HEAP_VIEW_SLOT, v294), NULL_SLOT), min(select((v3165 < v310), 1292u, v3165), 0x7fffffc0u));
                    float v3171 = mad(asfloat(v3160.w), v2162, asfloat(v3160.x));
                    float v3173 = mad(asfloat(v3160.w), v2165, asfloat(v3160.y));
                    float v3175 = mad(asfloat(v3169), v2168, asfloat(v3160.z));
                    v3178 = 0u;
                    v3179 = 0u;
                    v3180 = asuint(v3171);
                    v3181 = asuint(v3173);
                    v3182 = asuint(v3175);
                    [loop] for (;;)
                    {
                        // 3177
                        float v3184 = abs(asfloat(v3180));
                        float v3187 = abs(asfloat(v3181));
                        float v3190 = abs(asfloat(v3182));
                        if (and((v3190 <= 1.0f), and((v3187 <= 1.0f), (v3184 <= 1.0f))))
                        {
                            v3209 = 0u;
                        }
                        else
                        {
                            // 3197
                            uint v3198 = (1836u + v310);
                            uint v3202 = raw_load(min(select(v298, HEAP_VIEW_SLOT, v294), NULL_SLOT), min(select((v3198 < v310), 1836u, v3198), 0x7fffffc0u));
                            uint v3207 = select(((v3202 + 0xffffffffu) > v3179), 0xffffffffu, 0u);
                            v3209 = v3207;
                        }
                        // 3208
                        uint v3211 = (v3178 + 1u);
                        if (!(and((0xffffffffu == v3209), (v3211 < 4096u))))
                        {
                            break;
                        }
                        // 13336
                        uint v13337 = (1u + v3179);
                        uint v13338 = (v13337 << 4u);
                        uint v13341 = WaveReadLaneFirst((1200u + v13338));
                        uint v13342 = WaveReadLaneFirst((1292u + v13338));
                        uint v13343 = (v13341 + v310);
                        uint4 v13347 = raw_load4(min(select(v298, HEAP_VIEW_SLOT, v294), NULL_SLOT), min(select((v13343 < v310), v13341, v13343), 0x7fffffc0u));
                        uint v13352 = (v13342 + v310);
                        uint v13356 = raw_load(min(select(v298, HEAP_VIEW_SLOT, v294), NULL_SLOT), min(select((v13352 < v310), v13342, v13352), 0x7fffffc0u));
                        float v13358 = mad(asfloat(v13347.w), v2162, asfloat(v13347.x));
                        float v13360 = mad(asfloat(v13347.w), v2165, asfloat(v13347.y));
                        float v13362 = mad(asfloat(v13356), v2168, asfloat(v13347.z));
                        v3178 = v3211;
                        v3179 = v13337;
                        v3180 = asuint(v13358);
                        v3181 = asuint(v13360);
                        v3182 = asuint(v13362);
                    }
                    // 3214
                    float v3215 = asfloat((0x7fffffffu & v3180));
                    float v3217 = asfloat((0x7fffffffu & v3181));
                    float v3219 = asfloat((0x7fffffffu & v3182));
                    if (select((1.0f <= v3219), select((1.0f <= v3217), !(1.0f <= v3215), true), true))
                    {
                        // 3224
                        float v3225 = mad(asfloat(v3180), 0.5f, 0.5f);
                        float v3226 = mad(asfloat(v3181), 0.5f, 0.5f);
                        float v3227 = mad(asfloat(v3182), 0.5f, 0.5f);
                        float v3228 = (float)v3179;
                        uint v3230 = WaveReadLaneFirst(((uint)v3228));
                        uint v3231 = (1032u + v310);
                        uint2 v3235 = raw_load2(min(select(v298, HEAP_VIEW_SLOT, v294), NULL_SLOT), min(select((v3231 < v310), 1032u, v3231), 0x7fffffc0u));
                        float v3240 = (float)v3235.x;
                        float v3241 = (float)v3235.y;
                        float v3242 = mad(v3240, v3225, -0.5f);
                        float v3243 = mad(v3240, v3226, -0.5f);
                        float v3244 = mad(v3241, v3227, -0.5f);
                        uint v3246 = WaveReadLaneFirst(((uint)(int)v3242));
                        uint v3249 = WaveReadLaneFirst(((uint)(int)v3243));
                        uint v3252 = WaveReadLaneFirst(((uint)(int)v3244));
                        bool v32249999 = cell_valid(v3246, v3249, v3252, v3230, v3235.x, v3235.y, (v4.x + 1600u), lane);
                        if (v32249999)
                        {
                            // 7454
                            uint v7455 = (v3155 | 8u);
                            v90003 = v7455;
                        }
                        else
                        {
                            // 7456
                            v90003 = v3155;
                        }
                    }
                    else
                    {
                        // 7456
                        v90003 = v3155;
                    }
                    // 90001
                    if (0.01f > v1326)
                    {
                        v7458 = v90003;
                        // 7457
                        float v7460 = max(0.0001f, asfloat(v3154));
                        float v7465 = asfloat((0x38d1b717u & v3154));
                        float v7466 = select((((0x38d1b717u | v3154) & 0x7fffffffu) == 0u), v7465, v7460);
                        float v7467 = mul_(v141, asfloat(v2804));
                        float v7468 = sub_(asfloat(v95), asfloat(v3154));
                        float v7470 = rcp_(v7466);
                        float v7471 = mul_(v140, asfloat(v2802));
                        float v7472 = add_(v7471, v7467);
                        float v7473 = mul_(asfloat(v142), asfloat(v2803));
                        float v7474 = add_(v7473, v7472);
                        float v7475 = abs(v7468);
                        float v7476 = mul_(v7475, v7470);
                        float v7477 = saturate(v7476);
                        if (select(!(0.15f > v7477), false, select(!(0.7f < v7474), false, !((int)1u > (int)v1615))))
                        {
                            v7486 = 0u;
                            v7487 = 1u;
                            v7488 = v1615;
                            [loop] for (;;)
                            {
                                // 7485
                                uint v7492 = ((((v7487 << 2u) + v1614) * 0x915f77f5u) + 0x3c6ef35fu);
                                uint v7494 = ((v1671 * v7492) + v1665);
                                uint v7499 = ((v7494 * ((v1671 * v7494) + v7492)) + v1608);
                                uint4 v7503 = raw_load4(min(select(v73, HEAP_VIEW_SLOT, v69), NULL_SLOT), v1713);
                                uint4 v7506 = raw_load4(min(select(v73, HEAP_VIEW_SLOT, v69), NULL_SLOT), v1720);
                                float v7515 = (float)((((((v7494 >> 16u) ^ v7494) * ((v7499 >> 16u) ^ v7499)) + v1686) & 63u) & 255u);
                                float v7516 = mul_(0.7548776f, v7515);
                                float v7517 = add_(v7516, 0.5f);
                                float v7518 = mul_(0.56984025f, v7515);
                                float v7519 = add_(v7518, 0.5f);
                                float v7520 = frac(v7517);
                                float v7522 = select((v7520 >= 1.0f), 0.99999994f, v7520);
                                float v7523 = frac(v7519);
                                float v7525 = select((v7523 >= 1.0f), 0.99999994f, v7523);
                                float v7526 = mul_(v7522, 2.0f);
                                float v7527 = add_(v7526, -1.0f);
                                float v7528 = mul_(v7525, 2.0f);
                                float v7529 = add_(v7528, -1.0f);
                                float v7530 = mul_(asfloat(v1520.x), v7527);
                                float v7531 = mul_(asfloat(v1520.x), v7529);
                                float v7532 = mul_(asfloat(v1674), v7530);
                                float v7533 = add_(v7532, asfloat(v1661));
                                float v7535 = mul_(asfloat(v1688), v7531);
                                float v7536 = add_(v7535, asfloat(v1672));
                                float v7538 = min(v7533, v1626);
                                uint v7539 = (asuint(v7533) | asuint(v1626));
                                float v7543 = select(((v7539 & 0x7fffffffu) == 0u), asfloat(v7539), v7538);
                                float v7544 = min(v7536, v1623);
                                uint v7545 = (asuint(v7536) | asuint(v1623));
                                float v7549 = select(((v7545 & 0x7fffffffu) == 0u), asfloat(v7545), v7544);
                                v7552 = WaveReadLaneFirst(((uint)v7543));
                                v7553 = WaveReadLaneFirst(((uint)v7549));
                                float v7554 = (float)v7552;
                                float v7555 = (float)v7553;
                                float v7556 = add_(v7555, 0.5f);
                                float v7557 = mul_(v7556, 2.0f);
                                float v7558 = add_(v7554, 0.5f);
                                float v7559 = mul_(v7558, 2.0f);
                                float v7560 = -v7557;
                                float v7561 = mad(v7560, asfloat(v1132.w), 1.0f);
                                uint v7562 = (v7553 >> 4u);
                                float v7563 = mad(v7559, asfloat(v1132.z), -1.0f);
                                float v7566 = mad(asfloat(v7503.w), v7561, asfloat(v7506.x));
                                float v7567 = mad(asfloat(v7506.z), v7561, asfloat(v7506.w));
                                float v7568 = mad(asfloat(v1730.y), v7561, asfloat(v1730.z));
                                float v7569 = mad(asfloat(v7503.z), v7563, v7566);
                                float v7570 = mad(asfloat(v7506.y), v7563, v7567);
                                float v7571 = mad(asfloat(v1730.x), v7563, v7568);
                                float4 v7572 = tex_load(min(v1780, NULL_SLOT), v7552, v7553);
                                uint4 v7576 = tex_load_u(min(v1828, NULL_SLOT), select((v1819 < v7552), v1819, v7552), select((v1818 < v7562), v1818, v7562));
                                uint v7581 = WaveReadLaneFirst(v7576.x);
                                uint4 v7584 = tex_load_u(min(v1846, NULL_SLOT), v7552, v7553);
                                float4 v7586 = tex_load(min(v1858, NULL_SLOT), v7552, v7553);
                                uint v7588 = WaveReadLaneFirst(v7584.y);
                                float4 v7589 = tex_load(min(v1871, NULL_SLOT), v7552, v7553);
                                float4 v7593 = tex_load(min(v1886, NULL_SLOT), v7552, v7553);
                                float4 v7598 = tex_load(min(v1902, NULL_SLOT), v7552, v7553);
                                float4 v7603 = tex_load(min(v1917, NULL_SLOT), v7552, v7553);
                                float v7609 = mul_(255.0f, v7586.w);
                                uint v7611 = WaveReadLaneFirst(((uint)v7609));
                                uint v7612 = (v7611 & 31u);
                                float v7613 = mul_(255.0f, v7589.y);
                                float v7614 = mul_(255.0f, v7589.z);
                                float v7615 = mul_(255.0f, v7589.w);
                                uint v7617 = WaveReadLaneFirst(((uint)v7613));
                                uint v7619 = WaveReadLaneFirst(((uint)v7614));
                                uint v7622 = ((v7619 << 8u) | v7617);
                                uint v7623 = WaveReadLaneFirst(((uint)v7615));
                                float v7629 = (float)(v7622 & 4095u);
                                float v7630 = (float)(((v7622 | (v7623 << 16u)) >> 12u) & 4095u);
                                float v7631 = mul_(0.00024420026f, v7629);
                                float v7632 = mul_(0.00024420026f, v7630);
                                float v7633 = mul_(v7631, 2.0f);
                                float v7634 = add_(v7633, -1.0f);
                                float v7635 = mul_(v7632, 2.0f);
                                float v7636 = add_(v7635, -1.0f);
                                float v7637 = abs(v7634);
                                float v7638 = sub_(1.0f, v7637);
                                float v7640 = abs(v7636);
                                float v7641 = sub_(v7638, v7640);
                                float v7642 = -v7641;
                                float v7643 = max(v7642, v7642);
                                float v7647 = select(((asuint(v7642) & 0x7fffffffu) == 0u), v7642, v7643);
                                float v7648 = saturate(v7647);
                                float v7649 = -v7648;
                                float v7650 = select((0.0f <= v7634), v7649, v7648);
                                float v7652 = add_(v7634, v7650);
                                float v7653 = select((0.0f <= v7636), v7649, v7648);
                                float v7654 = add_(v7636, v7653);
                                float v7655 = mul_(v7654, v7654);
                                float v7656 = mul_(v7652, v7652);
                                float v7657 = add_(v7656, v7655);
                                float v7658 = mul_(v7641, v7641);
                                float v7659 = add_(v7658, v7657);
                                float v7660 = rsqrt(v7659);
                                float v7661 = mul_(v7654, v7660);
                                float v7663 = mul_(v7641, v7660);
                                float v7665 = mul_(255.0f, v7598.z);
                                float v7666 = mul_(v7652, v7660);
                                uint v7669 = WaveReadLaneFirst(((uint)v7665));
                                float v7670 = mul_(255.0f, v7598.w);
                                uint v7672 = WaveReadLaneFirst(((uint)v7670));
                                // 7737
                                uint v7738 = KINDS[v7612];
                                float v7739 = sub_(1.0f, v7598.y);
                                uint v7741 = ((v7672 << 8u) | v7669);
                                if (v2069)
                                {
                                    v7821 = 0.0f;
                                }
                                else
                                {
                                    // 7743
                                    uint v7744 = (v7588 & 7u);
                                    if (v7744 != 2u)
                                    {
                                        // 7751
                                        if (and(((v7588 & 3u) != 1u), (v7744 != 0u)))
                                        {
                                            v7821 = 0.0f;
                                        }
                                        else
                                        {
                                            // 7755
                                            uint v7757 = ((v7741 * 48u) | 12u);
                                            uint v7762 = T252.Load(min((((v4.x + 1568u) >> 5u) << 2u), 0x7fffffc0u));
                                            bool v7766 = ((v7762 >> 31u) != 0u);
                                            uint v7775 = T253.Load(min((min(v7762, 2097151u) << 2u), 0x7fffffc0u));
                                            uint v7778 = select(v7766, (v7762 << 4u), v7775);
                                            uint v7779 = (v7757 + v7778);
                                            uint v7783 = raw_load(min(select(v7766, HEAP_VIEW_SLOT, v7762), NULL_SLOT), min(select((v7779 < v7778), v7757, v7779), 0x7fffffc0u));
                                            uint v7788 = (((v7783 >> 16u) << 5u) | 24u);
                                            uint v7793 = T252.Load(min((((v4.x + 256u) >> 5u) << 2u), 0x7fffffc0u));
                                            bool v7797 = ((v7793 >> 31u) != 0u);
                                            uint v7806 = T253.Load(min((min(v7793, 2097151u) << 2u), 0x7fffffc0u));
                                            uint v7809 = select(v7797, (v7793 << 4u), v7806);
                                            uint v7810 = (v7788 + v7809);
                                            uint v7814 = raw_load(min(select(v7797, HEAP_VIEW_SLOT, v7793), NULL_SLOT), min(select((v7810 < v7809), v7788, v7810), 0x7fffffc0u));
                                            float v7818 = (float)(v7814 & 255u);
                                            float v7819 = mul_(0.003921569f, v7818);
                                            v7821 = v7819;
                                        }
                                    }
                                    else
                                    {
                                        // 7747
                                        float v7750 = (float)(((v7611 & 128u) >> 7u) & 255u);
                                        v7821 = v7750;
                                    }
                                }
                                // 7820
                                uint v7822 = raw_load(min(select(v73, HEAP_VIEW_SLOT, v69), NULL_SLOT), v1713);
                                float v7824 = sub_(asfloat(v2154), v7572.x);
                                float v7825 = rcp_(v7824);
                                float v7826 = mul_(asfloat(v7822), v7825);
                                float v7828 = mul_(v7826, v7569);
                                float v7830 = select((v7569 == 0.0f), 0.0f, v7828);
                                float v7831 = mul_(v7826, v7570);
                                float v7833 = select((v7570 == 0.0f), 0.0f, v7831);
                                float v7834 = mul_(v7826, v7571);
                                float v7836 = select((v7571 == 0.0f), 0.0f, v7834);
                                if ((v7581 & (1u << ((v7553 & 15u) & 31u))) != 0u)
                                {
                                    // 7837
                                    uint v7843 = T252.Load(min((((v4.x + 3712u) >> 5u) << 2u), 0x7fffffc0u));
                                    float4 v7849 = tex_load(min(v7843, NULL_SLOT), v7552, v7553);
                                    uint v7855 = T252.Load(min((((v4.x + 2336u) >> 5u) << 2u), 0x7fffffc0u));
                                    float4 v7861 = tex_load(min(v7855, NULL_SLOT), v7552, v7553);
                                    if (and(!(0.0f < v7861.x), !(0.0f < v7849.x)))
                                    {
                                        v7888 = 0xc47a0000u;
                                    }
                                    else
                                    {
                                        // 7866
                                        if (!(v7861.x > v7849.x))
                                        {
                                            // 7876
                                            uint v7877 = raw_load(min(select(v73, HEAP_VIEW_SLOT, v69), NULL_SLOT), v1713);
                                            float v7879 = sub_(asfloat(v2154), v7849.x);
                                            float v7880 = rcp_(v7879);
                                            float v7881 = mul_(asfloat(v7877), v7880);
                                            float v7883 = select((asfloat(v7877) == 0.0f), 0.0f, v7881);
                                            float v7884 = -asfloat(v1539.z);
                                            float v7885 = mad(v7883, v7571, v7884);
                                            v7888 = asuint(v7885);
                                        }
                                        else
                                        {
                                            // 7868
                                            uint v7869 = (880u + v1808);
                                            uint v7873 = raw_load(min(select(v1796, HEAP_VIEW_SLOT, v1792), NULL_SLOT), min(select((v7869 < v1808), 880u, v7869), 0x7fffffc0u));
                                            v7888 = v7873;
                                        }
                                    }
                                    // 7887
                                    float v7893 = sub_(asfloat(v1539.z), v7836);
                                    uint v7894 = select(or((asfloat(0xc47a0000u) < asfloat(v7888)), (asfloat(0xc47a0000u) > asfloat(v7888))), v7888, select(v1603, v1570.x, v1558.w));
                                    float v7896 = add_(v7893, asfloat(v7894));
                                    float v7898 = max(v7896, 0.0f);
                                    float v7901 = select(((asuint(v7896) & 0x7fffffffu) == 0u), 0.0f, v7898);
                                    float v7902 = max(v7901, 0.0001f);
                                    float v7908 = asfloat((asuint(v7901) & 0x38d1b717u));
                                    float v7909 = select((((asuint(v7901) | 0x38d1b717u) & 0x7fffffffu) == 0u), v7908, v7902);
                                    v7911 = v7909;
                                }
                                else
                                {
                                    v7911 = 0.0f;
                                }
                                // 7910
                                if ((v7738 & 128u) == 0u)
                                {
                                    // 7949
                                    if ((v7738 & 9216u) == 0u)
                                    {
                                        // 8315
                                        if ((v7738 & 5u) != 5u)
                                        {
                                            // 8318
                                            if ((v7738 & 32769u) != 32769u)
                                            {
                                                // 8321
                                                if ((v7738 & 3u) != 3u)
                                                {
                                                    // 8325
                                                    if ((v7738 & 4097u) != 4097u)
                                                    {
                                                        // 8328
                                                        if ((v7738 & 12u) != 12u)
                                                        {
                                                            // 8331
                                                            if ((v7738 & 10u) != 10u)
                                                            {
                                                                // 8338
                                                                if ((v7738 & 32832u) == 32832u)
                                                                {
                                                                    v8398 = 0u;
                                                                    v8399 = v7738;
                                                                }
                                                                else
                                                                {
                                                                    // 8341
                                                                    if ((v7738 & 4096u) == 0u)
                                                                    {
                                                                        // 8360
                                                                        if ((v7738 & 16u) == 0u)
                                                                        {
                                                                            // 8377
                                                                            if ((v7738 & 16896u) != 0u)
                                                                            {
                                                                                v8391 = 0u;
                                                                                v8392 = v7738;
                                                                            }
                                                                            else
                                                                            {
                                                                                // 8380
                                                                                if ((v7738 & 1u) == 0u)
                                                                                {
                                                                                    // 8383
                                                                                    bool v8387 = and((v7738 != 0u), (0.0f < v7593.w));
                                                                                    uint v8388 = select(v8387, (v7738 | 16u), v7738);
                                                                                    uint v8389 = select(v8387, asuint(v7593.w), 0u);
                                                                                    v8391 = v8389;
                                                                                    v8392 = v8388;
                                                                                }
                                                                                else
                                                                                {
                                                                                    v8391 = 0u;
                                                                                    v8392 = v7738;
                                                                                }
                                                                            }
                                                                            // 8390
                                                                            uint v8393 = WaveReadLaneFirst(v8392);
                                                                            v8395 = v8393;
                                                                            v8396 = v8391;
                                                                        }
                                                                        else
                                                                        {
                                                                            // 8363
                                                                            if (v7612 != 27u)
                                                                            {
                                                                                v8376 = asuint(v7593.w);
                                                                            }
                                                                            else
                                                                            {
                                                                                // 8365
                                                                                float v8366 = mul_(255.0f, v7593.w);
                                                                                uint v8368 = WaveReadLaneFirst(((uint)v8366));
                                                                                float v8372 = (float)(((v8368 >> 4u) & 15u) & 255u);
                                                                                float v8373 = mul_(0.06666667f, v8372);
                                                                                v8376 = asuint(v8373);
                                                                            }
                                                                            // 8375
                                                                            v8395 = v7738;
                                                                            v8396 = v8376;
                                                                        }
                                                                    }
                                                                    else
                                                                    {
                                                                        // 8344
                                                                        if (or(((v7738 & 16u) == 0u), ((v7738 & 0x00020000u) == 0u)))
                                                                        {
                                                                            v8395 = v7738;
                                                                            v8396 = 0u;
                                                                        }
                                                                        else
                                                                        {
                                                                            // 8350
                                                                            float v8351 = mul_(255.0f, v7593.w);
                                                                            uint v8353 = WaveReadLaneFirst(((uint)v8351));
                                                                            float v8357 = (float)(((v8353 >> 4u) & 15u) & 255u);
                                                                            float v8358 = mul_(0.06666667f, v8357);
                                                                            v8395 = v7738;
                                                                            v8396 = asuint(v8358);
                                                                        }
                                                                    }
                                                                    // 8394
                                                                    v8398 = v8396;
                                                                    v8399 = v8395;
                                                                }
                                                                // 8397
                                                                v8401 = v8399;
                                                                v8402 = v8398;
                                                            }
                                                            else
                                                            {
                                                                // 8334
                                                                uint v8337 = select((0.0f < v7593.w), (v7738 | 16u), v7738);
                                                                v8401 = v8337;
                                                                v8402 = asuint(v7593.w);
                                                            }
                                                        }
                                                        else
                                                        {
                                                            // 8334
                                                            uint v8337 = select((0.0f < v7593.w), (v7738 | 16u), v7738);
                                                            v8401 = v8337;
                                                            v8402 = asuint(v7593.w);
                                                        }
                                                    }
                                                    else
                                                    {
                                                        v8401 = v7738;
                                                        v8402 = 0u;
                                                    }
                                                }
                                                else
                                                {
                                                    // 8324
                                                    v8401 = v7738;
                                                    v8402 = 0u;
                                                }
                                            }
                                            else
                                            {
                                                // 8324
                                                v8401 = v7738;
                                                v8402 = 0u;
                                            }
                                            // 8400
                                            v8404 = v7666;
                                            v8405 = v7663;
                                            v8406 = v7661;
                                            v8407 = asuint(v7663);
                                            v8408 = v8401;
                                            v8409 = v8402;
                                            v8410 = asuint(v7739);
                                            v8411 = asuint(v7661);
                                            v8412 = asuint(v7666);
                                        }
                                        else
                                        {
                                            v8404 = v7666;
                                            v8405 = v7663;
                                            v8406 = v7661;
                                            v8407 = asuint(v7663);
                                            v8408 = v7738;
                                            v8409 = 0u;
                                            v8410 = asuint(v7739);
                                            v8411 = asuint(v7661);
                                            v8412 = asuint(v7666);
                                        }
                                    }
                                    else
                                    {
                                        // 7952
                                        float v7953 = mul_(asfloat(v1132.x), v7555);
                                        float v7954 = add_(v7953, v7554);
                                        uint v7956 = WaveReadLaneFirst(((uint)v7954));
                                        uint v7965 = T252.Load(min((((v4.x + 384u) >> 5u) << 2u), 0x7fffffc0u));
                                        float4 v7972 = buf_load(min(v7965, NULL_SLOT), min((v7956 >> 5u), 134217727u));
                                        uint v7975 = WaveReadLaneFirst(asuint(v7972.x));
                                        uint v7976 = ((1u << ((v7956 & 31u) & 31u)) & v7975);
                                        bool v7977 = (v7976 != 0u);
                                        uint v7979 = select(v7977, asuint(v7666), 0u);
                                        uint v7980 = select(v7977, asuint(v7663), 0x3f800000u);
                                        uint v7981 = select(v7977, asuint(v7661), 0u);
                                        if ((v7738 & 8192u) == 0u)
                                        {
                                            // 8027
                                            if ((v7738 & 1024u) == 0u)
                                            {
                                                v8233 = v7738;
                                                v8234 = 0u;
                                                v8235 = v7666;
                                                v8236 = v7661;
                                                v8237 = asuint(v7739);
                                                v8238 = v7663;
                                                v8239 = v7980;
                                                v8240 = v7979;
                                                v8241 = v7981;
                                            }
                                            else
                                            {
                                                // 8030
                                                float v8031 = mul_(255.0f, v7603.x);
                                                float v8032 = mul_(255.0f, v7598.x);
                                                float v8034 = sub_(1.0f, v7593.w);
                                                uint v8038 = WaveReadLaneFirst(((uint)v8031));
                                                float v8039 = mul_(255.0f, v7603.y);
                                                uint v8040 = WaveReadLaneFirst(((uint)v8032));
                                                uint v8042 = WaveReadLaneFirst(((uint)v8039));
                                                uint v8045 = (((v8042 << 8u) & 1792u) | v8038);
                                                if (or((2047u == v8045), !(1.0f > v7603.z)))
                                                {
                                                    v8202 = v7666;
                                                    v8203 = v7661;
                                                    v8204 = v7663;
                                                }
                                                else
                                                {
                                                    // 8048
                                                    float v8049 = mul_(asfloat(v1593.w), v7593.z);
                                                    float v8050 = mul_(asfloat(v1593.w), v7593.y);
                                                    uint v8055 = T252.Load(min((((v4.x + 1696u) >> 5u) << 2u), 0x7fffffc0u));
                                                    float4 v8063 = tex_level(min(v8055, NULL_SLOT), s0, float2(v8050, v8049), 0.0f);
                                                    uint v8066 = (v8045 << 5u);
                                                    uint v8067 = (v8066 | 12u);
                                                    uint v8072 = T252.Load(min((((v4.x + 1280u) >> 5u) << 2u), 0x7fffffc0u));
                                                    bool v8076 = ((v8072 >> 31u) != 0u);
                                                    uint v8085 = T253.Load(min((min(v8072, 2097151u) << 2u), 0x7fffffc0u));
                                                    uint v8088 = select(v8076, (v8072 << 4u), v8085);
                                                    uint v8089 = (v8067 + v8088);
                                                    uint4 v8093 = raw_load4(min(select(v8076, HEAP_VIEW_SLOT, v8072), NULL_SLOT), min(select((v8089 < v8088), v8067, v8089), 0x7fffffc0u));
                                                    uint v8097 = (v8066 + v8088);
                                                    uint4 v8101 = raw_load4(min(select(v8076, HEAP_VIEW_SLOT, v8072), NULL_SLOT), min(select((v8097 < v8088), v8066, v8097), 0x7fffffc0u));
                                                    float v8105 = mul_(asfloat(v8101.y), asfloat(v8093.y));
                                                    float v8106 = mul_(asfloat(v8101.x), asfloat(v8093.z));
                                                    float v8107 = mul_(asfloat(v8101.z), asfloat(v8093.y));
                                                    float v8108 = mul_(asfloat(v8101.y), asfloat(v8093.x));
                                                    float v8109 = mul_(asfloat(v8101.x), asfloat(v8093.x));
                                                    float v8110 = add_(v8109, v8105);
                                                    float v8111 = -v8106;
                                                    float v8112 = mul_(asfloat(v8101.z), asfloat(v8093.x));
                                                    float v8113 = add_(v8112, v8111);
                                                    float v8115 = -v8107;
                                                    float v8116 = mul_(asfloat(v8101.y), asfloat(v8093.z));
                                                    float v8117 = add_(v8116, v8115);
                                                    float v8119 = mul_(asfloat(v8101.z), asfloat(v8093.z));
                                                    float v8120 = add_(v8119, v8110);
                                                    float v8121 = -asfloat(v8093.y);
                                                    float v8122 = mul_(v8121, v8120);
                                                    float v8123 = add_(v8122, asfloat(v8101.y));
                                                    float v8125 = -asfloat(v8093.x);
                                                    float v8126 = mul_(v8125, v8120);
                                                    float v8127 = add_(v8126, asfloat(v8101.x));
                                                    uint v8129 = WaveReadLaneFirst(asuint(v8113));
                                                    float v8130 = -v8108;
                                                    float v8131 = mul_(asfloat(v8101.x), asfloat(v8093.y));
                                                    float v8132 = add_(v8131, v8130);
                                                    float v8134 = -asfloat(v8093.z);
                                                    float v8135 = mul_(v8134, v8120);
                                                    float v8136 = add_(v8135, asfloat(v8101.z));
                                                    uint v8138 = WaveReadLaneFirst(asuint(v8123));
                                                    uint v8139 = WaveReadLaneFirst(asuint(v8117));
                                                    float v8141 = mul_(asfloat(v8129), asfloat(v8129));
                                                    uint v8142 = WaveReadLaneFirst(asuint(v8127));
                                                    uint v8143 = WaveReadLaneFirst(asuint(v8132));
                                                    float v8145 = mul_(asfloat(v8138), asfloat(v8138));
                                                    uint v8146 = WaveReadLaneFirst(asuint(v8136));
                                                    float v8148 = mul_(asfloat(v8139), asfloat(v8139));
                                                    float v8149 = add_(v8148, v8141);
                                                    float v8151 = mul_(asfloat(v8142), asfloat(v8142));
                                                    float v8152 = add_(v8151, v8145);
                                                    float v8154 = mul_(asfloat(v8143), asfloat(v8143));
                                                    float v8155 = add_(v8154, v8149);
                                                    float v8157 = mul_(asfloat(v8146), asfloat(v8146));
                                                    float v8158 = add_(v8157, v8152);
                                                    float v8159 = rsqrt(v8155);
                                                    float v8160 = mul_(asfloat(v8129), v8159);
                                                    float v8161 = mul_(asfloat(v8139), v8159);
                                                    float v8162 = rsqrt(v8158);
                                                    float v8163 = mul_(asfloat(v8138), v8162);
                                                    float v8165 = mul_(asfloat(v8143), v8159);
                                                    float v8166 = mul_(asfloat(v8142), v8162);
                                                    uint v8167 = WaveReadLaneFirst(asuint(v8163));
                                                    float v8168 = sub_(1.0f, v7603.z);
                                                    float v8169 = mul_(asfloat(v8146), v8162);
                                                    float v8170 = mul_(v8063.y, 2.0f);
                                                    float v8171 = add_(v8170, -1.0f);
                                                    float v8172 = mul_(v8063.x, 2.0f);
                                                    float v8173 = add_(v8172, -1.0f);
                                                    float v8174 = mul_(asfloat(v1593.z), v8171);
                                                    float v8175 = mul_(asfloat(v1593.z), v8173);
                                                    float v8176 = mul_(v8160, v8174);
                                                    float v8177 = mul_(v8161, v8174);
                                                    float v8178 = mul_(v8165, v8174);
                                                    float v8180 = mul_(asfloat(v8167), v8175);
                                                    float v8181 = add_(v8180, v8176);
                                                    float v8182 = mul_(v8166, v8175);
                                                    float v8183 = add_(v8182, v8177);
                                                    float v8184 = mul_(v8169, v8175);
                                                    float v8185 = add_(v8184, v8178);
                                                    float v8186 = mul_(v8168, v8181);
                                                    float v8187 = add_(v8186, v7661);
                                                    float v8188 = mul_(v8168, v8183);
                                                    float v8189 = add_(v8188, v7666);
                                                    float v8190 = mul_(v8168, v8185);
                                                    float v8191 = add_(v8190, v7663);
                                                    float v8192 = mul_(v8187, v8187);
                                                    float v8193 = mul_(v8189, v8189);
                                                    float v8194 = add_(v8193, v8192);
                                                    float v8195 = mul_(v8191, v8191);
                                                    float v8196 = add_(v8195, v8194);
                                                    float v8197 = rsqrt(v8196);
                                                    float v8198 = mul_(v8197, v8187);
                                                    float v8199 = mul_(v8197, v8191);
                                                    float v8200 = mul_(v8197, v8189);
                                                    v8202 = v8200;
                                                    v8203 = v8198;
                                                    v8204 = v8199;
                                                }
                                                // 8201
                                                float v8205 = select(v7977, v7661, 0.0f);
                                                float v8206 = sub_(v8205, v8203);
                                                float v8207 = select(v7977, v7666, 0.0f);
                                                float v8208 = sub_(v8207, v8202);
                                                float v8209 = select(v7977, v7663, 1.0f);
                                                float v8210 = sub_(v8209, v8204);
                                                uint v8212 = ((v8040 >> 6u) & 1u);
                                                uint v8213 = (v7738 | 1u);
                                                float v8214 = mul_(nil, v8206);
                                                float v8215 = add_(v8214, v8203);
                                                float v8216 = mul_(nil, v8208);
                                                float v8217 = add_(v8216, v8202);
                                                float v8218 = mul_(nil, v8210);
                                                float v8219 = add_(v8218, v8204);
                                                float v8220 = mul_(v8215, v8215);
                                                float v8221 = mul_(v8217, v8217);
                                                float v8222 = add_(v8221, v8220);
                                                float v8223 = mul_(v8219, v8219);
                                                float v8224 = add_(v8223, v8222);
                                                float v8225 = rsqrt(v8224);
                                                float v8226 = mul_(v8217, v8225);
                                                float v8228 = mul_(v8215, v8225);
                                                float v8230 = mul_(v8219, v8225);
                                                v8233 = v8213;
                                                v8234 = v8212;
                                                v8235 = v8202;
                                                v8236 = v8203;
                                                v8237 = asuint(v8034);
                                                v8238 = v8204;
                                                v8239 = asuint(v8230);
                                                v8240 = asuint(v8226);
                                                v8241 = asuint(v8228);
                                            }
                                            // 8232
                                            uint v8242 = WaveReadLaneFirst(v8234);
                                            uint v8243 = WaveReadLaneFirst(v8233);
                                            v8245 = v8243;
                                            v8246 = v8242;
                                            v8247 = v8235;
                                            v8248 = v8236;
                                            v8249 = 0u;
                                            v8250 = v8237;
                                            v8251 = v8238;
                                            v8252 = v8239;
                                            v8253 = v8240;
                                            v8254 = v8241;
                                        }
                                        else
                                        {
                                            // 7983
                                            float v7984 = mul_(255.0f, v7603.x);
                                            uint v7986 = WaveReadLaneFirst(((uint)v7984));
                                            if ((v7976 | (v7986 & 128u)) == 0u)
                                            {
                                                v7997 = 0u;
                                            }
                                            else
                                            {
                                                // 7990
                                                float v7991 = mul_(255.0f, v7598.x);
                                                uint v7993 = WaveReadLaneFirst(((uint)v7991));
                                                uint v7995 = ((v7993 >> 6u) & 1u);
                                                v7997 = v7995;
                                            }
                                            // 7996
                                            float v7998 = sub_(1.0f, v7593.w);
                                            uint v8000 = (v7738 | 16u);
                                            if (v7977)
                                            {
                                                // 8001
                                                float v8002 = sub_(v7661, v7661);
                                                float v8003 = sub_(v7666, v7666);
                                                float v8004 = sub_(v7663, v7663);
                                                float v8005 = mul_(nil, v8002);
                                                float v8006 = add_(v8005, v7661);
                                                float v8007 = mul_(nil, v8003);
                                                float v8008 = add_(v8007, v7666);
                                                float v8009 = mul_(nil, v8004);
                                                float v8010 = add_(v8009, v7663);
                                                float v8011 = mul_(v8006, v8006);
                                                float v8012 = mul_(v8008, v8008);
                                                float v8013 = add_(v8012, v8011);
                                                float v8014 = mul_(v8010, v8010);
                                                float v8015 = add_(v8014, v8013);
                                                float v8016 = rsqrt(v8015);
                                                float v8017 = mul_(v8008, v8016);
                                                float v8019 = mul_(v8006, v8016);
                                                float v8021 = mul_(v8010, v8016);
                                                v8024 = asuint(v8019);
                                                v8025 = asuint(v8021);
                                                v8026 = asuint(v8017);
                                            }
                                            else
                                            {
                                                v8024 = 0u;
                                                v8025 = 0x3f800000u;
                                                v8026 = 0u;
                                            }
                                            // 8023
                                            v8245 = v8000;
                                            v8246 = v7997;
                                            v8247 = v7666;
                                            v8248 = v7661;
                                            v8249 = asuint(v7603.w);
                                            v8250 = asuint(v7998);
                                            v8251 = v7663;
                                            v8252 = v8025;
                                            v8253 = v8026;
                                            v8254 = v8024;
                                        }
                                        // 8244
                                        uint v8255 = (v8245 & 1024u);
                                        if ((v8255 | v7976) == 0u)
                                        {
                                            v8308 = asuint(v7666);
                                            v8309 = asuint(v7663);
                                            v8310 = asuint(v7661);
                                            v8311 = v8247;
                                            v8312 = v8248;
                                            v8313 = v8250;
                                            v8314 = v8251;
                                        }
                                        else
                                        {
                                            // 8259
                                            float v8260 = sub_(1.0f, v7593.w);
                                            uint v8263 = select((v8255 != 0u), asuint(v8260), v8250);
                                            if (v8246 == 0u)
                                            {
                                                v8308 = asuint(v7666);
                                                v8309 = asuint(v7663);
                                                v8310 = asuint(v7661);
                                                v8311 = v8247;
                                                v8312 = v8248;
                                                v8313 = v8263;
                                                v8314 = v8251;
                                            }
                                            else
                                            {
                                                // 8264
                                                float v8266 = sub_(asfloat(v8254), v7661);
                                                float v8267 = sub_(asfloat(v8254), v8248);
                                                float v8269 = sub_(asfloat(v8253), v7666);
                                                float v8271 = sub_(asfloat(v8252), v7663);
                                                float v8272 = mul_(nil, v8266);
                                                float v8273 = add_(v8272, v7661);
                                                float v8274 = sub_(asfloat(v8253), v8247);
                                                float v8275 = mul_(nil, v8267);
                                                float v8276 = add_(v8275, v8248);
                                                float v8277 = sub_(asfloat(v8252), v8251);
                                                float v8278 = mul_(nil, v8269);
                                                float v8279 = add_(v8278, v7666);
                                                float v8280 = mul_(v8273, v8273);
                                                float v8281 = mul_(nil, v8274);
                                                float v8282 = add_(v8281, v8247);
                                                float v8283 = mul_(v8276, v8276);
                                                float v8284 = mul_(nil, v8271);
                                                float v8285 = add_(v8284, v7663);
                                                float v8286 = mul_(nil, v8277);
                                                float v8287 = add_(v8286, v8251);
                                                float v8288 = mul_(v8279, v8279);
                                                float v8289 = add_(v8288, v8280);
                                                float v8290 = mul_(v8282, v8282);
                                                float v8291 = add_(v8290, v8283);
                                                float v8292 = mul_(v8285, v8285);
                                                float v8293 = add_(v8292, v8289);
                                                float v8294 = mul_(v8287, v8287);
                                                float v8295 = add_(v8294, v8291);
                                                float v8296 = rsqrt(v8293);
                                                float v8297 = rsqrt(v8295);
                                                float v8298 = mul_(v8279, v8296);
                                                float v8300 = mul_(v8273, v8296);
                                                float v8302 = mul_(v8285, v8296);
                                                float v8304 = mul_(v8282, v8297);
                                                float v8305 = mul_(v8276, v8297);
                                                float v8306 = mul_(v8287, v8297);
                                                v8308 = asuint(v8298);
                                                v8309 = asuint(v8302);
                                                v8310 = asuint(v8300);
                                                v8311 = v8304;
                                                v8312 = v8305;
                                                v8313 = v8263;
                                                v8314 = v8306;
                                            }
                                        }
                                        // 8307
                                        v8404 = v8311;
                                        v8405 = v8314;
                                        v8406 = v8312;
                                        v8407 = v8309;
                                        v8408 = v8245;
                                        v8409 = v8249;
                                        v8410 = v8313;
                                        v8411 = v8310;
                                        v8412 = v8308;
                                    }
                                    // 8403
                                    uint v8413 = WaveReadLaneFirst(v8408);
                                    v8415 = v8413;
                                    v8416 = v8412;
                                    v8417 = v8407;
                                    v8418 = v8411;
                                    v8419 = v8404;
                                    v8420 = v8405;
                                    v8421 = v8409;
                                    v8422 = v8406;
                                    v8423 = 0x3f800000u;
                                    v8424 = 0u;
                                    v8425 = v8410;
                                    v8426 = 0u;
                                }
                                else
                                {
                                    // 7914
                                    float v7915 = mul_(v7603.z, 2.0f);
                                    float v7916 = add_(v7915, -1.0f);
                                    float v7917 = mul_(v7603.w, 2.0f);
                                    float v7918 = add_(v7917, -1.0f);
                                    float v7919 = abs(v7916);
                                    float v7920 = sub_(1.0f, v7919);
                                    float v7922 = abs(v7918);
                                    float v7923 = sub_(v7920, v7922);
                                    float v7924 = -v7923;
                                    float v7925 = max(v7924, v7924);
                                    float v7929 = select(((asuint(v7924) & 0x7fffffffu) == 0u), v7924, v7925);
                                    float v7930 = saturate(v7929);
                                    float v7931 = -v7930;
                                    float v7932 = select((0.0f <= v7916), v7931, v7930);
                                    float v7934 = add_(v7916, v7932);
                                    float v7935 = select((0.0f <= v7918), v7931, v7930);
                                    float v7936 = add_(v7918, v7935);
                                    float v7937 = mul_(v7936, v7936);
                                    float v7938 = mul_(v7934, v7934);
                                    float v7939 = add_(v7938, v7937);
                                    float v7940 = mul_(v7923, v7923);
                                    float v7941 = add_(v7940, v7939);
                                    float v7942 = rsqrt(v7941);
                                    float v7943 = mul_(v7934, v7942);
                                    float v7945 = mul_(v7936, v7942);
                                    float v7947 = mul_(v7923, v7942);
                                    v8415 = v7738;
                                    v8416 = asuint(v7666);
                                    v8417 = asuint(v7663);
                                    v8418 = asuint(v7661);
                                    v8419 = v7666;
                                    v8420 = v7663;
                                    v8421 = asuint(v7593.w);
                                    v8422 = v7661;
                                    v8423 = asuint(v7947);
                                    v8424 = asuint(v7945);
                                    v8425 = asuint(v7739);
                                    v8426 = asuint(v7943);
                                }
                                // 8414
                                float v8430 = mul_(asfloat(v8425), asfloat(v8421));
                                float v8431 = saturate(v8430);
                                uint v8435 = (v7588 & 7u);
                                bool v8439 = or((v8435 == 5u), ((v8415 & 128u) == 0u));
                                bool v8449 = ((1u & (v8415 >> 7u)) == 1u);
                                uint v8452 = select(v8449, v8426, 0u);
                                uint v8455 = select(((v8415 & 160u) == 0u), select(((1u & (v8415 >> 4u)) == 1u), asuint(v8431), 0u), v8421);
                                uint v8456 = select(v8449, v8423, 0u);
                                uint v8458 = select(v8449, v8424, 0u);
                                uint v8460 = select(and(((1u & (v8415 >> 10u)) == 1u), (1.0f > asfloat(v8425))), (v8415 & 0xfffff7ffu), v8415);
                                uint v8461 = WaveReadLaneFirst(v8460);
                                bool v8463 = ((v8461 & 128u) == 0u);
                                uint v8464 = select(v8463, select(v8439, v8416, v8426), v8452);
                                uint v8465 = select(v8463, select(v8439, v8417, v8423), v8456);
                                uint v8466 = select(v8463, select(v8439, v8418, v8424), v8458);
                                if (or(v8463, (v8435 != 5u)))
                                {
                                    v8491 = v8464;
                                    v8492 = v8465;
                                    v8493 = v8466;
                                }
                                else
                                {
                                    // 8468
                                    float v8470 = mul_(0.99f, v8422);
                                    float v8471 = add_(v8470, asfloat(v8458));
                                    float v8473 = mul_(0.99f, v8419);
                                    float v8474 = add_(v8473, asfloat(v8452));
                                    float v8476 = mul_(0.99f, v8420);
                                    float v8477 = add_(v8476, asfloat(v8456));
                                    float v8478 = mul_(v8471, v8471);
                                    float v8479 = mul_(v8474, v8474);
                                    float v8480 = add_(v8479, v8478);
                                    float v8481 = mul_(v8477, v8477);
                                    float v8482 = add_(v8481, v8480);
                                    float v8483 = rsqrt(v8482);
                                    float v8484 = mul_(v8474, v8483);
                                    float v8486 = mul_(v8471, v8483);
                                    float v8488 = mul_(v8477, v8483);
                                    v8491 = asuint(v8484);
                                    v8492 = asuint(v8488);
                                    v8493 = asuint(v8486);
                                }
                                // 8490
                                bool v8494 = (0.0f != v7572.x);
                                bool v8495 = (v8435 == 2u);
                                bool v8496 = (65535u == v7741);
                                uint v8497 = select(v8494, asuint(v7826), 0xbf800000u);
                                if (or(v8496, v8495))
                                {
                                    v8567 = v7588;
                                }
                                else
                                {
                                    // 8499
                                    uint v8502 = ((v7741 * 48u) | 12u);
                                    uint v8508 = T252.Load(min((((v4.x + 1568u) >> 5u) << 2u), 0x7fffffc0u));
                                    bool v8512 = ((v8508 >> 31u) != 0u);
                                    uint v8521 = T253.Load(min((min(v8508, 2097151u) << 2u), 0x7fffffc0u));
                                    uint v8524 = select(v8512, (v8508 << 4u), v8521);
                                    uint v8525 = (v8502 + v8524);
                                    uint v8529 = raw_load(min(select(v8512, HEAP_VIEW_SLOT, v8508), NULL_SLOT), min(select((v8525 < v8524), v8502, v8525), 0x7fffffc0u));
                                    uint v8534 = (((v8529 >> 16u) << 5u) | 24u);
                                    uint v8539 = T252.Load(min((((v4.x + 256u) >> 5u) << 2u), 0x7fffffc0u));
                                    bool v8543 = ((v8539 >> 31u) != 0u);
                                    uint v8552 = T253.Load(min((min(v8539, 2097151u) << 2u), 0x7fffffc0u));
                                    uint v8555 = select(v8543, (v8539 << 4u), v8552);
                                    uint v8556 = (v8534 + v8555);
                                    uint v8560 = raw_load(min(select(v8543, HEAP_VIEW_SLOT, v8539), NULL_SLOT), min(select((v8556 < v8555), v8534, v8556), 0x7fffffc0u));
                                    uint v8565 = select(((v8560 & 0x00040000u) == 0u), v7588, ((v7588 & 0xfffffff8u) | 2u));
                                    v8567 = v8565;
                                }
                                // 8566
                                v8568 = (0.0f < v7821);
                                uint v8576 = WaveReadLaneFirst(select(v8568, 16u, 0u));
                                if ((v8461 & 0x00040000u) != 0u)
                                {
                                    v8606 = 1u;
                                }
                                else
                                {
                                    // 8577
                                    if ((v8461 & 16u) == 0u)
                                    {
                                        v8606 = 0u;
                                    }
                                    else
                                    {
                                        // 8580
                                        if (or(v8495, or((v8435 == 4u), ((v7588 & 3u) == 1u))))
                                        {
                                            v8602 = 0u;
                                        }
                                        else
                                        {
                                            // 8586
                                            uint v8587 = (2012u + v310);
                                            uint v8591 = raw_load(min(select(v298, HEAP_VIEW_SLOT, v294), NULL_SLOT), min(select((v8587 < v310), 2012u, v8587), 0x7fffffc0u));
                                            if (asfloat(v8591) < asfloat(v8455))
                                            {
                                                v8602 = 0xffffffffu;
                                            }
                                            else
                                            {
                                                // 8595
                                                uint v8600 = select(and(((v7588 & 23u) == 3u), (0.0f < asfloat(v8455))), 0xffffffffu, 0u);
                                                v8602 = v8600;
                                            }
                                        }
                                        // 8601
                                        if (0xffffffffu == v8602)
                                        {
                                            v8606 = 1u;
                                        }
                                        else
                                        {
                                            // 8604
                                            v8606 = 0u;
                                        }
                                    }
                                }
                                // 8605
                                if (0u != v8606)
                                {
                                    // 8608
                                    if (v8496)
                                    {
                                        v8674 = 0u;
                                    }
                                    else
                                    {
                                        // 8609
                                        uint v8611 = ((v7741 * 48u) | 12u);
                                        uint v8616 = T252.Load(min((((v4.x + 1568u) >> 5u) << 2u), 0x7fffffc0u));
                                        bool v8620 = ((v8616 >> 31u) != 0u);
                                        uint v8629 = T253.Load(min((min(v8616, 2097151u) << 2u), 0x7fffffc0u));
                                        uint v8632 = select(v8620, (v8616 << 4u), v8629);
                                        uint v8633 = (v8611 + v8632);
                                        uint v8637 = raw_load(min(select(v8620, HEAP_VIEW_SLOT, v8616), NULL_SLOT), min(select((v8633 < v8632), v8611, v8633), 0x7fffffc0u));
                                        uint v8642 = (((v8637 >> 16u) << 5u) | 24u);
                                        uint v8647 = T252.Load(min((((v4.x + 256u) >> 5u) << 2u), 0x7fffffc0u));
                                        bool v8651 = ((v8647 >> 31u) != 0u);
                                        uint v8660 = T253.Load(min((min(v8647, 2097151u) << 2u), 0x7fffffc0u));
                                        uint v8663 = select(v8651, (v8647 << 4u), v8660);
                                        uint v8664 = (v8642 + v8663);
                                        uint v8668 = raw_load(min(select(v8651, HEAP_VIEW_SLOT, v8647), NULL_SLOT), min(select((v8664 < v8663), v8642, v8664), 0x7fffffc0u));
                                        uint v8672 = ((v8668 >> 20u) & 1u);
                                        v8674 = v8672;
                                    }
                                    // 8673
                                    uint v8676 = ((v8674 | v8576) ^ 1u);
                                    v8678 = v8676;
                                }
                                else
                                {
                                    v8678 = v8576;
                                }
                                // 8677
                                uint v8679 = WaveReadLaneFirst(v8678);
                                float v8682 = select(v8494, v7826, -1.0f);
                                uint v8688 = WaveReadLaneFirst(select((0.0f < v7911), select(v1611, (v8679 | 2u), v8679), v8679));
                                if (!(0.0f <= v8682))
                                {
                                    v8794 = v8497;
                                }
                                else
                                {
                                    // 8689
                                    if (v315.z > 16u)
                                    {
                                        // 8710
                                        if (or(v1604, v1600))
                                        {
                                            v8790 = 0u;
                                        }
                                        else
                                        {
                                            // 8712
                                            uint v8714 = ((asuint(v1139) & 0x007fffffu) | 0x00800000u);
                                            float v8723 = asfloat((asuint(v1236) & 0x7fffffffu));
                                            float v8725 = asfloat((asuint(v1139) & 0x7f800000u));
                                            float v8726 = mul_(v8723, v8725);
                                            float v8727 = mul_(v8726, asfloat(0x34000000u));
                                            float v8728 = (float)(int)(v8714 * ((asuint(v1236) & 0x007fffffu) | 0x00800000u));
                                            float v8729 = mul_(v8728, v8727);
                                            float v8730 = round(v8729);
                                            uint v8732 = (asuint(v1236) - ((uint)(int)v8730));
                                            uint v8736 = ((v8714 * ((v8732 & 0x007fffffu) | 0x00800000u)) << 1u);
                                            uint v8743 = ((v8732 - select(((int)v8736 > (int)v8714), 1u, 0u)) + select(((int)v8736 < (int)(0u - v8714)), 1u, 0u));
                                            float v8745 = asfloat(select(((((asuint(v1139) >> 23u) & 255u) - 1u) <= 250u), v8743, asuint(v1236)));
                                            float v8746 = mul_(v7554, v8745);
                                            float v8747 = mul_(v7555, v8745);
                                            float v8748 = floor(v8746);
                                            float v8749 = floor(v8747);
                                            float v8750 = add_(0.5f, v8748);
                                            float v8751 = add_(0.5f, v8749);
                                            float v8752 = mul_(v8750, v1139);
                                            float v8753 = mul_(v8751, v1139);
                                            float v8754 = mul_(asfloat(v1132.z), v8752);
                                            float v8755 = mul_(asfloat(v1132.w), v8753);
                                            uint v8760 = T252.Load(min((((v4.x + 1792u) >> 5u) << 2u), 0x7fffffc0u));
                                            float4 v8768 = tex_gather(min(v8760, NULL_SLOT), s1, float2(v8754, v8755));
                                            uint v8777 = WaveReadLaneFirst(asuint(v8768.x));
                                            uint v8778 = WaveReadLaneFirst(asuint(v8768.y));
                                            uint v8779 = WaveReadLaneFirst(asuint(v8768.z));
                                            uint v8780 = WaveReadLaneFirst(asuint(v8768.w));
                                            uint v8788 = select(and((v8780 == 1u), and((v8779 == 1u), and((v8778 == 1u), (v8777 == 1u)))), 1u, 0u);
                                            v8790 = v8788;
                                        }
                                    }
                                    else
                                    {
                                        // 8691
                                        if (or(v1604, v1600))
                                        {
                                            v8790 = 0u;
                                        }
                                        else
                                        {
                                            // 8693
                                            uint v8699 = T252.Load(min((((v4.x + 1792u) >> 5u) << 2u), 0x7fffffc0u));
                                            uint4 v8705 = tex_load_u(min(v8699, NULL_SLOT), (v7552 >> 4u), v7562);
                                            uint v8707 = WaveReadLaneFirst(v8705.x);
                                            uint v8709 = select((v8707 != 0u), 1u, 0u);
                                            v8790 = v8709;
                                        }
                                    }
                                    // 8789
                                    uint v8792 = select((0u == v8790), v8497, 0xbf800000u);
                                    v8794 = v8792;
                                }
                                // 8793
                                uint v8795 = (v8688 | ((v7588 >> 1u) & 4u));
                                float v8796 = mad(asfloat(v3169), v7836, asfloat(v3160.z));
                                float v8798 = mad(asfloat(v3160.w), v7830, asfloat(v3160.x));
                                float v8800 = mad(asfloat(v3160.w), v7833, asfloat(v3160.y));
                                v8803 = 0u;
                                v8804 = 0u;
                                v8805 = asuint(v8798);
                                v8806 = asuint(v8800);
                                v8807 = asuint(v8796);
                                [loop] for (;;)
                                {
                                    // 8802
                                    float v8809 = abs(asfloat(v8805));
                                    float v8812 = abs(asfloat(v8806));
                                    float v8815 = abs(asfloat(v8807));
                                    if (and((v8815 <= 1.0f), and((v8812 <= 1.0f), (v8809 <= 1.0f))))
                                    {
                                        v8834 = 0u;
                                    }
                                    else
                                    {
                                        // 8822
                                        uint v8823 = (1836u + v310);
                                        uint v8827 = raw_load(min(select(v298, HEAP_VIEW_SLOT, v294), NULL_SLOT), min(select((v8823 < v310), 1836u, v8823), 0x7fffffc0u));
                                        uint v8832 = select(((v8827 + 0xffffffffu) > v8804), 0xffffffffu, 0u);
                                        v8834 = v8832;
                                    }
                                    // 8833
                                    uint v8836 = (v8803 + 1u);
                                    if (!(and((0xffffffffu == v8834), (v8836 < 4096u))))
                                    {
                                        break;
                                    }
                                    // 13308
                                    uint v13309 = (1u + v8804);
                                    uint v13310 = (v13309 << 4u);
                                    uint v13313 = WaveReadLaneFirst((1200u + v13310));
                                    uint v13314 = (v13313 + v310);
                                    uint4 v13318 = raw_load4(min(select(v298, HEAP_VIEW_SLOT, v294), NULL_SLOT), min(select((v13314 < v310), v13313, v13314), 0x7fffffc0u));
                                    uint v13323 = WaveReadLaneFirst((1292u + v13310));
                                    uint v13324 = (v13323 + v310);
                                    uint v13328 = raw_load(min(select(v298, HEAP_VIEW_SLOT, v294), NULL_SLOT), min(select((v13324 < v310), v13323, v13324), 0x7fffffc0u));
                                    float v13330 = mad(asfloat(v13318.w), v7833, asfloat(v13318.y));
                                    float v13332 = mad(asfloat(v13328), v7836, asfloat(v13318.z));
                                    float v13334 = mad(asfloat(v13318.w), v7830, asfloat(v13318.x));
                                    v8803 = v8836;
                                    v8804 = v13309;
                                    v8805 = asuint(v13334);
                                    v8806 = asuint(v13330);
                                    v8807 = asuint(v13332);
                                }
                                // 8839
                                float v8840 = asfloat((0x7fffffffu & v8805));
                                float v8842 = asfloat((0x7fffffffu & v8806));
                                float v8844 = asfloat((0x7fffffffu & v8807));
                                if (select((1.0f <= v8844), select((1.0f <= v8842), !(1.0f <= v8840), true), true))
                                {
                                    // 8849
                                    float v8850 = mad(asfloat(v8807), 0.5f, 0.5f);
                                    float v8851 = mad(asfloat(v8805), 0.5f, 0.5f);
                                    float v8852 = mad(asfloat(v8806), 0.5f, 0.5f);
                                    float v8853 = (float)v8804;
                                    uint v8854 = (1032u + v310);
                                    uint2 v8858 = raw_load2(min(select(v298, HEAP_VIEW_SLOT, v294), NULL_SLOT), min(select((v8854 < v310), 1032u, v8854), 0x7fffffc0u));
                                    float v8863 = (float)v8858.x;
                                    float v8864 = (float)v8858.y;
                                    float v8865 = mad(v8863, v8851, -0.5f);
                                    float v8866 = mad(v8863, v8852, -0.5f);
                                    float v8867 = mad(v8864, v8850, -0.5f);
                                    uint v8870 = WaveReadLaneFirst(((uint)(int)v8865));
                                    uint v8872 = WaveReadLaneFirst(((uint)(int)v8867));
                                    uint v8875 = WaveReadLaneFirst(((uint)(int)v8866));
                                    uint v8876 = WaveReadLaneFirst(((uint)v8853));
                                    bool v88499999 = cell_valid(v8870, v8875, v8872, v8876, v8858.x, v8858.y, (v4.x + 1600u), lane);
                                    if (v88499999)
                                    {
                                        // 12996
                                        uint v12997 = (v8795 | 8u);
                                        v12999 = v12997;
                                    }
                                    else
                                    {
                                        v12999 = v8795;
                                    }
                                }
                                else
                                {
                                    v12999 = v8795;
                                }
                                // 12998
                                float v13001 = max(0.0001f, asfloat(v8794));
                                float v13006 = asfloat((0x38d1b717u & v8794));
                                float v13007 = select((((0x38d1b717u | v8794) & 0x7fffffffu) == 0u), v13006, v13001);
                                float v13009 = mul_(v141, asfloat(v8493));
                                float v13010 = sub_(asfloat(v95), asfloat(v8794));
                                float v13012 = rcp_(v13007);
                                float v13014 = mul_(v140, asfloat(v8491));
                                float v13015 = add_(v13014, v13009);
                                v13016 = (0xffffffffu + v7488);
                                float v13018 = mul_(asfloat(v142), asfloat(v8492));
                                float v13019 = add_(v13018, v13015);
                                float v13020 = abs(v13010);
                                float v13021 = mul_(v13020, v13012);
                                float v13022 = saturate(v13021);
                                if (or(!(0.15f > v13022), or(!(0.7f < v13019), ((int)2u > (int)v7488))))
                                {
                                    break;
                                }
                                // 13027
                                uint v13028 = (v7487 + 1u);
                                uint v13029 = (v7486 + 1u);
                                if (!((v13029 < 4096u)))
                                {
                                    return;
                                }
                                v7486 = v13029;
                                v7487 = v13028;
                                v7488 = v13016;
                            }
                            // 13032
                            float v13037 = select((0.0f <= asfloat(v8492)), 1.0f, -1.0f);
                            float v13038 = add_(v13037, asfloat(v8492));
                            uint v13039 = select((0xffffffffu == select((1u == (1u & select(v8568, 1u, 0u))), 0xffffffffu, 0u)), (2u | (0xfffffff8u & v8567)), v8567);
                            float v13040 = mul_(v13037, asfloat(v8491));
                            bool v13041 = (v13037 == 0.0f);
                            bool v13042 = (asfloat(v8491) == 0.0f);
                            float v13043 = select(v13041, 0.0f, v13040);
                            float v13044 = rcp_(v13038);
                            float v13046 = mul_(v13044, asfloat(v8493));
                            float v13050 = select(or((v13044 == 0.0f), (asfloat(v8493) == 0.0f)), 0.0f, v13046);
                            float v13051 = mul_(v13050, asfloat(v8491));
                            float v13054 = select(or((v13050 == 0.0f), v13042), 0.0f, v13051);
                            float v13055 = -v13037;
                            float v13056 = mad(v13050, asfloat(v8493), v13055);
                            float v13057 = mul_(v13054, v13037);
                            float v13058 = select(v13041, 0.0f, v13057);
                            float v13059 = mul_(v13043, asfloat(v8491));
                            float v13062 = select(or((v13043 == 0.0f), v13042), 0.0f, v13059);
                            float v13063 = mad(v13062, v13044, -1.0f);
                            uint v13065 = (0x3c6ef35fu + (v7553 * 0x915f77f5u));
                            uint v13068 = (0x3c6ef35fu + ((v13065 * 0x915f77f5u) + (v7552 * 0x915f77f5u)));
                            uint v13072 = ((v13068 * 0x915f77f5u) + v13065);
                            uint v13074 = ((v13072 >> 16u) ^ v13072);
                            uint v13076 = ((v13074 * 0x915f77f5u) + ((v13068 >> 16u) ^ v13068));
                            uint v13079 = ((v13076 >> 16u) ^ v13076);
                            uint v13080 = ((v13076 * 0x915f77f5u) + v13074);
                            uint v13082 = ((v13080 >> 16u) ^ v13080);
                            v13084 = v13016;
                            v13085 = v8491;
                            v13086 = v8492;
                            v13087 = v8493;
                            v13088 = v8794;
                            v13089 = v7552;
                            v13090 = v7553;
                            v13091 = v13043;
                            v13092 = v13056;
                            v13093 = v13058;
                            v13094 = v13063;
                            v13095 = v13082;
                            v13096 = v12999;
                            v13097 = v13039;
                            v13098 = v13079;
                            v13099 = v13054;
                        }
                        else
                        {
                            v7484 = v7458;
                            // 7483
                            v13084 = v1615;
                            v13085 = v2802;
                            v13086 = v2803;
                            v13087 = v2804;
                            v13088 = v3154;
                            v13089 = v1758;
                            v13090 = v1759;
                            v13091 = v2822;
                            v13092 = v2848;
                            v13093 = v2846;
                            v13094 = v2854;
                            v13095 = v2934;
                            v13096 = v7484;
                            v13097 = v2935;
                            v13098 = v2928;
                            v13099 = v2840;
                        }
                    }
                    else
                    {
                        v7484 = v90003;
                        // 7483
                        v13084 = v1615;
                        v13085 = v2802;
                        v13086 = v2803;
                        v13087 = v2804;
                        v13088 = v3154;
                        v13089 = v1758;
                        v13090 = v1759;
                        v13091 = v2822;
                        v13092 = v2848;
                        v13093 = v2846;
                        v13094 = v2854;
                        v13095 = v2934;
                        v13096 = v7484;
                        v13097 = v2935;
                        v13098 = v2928;
                        v13099 = v2840;
                    }
                    // 13083
                    float v13103 = (float)((v13098 << 16u) >> 16u);
                    float v13104 = (float)(v257 ^ v13095);
                    float v13105 = mad(asfloat(0x37800000u), v13103, v284);
                    float v13106 = mul_(asfloat(0x2f800000u), v13104);
                    float v13107 = frac(v13105);
                    float v13109 = select((v13107 >= 1.0f), 0.99999994f, v13107);
                    float v13110 = trunc(v13106);
                    float v13111 = -v13110;
                    float v13112 = mad(asfloat(0x2f800000u), v13104, v13111);
                    float v13113 = sqrt(v13109);
                    float v13114 = sub_(1.0f, v13109);
                    float v13115 = round(v13112);
                    float v13116 = sub_(v13112, v13115);
                    float v13118 = select((v13112 == 0.0f), v13112, v13116);
                    float v13119 = mul_(v13118, 6.2831855f);
                    float v13120 = cos(v13119);
                    float v13121 = abs(v13118);
                    float v13123 = select((v13121 == 0.25f), 0.0f, v13120);
                    float v13124 = sin(v13119);
                    float v13126 = select((v13121 == 0.5f), 0.0f, v13124);
                    float v13127 = mul_(v13123, v13113);
                    float v13129 = select((v13123 == 0.0f), 0.0f, v13127);
                    float v13130 = sqrt(v13114);
                    float v13131 = mul_(v13126, v13113);
                    float v13133 = select((v13126 == 0.0f), 0.0f, v13131);
                    float v13134 = mul_(v13129, v13093);
                    bool v13135 = (v13129 == 0.0f);
                    float v13138 = select(or(v13135, (v13093 == 0.0f)), 0.0f, v13134);
                    float v13139 = mul_(v13129, v13094);
                    float v13142 = select(or(v13135, (v13094 == 0.0f)), 0.0f, v13139);
                    float v13143 = mul_(v13129, v13091);
                    float v13146 = select(or(v13135, (v13091 == 0.0f)), 0.0f, v13143);
                    float v13147 = mad(v13133, v13092, v13138);
                    float v13148 = mad(v13133, v13099, v13142);
                    float v13150 = mad(v13133, asfloat(v13087), v13146);
                    float v13151 = mad(v13130, asfloat(v13087), v13147);
                    float v13154 = mad(v13130, asfloat(v13085), v13148);
                    float v13157 = mad(v13130, asfloat(v13086), v13150);
                    float v13159 = abs(v13154);
                    float v13160 = abs(v13151);
                    float v13161 = max(v13159, v13160);
                    uint v13164 = (asuint(v13159) | asuint(v13160));
                    bool v13166 = ((v13164 & 0x7fffffffu) == 0u);
                    float v13168 = asfloat((asuint(v13159) & asuint(v13160)));
                    float v13169 = select(v13166, v13168, v13161);
                    float v13170 = min(v13159, v13160);
                    float v13172 = select(v13166, asfloat(v13164), v13170);
                    float v13173 = abs(v13157);
                    float v13174 = sub_(1.0f, v13173);
                    float v13177 = add_(asfloat(0x1f800000u), v13169);
                    float v13178 = sqrt(v13174);
                    float v13179 = rcp_(v13177);
                    float v13180 = mul_(v13172, v13179);
                    float v13184 = select(or((v13172 == 0.0f), (v13179 == 0.0f)), 0.0f, v13180);
                    float v13185 = mad(-0.025139097f, v13184, 0.041903883f);
                    float v13186 = mad(v13185, v13184, 0.08817707f);
                    float v13187 = mad(v13186, v13184, -0.24733374f);
                    float v13188 = mad(v13187, v13184, 0.0061572017f);
                    float v13189 = mad(v13188, v13184, 0.63622653f);
                    float v13190 = -v13189;
                    float v13191 = mad(v13190, v13184, 0.99999595f);
                    float v13192 = mad(v13189, v13184, asfloat(0x36887c4bu));
                    bool v13193 = (0.0f > v13157);
                    float v13194 = select((v13159 < v13160), v13191, v13192);
                    float v13195 = -v13194;
                    float v13196 = mad(v13178, v13195, v13178);
                    float v13198 = mul_(v13194, v13178);
                    float v13202 = select(or((v13194 == 0.0f), (v13178 == 0.0f)), 0.0f, v13198);
                    float v13204 = mad(v13195, v13178, 1.0f);
                    float v13206 = sub_(1.0f, v13196);
                    float v13212 = asfloat((select(v13193, asuint(v13204), asuint(v13196)) ^ (0x80000000u & asuint(v13154))));
                    float v13213 = mad(v13212, 0.5f, 0.5f);
                    float v13214 = asfloat((select(v13193, asuint(v13206), asuint(v13202)) ^ (0x80000000u & asuint(v13151))));
                    float v13215 = mad(v13214, 0.5f, 0.5f);
                    float v13216 = abs(v13214);
                    float v13217 = add_(v13216, -0.5f);
                    float v13218 = mul_(v13217, 0.5f);
                    bool v13219 = (0.5f < v13213);
                    bool v13221 = (0.5f < v13215);
                    float v13225 = abs(v13212);
                    float v13226 = add_(v13225, -0.5f);
                    float v13229 = mad(0.5f, v13226, v13218);
                    uint v13231 = select(and((0.5f > v13215), v13219), 3u, select(and(v13221, (0.5f > v13213)), 2u, select(and(v13221, v13219), 1u, 0u)));
                    float v13233 = mad(4095.5f, v13214, 4095.5f);
                    float v13234 = mad(4095.5f, v13212, 4095.5f);
                    bool v13240 = (0u == v13084);
                    uint v13244 = (((((uint)v13233) << 13u) | ((uint)v13234)) | (select((0.0f < v13229), (4u | v13231), v13231) << 26u));
                    uint v13254 = select(or((3u == (23u & v13097)), (3u == (7u & v13097))), 0u, v13084);
                    float v13255 = asfloat(select(or(v13240, v1487), (0x80000000u | v13244), v13244));
                    buf_store(min(v1502, NULL_SLOT), min(((v1621 << 7u) + lane), 134217727u), float4(v13255, v13255, v13255, v13255));
                    if (v248)
                    {
                        // 13257
                        float v13258 = mad(asfloat(v13085), 0.5f, 0.5f);
                        float v13259 = saturate(v13258);
                        float v13260 = mad(asfloat(v13087), 0.5f, 0.5f);
                        float v13261 = saturate(v13260);
                        float v13262 = mad(asfloat(v13086), 0.5f, 0.5f);
                        float v13263 = saturate(v13262);
                        float v13266 = mul_(255.0f, v13259);
                        float v13267 = mul_(255.0f, v13261);
                        float v13268 = mul_(255.0f, v13263);
                        float v13270 = round(v13266);
                        float v13271 = max(v13270, 0.0f);
                        float v13272 = min(v13271, 255.0f);
                        float v13275 = round(v13267);
                        float v13276 = max(v13275, 0.0f);
                        float v13277 = min(v13276, 255.0f);
                        float v13284 = round(v13268);
                        float v13285 = max(v13284, 0.0f);
                        float v13286 = min(v13285, 255.0f);
                        uint v13290 = ((((((uint)v13272) & 0xffff00ffu) | (((uint)v13277) << 8u)) & 0xff00ffffu) | (((uint)v13286) << 16u));
                        float v13293 = round(0.0f);
                        float v13294 = max(v13293, 0.0f);
                        float v13295 = min(v13294, 255.0f);
                        uint v13300 = (((v13090 << 13u) | v13089) | (select(((int)0u < (int)v13084), (32u | v13096), v13096) << 26u));
                        uint v13302 = (v1621 * 12u);
                        uint v13303 = (v13302 + v30);
                        rw_store3(min(v16, NULL_SLOT), min(select((v13303 < v30), v13302, v13303), 0x7fffffc0u), uint3(v13300, select(v13240, 0xbf800000u, v13088), (((v13290 & 0x00ffffffu) | (((uint)v13295) << 24u)) | (v13097 << 24u))));
                    }
                    // 13307
                    v13365 = v13254;
                    v13366 = asuint(v13154);
                    v13367 = asuint(v13151);
                    v13368 = v13157;
                }
                // 13364
                if (128u > v1512)
                {
                    // 13369
                    v13372 = 0u;
                    v13373 = v1512;
                    [loop] for (;;)
                    {
                        // 13371
                        uint v13375 = (32u + v13373);
                        buf_store(min(v1502, NULL_SLOT), min(((v1621 << 7u) + v13373), 134217727u), float4(asfloat(0x81ffefffu), asfloat(0x81ffefffu), asfloat(0x81ffefffu), asfloat(0x81ffefffu)));
                        uint v13378 = (v13372 + 1u);
                        if (or((127u < v13375), (v13378 >= 4096u)))
                        {
                            break;
                        }
                        v13372 = v13378;
                        v13373 = v13375;
                    }
                }
                // 13381
                uint v13382 = (v1614 + 1u);
                uint v13384 = (v1613 + 1u);
                if (or((v13382 >= v62.y), (v13384 >= 4096u)))
                {
                    break;
                }
                v1613 = v13384;
                v1614 = v13382;
                v1615 = v13365;
                v1616 = v13366;
                v1617 = v13367;
                v1618 = v13368;
            }
            // 13387
            v90021 = v13365;
            v90022 = v13366;
            v90023 = v13367;
            v90024 = v13368;
        }
        // 90020
        if ((int)1u > (int)v90021)
        {
            v13437 = v90022;
            v13438 = v90023;
            v13439 = v90024;
            // 13436
            v13441 = v246;
            v13442 = v13437;
            v13443 = v13438;
            v13444 = v13439;
        }
        else
        {
            v13392 = v90022;
            v13393 = v90023;
            v13394 = v90024;
            // 13391
            float v13395 = mad(v140, 0.5f, 0.5f);
            float v13396 = saturate(v13395);
            float v13397 = mad(v141, 0.5f, 0.5f);
            float v13398 = saturate(v13397);
            float v13399 = mad(asfloat(v142), 0.5f, 0.5f);
            float v13400 = saturate(v13399);
            float v13402 = mul_(255.0f, v13396);
            float v13403 = mul_(255.0f, v13398);
            float v13404 = mul_(255.0f, v13400);
            uint v13405 = (v246 | 32u);
            float v13407 = round(v13402);
            float v13408 = max(v13407, 0.0f);
            float v13409 = min(v13408, 255.0f);
            float v13414 = round(v13403);
            float v13415 = max(v13414, 0.0f);
            float v13416 = min(v13415, 255.0f);
            float v13421 = round(v13404);
            float v13422 = max(v13421, 0.0f);
            float v13423 = min(v13422, 255.0f);
            uint v13427 = ((((((uint)v13409) & 0xffff00ffu) | (((uint)v13416) << 8u)) & 0xff00ffffu) | (((uint)v13423) << 16u));
            float v13428 = round(0.0f);
            float v13429 = max(v13428, 0.0f);
            float v13430 = min(v13429, 255.0f);
            rw_store3(min(v16, NULL_SLOT), v37, uint3((((v105 << 13u) | v106) | (v13405 << 26u)), v95, ((v245 << 24u) | ((v13427 & 0x00ffffffu) | (((uint)v13430) << 24u)))));
            v13441 = v13405;
            v13442 = v13392;
            v13443 = v13393;
            v13444 = v13394;
        }
        // 13440
        float v13446 = (float)v1429;
        bool v13449 = (1u == (1u & v13441));
        uint4 v13452 = raw_load4(min(select(v53, HEAP_VIEW_SLOT, v49), NULL_SLOT), min((v56 + 32u), 0x7fffffc0u));
        v13456 = 1u;
        v13457 = v13442;
        v13458 = v13443;
        v13459 = v13444;
        [loop] for (;;)
        {
            // 13455
            uint v13461 = ((v13456 << 5u) + lane);
            bool v13463 = (119u < v13461);
            float v13464 = (float)(v13461 - 32u);
            bool v13465 = (v13464 < v13446);
            bool v13466 = and(v13463, v13449);
            if (select(v13465, v13466, true))
            {
                v13742 = v13457;
                v13743 = v13458;
                v13744 = v13459;
            }
            else
            {
                // 13468
                uint v13473 = ((((v13461 << 8u) >> 8u) * 0x00c083c5u) + 0x3c6ef35fu);
                uint v13475 = (0x3c6ef35fu + ((v13452.z & 0x00ffffffu) * 0x00c083c5u));
                bool v13476 = !(0u != v1002);
                if (select(v13463, select(v13449, false, v13476), v13476))
                {
                    v13554 = 0u;
                }
                else
                {
                    // 13479
                    uint v13483 = lds[((v1002 << 3u) >> 2u)];
                    uint v13489 = ((v13475 << 8u) >> 8u);
                    uint v13491 = ((((v13473 << 8u) >> 8u) * v13489) + (0x3c6ef35fu + ((v6 & 0x00ffffffu) * 0x00c083c5u)));
                    uint v13493 = ((v13491 << 8u) >> 8u);
                    uint v13495 = ((v13493 * v13489) + v13473);
                    uint v13500 = ((v13493 * ((v13495 << 8u) >> 8u)) + v13475);
                    float v13506 = mul_(asfloat(0x33800000u), asfloat(v13483));
                    float v13508 = select((asfloat(v13483) == 0.0f), 0.0f, v13506);
                    uint v13515 = ((((((v13495 >> 12u) ^ v13495) << 8u) >> 8u) * ((((v13500 >> 12u) ^ v13500) << 8u) >> 8u)) + ((v13491 >> 12u) ^ v13491));
                    float v13517 = (float)(0x00ffffffu & v13515);
                    float v13518 = mul_(v13508, v13517);
                    float v13520 = select((v13517 == 0.0f), 0.0f, v13518);
                    v13522 = 0u;
                    v13523 = 0u;
                    [loop] for (;;)
                    {
                        // 13521
                        v13525 = ((v13523 << 3u) + 8u);
                        uint v13528 = lds[(v13525 >> 2u)];
                        bool v13530 = (asfloat(v13528) > v13520);
                        uint v13531 = select(v13530, 0xffffffffu, v13528);
                        if (v13530)
                        {
                            v13539 = v13531;
                            break;
                        }
                        // 13532
                        uint v13533 = (v13523 + 1u);
                        uint v13535 = (v13522 + 1u);
                        if (or((v13533 >= v1002), (v13535 >= 4096u)))
                        {
                            v13539 = 0u;
                            break;
                        }
                        v13522 = v13535;
                        v13523 = v13533;
                    }
                    // 13538
                    bool v13540 = (0xffffffffu == v13539);
                    uint v13547 = lds[((v13525 + 4u) >> 2u)];
                    uint v13548 = select(and(v13540, select(v13463, !v13449, true)), v13547, v13525);
                    if (or(v13540, v13466))
                    {
                        // 13550
                        v13552 = v13548;
                    }
                    else
                    {
                        v13552 = 0u;
                    }
                    // 13551
                    v13554 = v13552;
                }
                // 13553
                uint v13559 = (0x3c6ef35fu + ((v105 & 0x00ffffffu) * 0x00c083c5u));
                uint v13564 = ((0x3c6ef35fu + ((v106 & 0x00ffffffu) * 0x00c083c5u)) + ((v13559 & 0x00ffffffu) * (v13475 & 0x00ffffffu)));
                uint v13566 = ((v13564 << 8u) >> 8u);
                uint v13570 = ((v13566 * ((v13473 << 8u) >> 8u)) + v13559);
                uint v13573 = ((v13570 << 8u) >> 8u);
                uint v13575 = ((v13566 * v13573) + v13473);
                uint v13581 = ((v13573 * ((v13575 << 8u) >> 8u)) + v13475);
                uint v13583 = ((v13570 >> 12u) ^ v13570);
                uint v13592 = ((((v13583 << 8u) >> 8u) * ((((v13581 >> 12u) ^ v13581) << 8u) >> 8u)) + (v13564 ^ (v13564 >> 12u)));
                uint v13600 = (0x00ffffffu & ((((v13592 << 8u) >> 8u) * ((((v13575 >> 12u) ^ v13575) << 8u) >> 8u)) + v13583));
                float v13601 = (float)(0x00ffffffu & v13592);
                float v13602 = f16tof32(v13554);
                float v13603 = mad(v13602, 1.0f, -0.125f);
                float v13605 = f16tof32((v13554 >> 16u));
                float v13606 = mad(v13605, 1.0f, -0.125f);
                float v13607 = (float)v13600;
                float v13608 = mad(asfloat(0x32800000u), v13601, v13603);
                float v13610 = mad(asfloat(0x32800000u), v13607, v13606);
                float v13612 = min(v13608, 0.0625f);
                float v13613 = max(v13608, 0.0625f);
                float v13614 = min(v13613, 0.9375f);
                float v13615 = max(v13612, v13614);
                float v13616 = min(v13612, 0.9375f);
                float v13619 = select(((asuint(v13608) & 0x7fffffffu) > 0x7f800000u), v13616, v13615);
                float v13620 = min(v13610, 0.0625f);
                float v13621 = max(v13610, 0.0625f);
                float v13622 = min(v13621, 0.9375f);
                float v13623 = max(v13620, v13622);
                float v13624 = min(v13620, 0.9375f);
                float v13627 = select(((asuint(v13610) & 0x7fffffffu) > 0x7f800000u), v13624, v13623);
                float v13628 = mad(v13619, 2.0f, -1.0f);
                float v13629 = mad(v13627, 2.0f, -1.0f);
                float v13630 = add_(v13629, v13628);
                float v13631 = mul_(v13630, 0.5f);
                float v13633 = sub_(v13628, v13629);
                float v13634 = mul_(v13633, 0.5f);
                float v13636 = abs(v13631);
                float v13637 = sub_(1.0f, v13636);
                float v13640 = abs(v13634);
                float v13641 = sub_(v13637, v13640);
                float v13642 = abs(v13641);
                float v13643 = sub_(1.0f, v13642);
                bool v13648 = select(v13463, !v13449, true);
                bool v13649 = and(or((0.0f < v13643), (0.0f > v13643)), v13648);
                float v13650 = rcp_(v13643);
                float v13651 = select(v13649, v13650, 0.0f);
                float v13652 = asfloat((0x7fffffffu & asuint(v13634)));
                float v13653 = asfloat((0x7fffffffu & asuint(v13631)));
                float v13654 = sub_(v13652, v13653);
                float v13655 = select(v13649, v13654, v13653);
                float v13656 = mad(v13655, v13651, 1.0f);
                float v13657 = select(v13649, v13656, v13653);
                float v13658 = mul_(0.7853982f, v13657);
                float v13660 = select((v13657 == 0.0f), 0.0f, v13658);
                float v13661 = select(v13649, v13660, 0.0f);
                float v13662 = mul_(0.15915494f, v13661);
                float v13664 = select((v13661 == 0.0f), 0.0f, v13662);
                float v13666 = trunc(v13664);
                float v13667 = -v13666;
                float v13668 = mad(v13661, 0.15915494f, v13667);
                float v13669 = -v13643;
                float v13670 = mad(v13669, v13643, 2.0f);
                float v13671 = round(v13668);
                float v13672 = sub_(v13668, v13671);
                float v13674 = select((v13668 == 0.0f), v13668, v13672);
                float v13675 = mul_(v13674, 6.2831855f);
                float v13676 = cos(v13675);
                float v13677 = abs(v13674);
                float v13679 = select((v13677 == 0.25f), 0.0f, v13676);
                float v13681 = sqrt(v13670);
                float v13682 = sin(v13675);
                float v13684 = select((v13677 == 0.5f), 0.0f, v13682);
                float v13687 = mul_(v13681, v13643);
                float v13691 = select(or((v13681 == 0.0f), (v13643 == 0.0f)), 0.0f, v13687);
                bool v13692 = and(v13465, v13648);
                float v13694 = asfloat((0x7fffffffu & asuint(v13679)));
                float v13695 = abs(v13679);
                float v13696 = -v13695;
                float v13697 = select(and((0.0f > v13631), v13692), v13696, v13694);
                float v13699 = mad(v13669, v13643, 1.0f);
                float v13702 = mul_(v13697, v13691);
                bool v13704 = (v13691 == 0.0f);
                float v13706 = select(or((v13697 == 0.0f), v13704), 0.0f, v13702);
                float v13709 = asfloat((0x7fffffffu & asuint(v13684)));
                float v13710 = abs(v13684);
                float v13711 = -v13710;
                float v13712 = select(and((0.0f > v13634), v13692), v13711, v13709);
                float v13714 = mul_(v13706, v172);
                bool v13715 = (v13706 == 0.0f);
                float v13717 = select(or(v13715, v358), 0.0f, v13714);
                float v13718 = mul_(v13706, v177);
                float v13720 = select(or(v13715, v362), 0.0f, v13718);
                float v13721 = mul_(v13706, v155);
                float v13723 = select(or(v13715, v366), 0.0f, v13721);
                float v13724 = mul_(v13712, v13691);
                float v13727 = select(or((v13712 == 0.0f), v13704), 0.0f, v13724);
                float v13729 = asfloat((0x7fffffffu & asuint(v13699)));
                float v13730 = abs(v13699);
                float v13731 = -v13730;
                float v13732 = select(and((0.0f > v13641), v13692), v13731, v13729);
                float v13733 = mad(v13727, v171, v13717);
                float v13734 = mad(v13727, v175, v13720);
                float v13735 = mad(v13727, v141, v13723);
                float v13736 = mad(v13732, v140, v13733);
                float v13738 = mad(v13732, v141, v13734);
                float v13740 = mad(asfloat(v142), v13732, v13735);
                v13742 = asuint(v13736);
                v13743 = asuint(v13738);
                v13744 = v13740;
            }
            // 13741
            bool v13746 = select(v13463, !v13449, true);
            if (and(v13465, v13746))
            {
                v13843 = v13742;
                v13844 = v13743;
                v13845 = v13744;
            }
            else
            {
                // 13748
                if (v13746)
                {
                    v13843 = v13742;
                    v13844 = v13743;
                    v13845 = v13744;
                }
                else
                {
                    // 13749
                    uint v13750 = (v13461 - 24u);
                    float v13751 = (float)v13750;
                    float v13753 = add_(0.5f, v13751);
                    float v13755 = mad(0.125f, v13753, v323);
                    float v13756 = frac(v13755);
                    float v13758 = select((v13756 >= 1.0f), 0.99999994f, v13756);
                    float v13759 = (float)(v243 ^ reversebits(v13750));
                    float v13760 = mad(v13758, 2.0f, -1.0f);
                    float v13761 = mad(asfloat(0x30000000u), v13759, -1.0f);
                    float v13762 = abs(v13760);
                    float v13763 = abs(v13761);
                    bool v13764 = (v13762 > v13763);
                    float v13765 = rcp_(v13760);
                    float v13766 = select(v13764, v13765, v13759);
                    float v13767 = mul_(v13761, v13766);
                    float v13769 = select((v13761 == 0.0f), 0.0f, v13767);
                    float v13770 = select(v13764, v13769, v13761);
                    float v13771 = mul_(0.7853982f, v13770);
                    float v13773 = select((v13770 == 0.0f), 0.0f, v13771);
                    float v13774 = select(v13764, v13773, v13761);
                    bool v13775 = !v13764;
                    float v13776 = rcp_(v13774);
                    float v13777 = select(v13775, v13776, v13766);
                    float v13778 = mul_(v13760, v13777);
                    float v13780 = select((v13760 == 0.0f), 0.0f, v13778);
                    float v13781 = select(v13775, v13780, v13766);
                    float v13782 = mad(v13781, -0.7853982f, 1.5707964f);
                    float v13783 = select(v13775, v13782, v13774);
                    float v13784 = mul_(0.15915494f, v13783);
                    float v13786 = select((v13783 == 0.0f), 0.0f, v13784);
                    float v13787 = select(v13775, v13774, v13760);
                    float v13788 = mul_(0.71414286f, v13787);
                    float v13790 = select((v13787 == 0.0f), 0.0f, v13788);
                    float v13791 = trunc(v13786);
                    float v13792 = -v13791;
                    float v13793 = mad(v13783, 0.15915494f, v13792);
                    float v13794 = round(v13793);
                    float v13795 = sub_(v13793, v13794);
                    float v13797 = select((v13793 == 0.0f), v13793, v13795);
                    float v13798 = mul_(v13797, 6.2831855f);
                    float v13799 = sin(v13798);
                    float v13800 = abs(v13797);
                    float v13802 = select((v13800 == 0.5f), 0.0f, v13799);
                    float v13803 = cos(v13798);
                    float v13805 = select((v13800 == 0.25f), 0.0f, v13803);
                    float v13806 = mul_(v13790, v13802);
                    bool v13807 = (v13790 == 0.0f);
                    float v13810 = select(or(v13807, (v13802 == 0.0f)), 0.0f, v13806);
                    float v13811 = mul_(v13790, v13805);
                    float v13814 = select(or(v13807, (v13805 == 0.0f)), 0.0f, v13811);
                    float v13815 = -v13810;
                    float v13816 = mad(v13815, v13810, 1.0f);
                    float v13817 = mul_(v13814, v172);
                    bool v13818 = (v13814 == 0.0f);
                    float v13820 = select(or(v13818, v358), 0.0f, v13817);
                    float v13821 = -v13814;
                    float v13822 = mad(v13821, v13814, v13816);
                    float v13823 = mul_(v13814, v177);
                    float v13825 = select(or(v13818, v362), 0.0f, v13823);
                    float v13826 = mul_(v13814, v155);
                    float v13828 = select(or(v13818, v366), 0.0f, v13826);
                    float v13829 = mad(v13810, v171, v13820);
                    float v13830 = sqrt(v13822);
                    float v13831 = mad(v13810, v175, v13825);
                    float v13832 = mad(v13810, v141, v13828);
                    float v13833 = -v13830;
                    float v13834 = -v13829;
                    float v13835 = mad(v13833, v140, v13834);
                    float v13837 = -v13831;
                    float v13838 = mad(v13833, v141, v13837);
                    float v13840 = -v13832;
                    float v13841 = mad(v13833, asfloat(v142), v13840);
                    v13843 = asuint(v13835);
                    v13844 = asuint(v13838);
                    v13845 = v13841;
                }
            }
            // 13842
            float v13847 = abs(asfloat(v13843));
            float v13849 = abs(asfloat(v13844));
            float v13850 = max(v13847, v13849);
            uint v13853 = (asuint(v13847) | asuint(v13849));
            bool v13855 = ((v13853 & 0x7fffffffu) == 0u);
            float v13857 = asfloat((asuint(v13847) & asuint(v13849)));
            float v13858 = select(v13855, v13857, v13850);
            float v13859 = min(v13847, v13849);
            float v13861 = select(v13855, asfloat(v13853), v13859);
            float v13862 = abs(v13845);
            float v13863 = sub_(1.0f, v13862);
            float v13866 = add_(asfloat(0x1f800000u), v13858);
            float v13868 = sqrt(v13863);
            uint v13870 = (v13456 + 1u);
            float v13871 = rcp_(v13866);
            float v13872 = mul_(v13861, v13871);
            float v13876 = select(or((v13861 == 0.0f), (v13871 == 0.0f)), 0.0f, v13872);
            float v13877 = mad(v13876, -0.025139097f, 0.041903883f);
            float v13878 = mad(v13877, v13876, 0.08817707f);
            float v13879 = mad(v13878, v13876, -0.24733374f);
            float v13880 = mad(v13879, v13876, 0.0061572017f);
            float v13881 = mad(v13880, v13876, 0.63622653f);
            float v13882 = mad(v13881, v13876, asfloat(0x36887c4bu));
            float v13883 = -v13881;
            float v13884 = mad(v13883, v13876, 0.99999595f);
            bool v13885 = (0.0f > v13845);
            float v13886 = select((v13847 < v13849), v13884, v13882);
            float v13887 = -v13886;
            float v13888 = mad(v13868, v13887, v13868);
            float v13890 = mul_(v13886, v13868);
            float v13894 = select(or((v13886 == 0.0f), (v13868 == 0.0f)), 0.0f, v13890);
            float v13896 = mad(v13887, v13868, 1.0f);
            float v13898 = sub_(1.0f, v13888);
            float v13904 = asfloat((select(v13885, asuint(v13896), asuint(v13888)) ^ (0x80000000u & v13843)));
            float v13905 = mad(v13904, 0.5f, 0.5f);
            float v13906 = asfloat((select(v13885, asuint(v13898), asuint(v13894)) ^ (0x80000000u & v13844)));
            float v13907 = mad(v13906, 0.5f, 0.5f);
            float v13908 = abs(v13906);
            float v13909 = add_(v13908, -0.5f);
            float v13910 = mul_(v13909, 0.5f);
            bool v13911 = (0.5f < v13905);
            float v13913 = mad(4095.5f, v13906, 4095.5f);
            bool v13914 = (0.5f < v13907);
            float v13919 = abs(v13904);
            float v13920 = add_(v13919, -0.5f);
            float v13921 = mad(4095.5f, v13904, 4095.5f);
            float v13925 = mad(0.5f, v13920, v13910);
            uint v13929 = select(and((0.5f > v13907), v13911), 3u, select(and(v13914, (0.5f > v13905)), 2u, select(and(v13914, v13911), 1u, 0u)));
            uint v13935 = (((((uint)v13913) << 13u) | ((uint)v13921)) | (select((0.0f < v13925), (4u | v13929), v13929) << 26u));
            float v13939 = asfloat(select(or(v13465, v13466), v13935, (0x80000000u | v13935)));
            buf_store(min(v1502, NULL_SLOT), min((v1422 + v13461), 134217727u), float4(v13939, v13939, v13939, v13939));
            if (v13870 == 4u)
            {
                break;
            }
            v13456 = v13870;
            v13457 = v13843;
            v13458 = v13844;
            v13459 = v13845;
        }
        // 13941
        if (v248)
        {
            // 13942
            float v13943 = (float)v1414.z;
            float v13945 = rcp_(v13943);
            float v13946 = mul_(asfloat(0x4f7ffffeu), v13945);
            float v13948 = select((v13945 == 0.0f), 0.0f, v13946);
            uint v13950 = WaveReadLaneFirst(((uint)v13948));
            uint64_t v13958 = (uint64_t)(v13950 + ((uint)((((uint64_t)v13950) * ((uint64_t)((0u - v1414.z) * v13950))) >> 32u)));
            uint v13961 = (uint)((v1267 * v13958) >> 32u);
            uint v13964 = (uint)((v1282 * v13958) >> 32u);
            uint v13967 = (v106 - (v13961 * v1414.z));
            bool v13969 = (v1414.z <= v13967);
            uint v13970 = select(v13969, (v13961 + 1u), v13961);
            uint v13976 = (v105 - (v13964 * v1414.z));
            bool v13978 = (v1414.z <= v13976);
            uint v13979 = select(v13978, (v13964 + 1u), v13964);
            uint v13991 = (0x3c6ef35fu + ((v105 & 0x00ffffffu) * 0x00c083c5u));
            uint v13992 = (0x3c6ef35fu + ((v13452.z & 0x00ffffffu) * 0x00c083c5u));
            uint v13994 = (v13992 & 0x00ffffffu);
            float v13997 = (float)select((v1414.z <= select(v13978, (v13976 - v1414.z), v13976)), (v13979 + 1u), v13979);
            uint v13998 = ((0x3c6ef35fu + ((v106 & 0x00ffffffu) * 0x00c083c5u)) + ((v13991 & 0x00ffffffu) * v13994));
            uint v13999 = (v13998 & 0x00ffffffu);
            float v14002 = mad(0.0625f, v13997, -0.5f);
            uint v14004 = (v13991 + (v13999 * v13994));
            uint v14009 = (v13992 + (v13999 * (v14004 & 0x00ffffffu)));
            uint v14011 = (v14004 ^ (v14004 >> 12u));
            float v14012 = max(0.0f, v14002);
            float v14015 = select(((asuint(v14002) & 0x7fffffffu) == 0u), 0.0f, v14012);
            float v14018 = frac(v14015);
            float v14020 = select((v14018 >= 1.0f), 0.99999994f, v14018);
            uint v14024 = (((v14009 ^ (v14009 >> 12u)) << 8u) >> 8u);
            uint v14026 = ((((v14011 << 8u) >> 8u) * v14024) + (v13998 ^ (v13998 >> 12u)));
            float v14031 = (float)select((v1414.z <= select(v13969, (v13967 - v1414.z), v13967)), (v13970 + 1u), v13970);
            uint4 v14035 = raw_load4(min(select(v53, HEAP_VIEW_SLOT, v49), NULL_SLOT), min((v56 + 144u), 0x7fffffc0u));
            float v14041 = mad(0.0625f, v14031, -0.5f);
            float v14043 = (float)(0x00ffffffu & v14026);
            float v14044 = (float)(0x00ffffffu & ((((v14026 << 8u) >> 8u) * v14024) + v14011));
            float v14045 = max(0.0f, v14041);
            float v14048 = select(((asuint(v14041) & 0x7fffffffu) == 0u), 0.0f, v14045);
            float v14049 = mul_(asfloat(0x33800000u), v14043);
            float v14050 = mul_(asfloat(0x33800000u), v14044);
            float v14051 = frac(v14048);
            float v14053 = select((v14051 >= 1.0f), 0.99999994f, v14051);
            uint v14056 = (v14035.y + 0xffffffffu);
            uint v14058 = (((uint)(int)v14015) + select((v14020 > v14050), 1u, 0u));
            uint v14061 = select(((int)v14058 < (int)0u), v14058, 0u);
            uint v14063 = select(((int)v14058 > (int)0u), v14058, 0u);
            uint v14065 = select(((int)v14063 < (int)v14056), v14063, v14056);
            uint v14069 = (((uint)(int)v14048) + select((v14053 > v14049), 1u, 0u));
            uint v14071 = (v14035.x + 0xffffffffu);
            uint v14073 = select(((int)v14069 < (int)0u), v14069, 0u);
            uint v14075 = select(((int)v14069 > (int)0u), v14069, 0u);
            uint v14077 = select(((int)v14075 < (int)v14071), v14075, v14071);
            uint v14080 = ((v14035.x * select(((int)v14061 > (int)v14065), v14061, v14065)) + select(((int)v14073 > (int)v14077), v14073, v14077));
            uint v14087 = T252.Load(min((((v4.y + 352u) >> 5u) << 2u), 0x7fffffc0u));
            float v14093 = asfloat((v1429 | (v14080 << 8u)));
            buf_store(min(v14087, NULL_SLOT), min(v6, 134217727u), float4(v14093, v14093, v14093, v14093));
            uint v14095 = (v14080 * 4u);
            uint v14100 = T252.Load(min((((v4.y + 448u) >> 5u) << 2u), 0x7fffffc0u));
            uint v14109 = T253.Load(min((min(v14100, 2097151u) << 2u), 0x7fffffc0u));
            uint v14112 = select(((v14100 >> 31u) != 0u), (v14100 << 4u), v14109);
            uint v14113 = (v14095 + v14112);
            rw_add(min(v14100, NULL_SLOT), min(select((v14113 < v14112), v14095, v14113), 0x7fffffc0u), v1429);
            return;
        }
        else
        {
            // 14121
            return;
        }
    }
}
