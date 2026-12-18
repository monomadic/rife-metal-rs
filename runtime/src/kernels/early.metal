#include <metal_stdlib>
using namespace metal;

// Four centred taps, the same even scales and row-major order as Task 5.
template<typename T, typename F>
inline T mean4(device const T *x, uint i, uint stride) {
    return T((F(x[i]) + F(x[i+1]) + F(x[i+stride]) + F(x[i+stride+1])) * 0.25f);
}

inline half3 rgbMean(device const packed_half3 *x, uint i, uint stride) {
    return half3((float3(x[i]) + float3(x[i+1]) +
                  float3(x[i+stride]) + float3(x[i+stride+1])) * 0.25f);
}

kernel void earlyGather(
    device const packed_half3 *a [[buffer(0)]],
    device const packed_half3 *b [[buffer(1)]],
    device const half4 *fa [[buffer(2)]],
    device const half4 *fb [[buffer(3)]],
    device const half *t [[buffer(4)]],
    device const half *mask [[buffer(5)]],
    device const half4 *features [[buffer(6)]],
    device const half4 *flow [[buffer(7)]],
    device half *dst [[buffer(8)]],
    constant uint4 &params [[buffer(9)]],
    uint2 gid [[thread_position_in_grid]]) {
    if (any(gid >= params.xy)) return;
    uint scale = params.z, channels = params.w;
    uint stride = params.x * scale;
    uint2 origin = gid * scale + (scale / 2 - 1);
    uint i = origin.y * stride + origin.x;
    uint j = gid.y * params.x + gid.x;
    device half *out = dst + j * channels;
    // Task 5 already reduced both warped RGB and feature pairs.
    bool reduced = REDUCED && scale != 16;
    half3 x = reduced ? half3(a[j]) : rgbMean(a, i, stride);
    half3 y = reduced ? half3(b[j]) : rgbMean(b, i, stride);
    half4 u = reduced ? fa[j] : mean4<half4,float4>(fa, i, stride);
    half4 v = reduced ? fb[j] : mean4<half4,float4>(fb, i, stride);
    for (uint k=0; k<3; ++k) {
        out[k] = x[k];
        out[3+k] = y[k];
    }
    for (uint k=0; k<4; ++k) {
        out[6+k] = u[k];
        out[10+k] = v[k];
    }
    out[14] = t[i]; // constant across the entire phase
    if (scale == 16) {
        return;
    }
    out[15] = mean4<half,float>(mask, i, stride);
    device half4 *vectors = reinterpret_cast<device half4 *>(out);
    for (uint k=0; k<2; ++k) {
        uint r = 2*i+k;
        vectors[4+k] = half4((float4(features[r]) + float4(features[r+2]) +
            float4(features[r+2*stride]) + float4(features[r+2*stride+2])) * 0.25f);
    }
    vectors[6] = mean4<half4,float4>(flow, i, stride) * half(1.0f / float(scale));
    if (channels == 32) vectors[7] = half4(0);
}
