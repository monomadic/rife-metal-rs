#include <metal_stdlib>
using namespace metal;

// The validated even scales put each resize centre halfway between
// consecutive texels on both axes. Warp each neighbour with its own flow.
kernel void warpDownsample(
    device const half4 *flow [[buffer(0)]],
    texture2d<half> image0 [[texture(0)]],
    texture2d<half> feature0 [[texture(1)]],
    texture2d<half> image1 [[texture(2)]],
    texture2d<half> feature1 [[texture(3)]],
    device packed_half3 *rgb0 [[buffer(1)]],
    device half4 *features0 [[buffer(2)]],
    device packed_half3 *rgb1 [[buffer(3)]],
    device half4 *features1 [[buffer(4)]],
    constant uint &scale [[buffer(5)]],
    uint2 gid [[thread_position_in_grid]]) {
    uint width = image0.get_width();
    uint stride = width / scale;
    if (gid.x >= stride || gid.y >= image0.get_height()/scale) return;
    constexpr sampler s(coord::pixel, address::clamp_to_edge, filter::linear);
    uint2 origin = gid * scale + (scale/2 - 1);
    float3 a = 0, b = 0;
    float4 c = 0, d = 0;
    for (uint k = 0; k < 4; ++k) {
        uint2 p = origin + uint2(k & 1, k >> 1);
        half4 f = flow[p.y * width + p.x];
        float2 centre = float2(p) + 0.5f;
        float2 left = centre + float2(f.xy);
        float2 right = centre + float2(f.zw);
        // Sample in half precision before the float resize accumulation.
        a += float3(image0.sample(s, left).rgb);
        b += float3(image1.sample(s, right).rgb);
        c += float4(feature0.sample(s, left));
        d += float4(feature1.sample(s, right));
    }
    uint i = gid.y * stride + gid.x;
    rgb0[i] = packed_half3(a * 0.25f);
    rgb1[i] = packed_half3(b * 0.25f);
    features0[i] = half4(c * 0.25f);
    features1[i] = half4(d * 0.25f);
}
