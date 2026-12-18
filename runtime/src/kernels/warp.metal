#include <metal_stdlib>
using namespace metal;

// Same pixel centres and clamp behaviour as upstream rifeBackwardWarp.
// Keep the sampled half values and skip the RGBA16Float round trip.
inline void warpSide(texture2d<half> image, texture2d<half> feature,
                     device packed_half3 *rgb, device half4 *features,
                     uint index, float2 centre, half2 displacement) {
    constexpr sampler s(coord::pixel, address::clamp_to_edge, filter::linear);
    float2 pos = centre + float2(displacement);
    rgb[index] = packed_half3(image.sample(s, pos).rgb);
    features[index] = feature.sample(s, pos);
}

kernel void intermediateWarp(
    device const half4 *flow [[buffer(0)]],
    texture2d<half> image0 [[texture(0)]],
    texture2d<half> feature0 [[texture(1)]],
    device packed_half3 *rgb0 [[buffer(1)]],
    device half4 *features0 [[buffer(2)]],
#if BOTH
    texture2d<half> image1 [[texture(2)]],
    texture2d<half> feature1 [[texture(3)]],
    device packed_half3 *rgb1 [[buffer(3)]],
    device half4 *features1 [[buffer(4)]],
#else
    constant uint &side [[buffer(3)]],
#endif
    uint2 gid [[thread_position_in_grid]]) {
    if (gid.x >= image0.get_width() || gid.y >= image0.get_height()) return;
    uint i = gid.y * image0.get_width() + gid.x;
    float2 centre = float2(gid) + 0.5f;
    half4 f = flow[i];
#if BOTH
    warpSide(image0, feature0, rgb0, features0, i, centre, f.xy);
    warpSide(image1, feature1, rgb1, features1, i, centre, f.zw);
#else
    warpSide(image0, feature0, rgb0, features0, i, centre, side == 0 ? f.xy : f.zw);
#endif
}
