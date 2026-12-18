#include <metal_stdlib>
using namespace metal;

// 复现 half 加法的中点远离零舍入，避免跨后端的中点舍入差异。
inline half rifeAddHalf(half a, half b, uint tiesAway) {
    float sum = float(a) + float(b);
    if (tiesAway == 0) return half(sum);
    uint bits = as_type<uint>(sum);
    ushort sign = ushort((bits >> 16) & 0x8000u);
    uint mantissa = bits & 0x7fffffu;
    int exponent = int((bits >> 23) & 0xffu) - 127 + 15;
    ushort result;
    if (exponent >= 31) {
        result = ushort(sign | 0x7c00u | (((bits & 0x7f800000u) == 0x7f800000u && mantissa != 0) ? 0x200u : 0u));
    } else if (exponent <= 0) {
        if (exponent < -10) result = sign;
        else {
            uint shift = uint(14 - exponent);
            result = ushort(sign | ushort(((mantissa | 0x800000u) + (1u << (shift - 1))) >> shift));
        }
    } else {
        result = ushort(sign | ushort((uint(exponent) << 10) + ((mantissa + 0x1000u) >> 13)));
    }
    return as_type<half>(result);
}

// Tap base in [height/2, width/2, channels, phaseY, phaseX].
inline uint tap(uint2 p, uint width, uint depth, uint grouped) {
    if (grouped) {
        uint phase = ((p.y/2)%2)*2 + (p.x/2)%2;
        return (((p.y/4)*(width/4)+p.x/4)*4+phase)*depth + (p.y%2)*2 + p.x%2;
    }
    return ((p.y/2)*(width/2)+p.x/2)*depth + (p.y%2)*2 + p.x%2;
}

kernel void stageOutput(device const half *src [[buffer(0)]],
    device const half4 *prevFlow [[buffer(1)]], device const half *prevMask [[buffer(2)]],
    device half4 *flow [[buffer(3)]], device half *mask [[buffer(4)]],
    device half *features [[buffer(5)]], constant uint4 &args [[buffer(8)]],
    constant uint2 &rounding [[buffer(9)]],
    constant uint &grouped [[buffer(10)]],
#if CAPTURE
    device half4 *rawFlow [[buffer(6)]], device half *rawMask [[buffer(7)]],
#endif
    uint2 p [[thread_position_in_grid]]) {
    if (any(p >= args.xy)) return;
    uint i = p.y * args.x + p.x;
    uint scale = args.z;
    uint2 dims = args.xy / scale;
    half values[13];
    if (scale == 1) {
        uint start = tap(p, dims.x, args.w, grouped);
        for (uint k=0; k<5; ++k) values[k] = src[start+4*k];
    } else {
        float2 pos = (float2(p)+0.5f)/float(scale)-0.5f;
        int2 base = int2(floor(pos));
        float2 t = pos-float2(base);
        uint2 lo = uint2(max(base,int2(0)));
        uint2 hi = uint2(min(base+1,int2(dims)-1));
        uint a = tap(lo,dims.x,args.w,grouped), b = tap(uint2(hi.x,lo.y),dims.x,args.w,grouped);
        uint c = tap(uint2(lo.x,hi.y),dims.x,args.w,grouped), d = tap(hi,dims.x,args.w,grouped);
        for (uint k=0; k<13; ++k) {
            uint j = 4*k;
            values[k] = half(mix(mix(float(src[a+j]), float(src[b+j]), t.x),
                                 mix(float(src[c+j]), float(src[d+j]), t.x), t.y));
        }
        for (uint k=0; k<8; ++k) features[i*8+k] = values[5+k];
    }
    half4 f = half4(values[0],values[1],values[2],values[3])*half(scale);
    half m = values[4];
#if CAPTURE
    if (scale == 1) { rawFlow[i]=f; rawMask[i]=m; }
#endif
    if (scale != 16) {
        half4 old = prevFlow[i];
        for (uint k=0; k<4; ++k) f[k]=rifeAddHalf(old[k], f[k], rounding.x);
        m=rifeAddHalf(prevMask[i], m, rounding.y);
    }
    flow[i]=f;
    mask[i]=m;
}
