#include <metal_stdlib>
using namespace metal;

// Same half boundaries and pixel-centred sampler as BackwardWarp.metal.
kernel void finalWarp(device const half4 *flow [[buffer(0)]],
    device const half *mask [[buffer(1)]], constant uint2 &size [[buffer(2)]],
    texture2d<half> a [[texture(0)]], texture2d<half> b [[texture(1)]],
    texture2d<half, access::write> out [[texture(2)]],
    uint2 p [[thread_position_in_grid]]) {
    uint2 dims(out.get_width(), out.get_height());
    if (any(p >= dims)) return;
    float2 centre = float2(p) + 0.5f;
    half4 f;
    half m;
    if (size.x == dims.x) {
        uint i = p.y * size.x + p.x;
        f = flow[i];
        m = mask[i];
    } else {
        float2 pos = centre * float2(size) / float2(dims) - 0.5f;
        int2 base = int2(floor(pos));
        float2 t = pos - float2(base);
        uint2 lo = uint2(max(base, int2(0)));
        uint2 hi = uint2(min(base+1, int2(size)-1));
        uint i = lo.y*size.x, j = hi.y*size.x;
        float4 v = mix(mix(float4(flow[i+lo.x]), float4(flow[i+hi.x]), t.x),
                       mix(float4(flow[j+lo.x]), float4(flow[j+hi.x]), t.x), t.y);
        f = half4(v * float(dims.x / size.x));
        m = half(mix(mix(float(mask[i+lo.x]), float(mask[i+hi.x]), t.x),
                     mix(float(mask[j+lo.x]), float(mask[j+hi.x]), t.x), t.y));
    }
    constexpr sampler s(coord::pixel, address::clamp_to_edge, filter::linear);
    half3 w0 = a.sample(s, centre + float2(f.xy)).rgb;
    half3 w1 = b.sample(s, centre + float2(f.zw)).rgb;
    half alpha = 1.0h / (1.0h + exp(-m));
    out.write(half4(w0 * alpha + w1 * (1.0h-alpha), 1.0h), p);
}
