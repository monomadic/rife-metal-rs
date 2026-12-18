#include <metal_stdlib>
using namespace metal;

kernel void prepPair(texture2d<half> src [[texture(0)]],
    device packed_half3 *full [[buffer(0)]], device packed_half3 *small [[buffer(1)]],
    constant uint &scale [[buffer(2)]], uint2 p [[thread_position_in_grid]]) {
    uint w = src.get_width();
    if (p.x >= w || p.y >= src.get_height()) return;
    full[p.y*w+p.x] = packed_half3(src.read(p).rgb);
    if (p.x < w/scale && p.y < src.get_height()/scale) {
        constexpr sampler s(coord::pixel, address::clamp_to_edge, filter::linear);
        small[p.y*(w/scale)+p.x] = packed_half3(src.sample(s, (float2(p)+0.5f)*float(scale)).rgb);
    }
}
