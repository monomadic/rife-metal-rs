#include <metal_stdlib>
using namespace metal;

// Copy f16 bit patterns in the same order as the stage 4 NHWC concatenations.
// CHANNELS is fixed at pipeline creation, either 28 or 32.
kernel void stage4Gather(
    device const ushort* a [[buffer(0)]],
    device const ushort* b [[buffer(1)]],
    device const ushort4* fa [[buffer(2)]],
    device const ushort4* fb [[buffer(3)]],
    device const ushort* t [[buffer(4)]],
    device const ushort* mask [[buffer(5)]],
    device const ushort4* features [[buffer(6)]],
    device const ushort4* flow [[buffer(7)]],
    device ushort4* packed [[buffer(8)]],
    constant uint2& size [[buffer(9)]],
    uint2 pos [[thread_position_in_grid]]) {
    if (any(pos >= size)) return;
    uint p = pos.y * size.x + pos.x;
    uint rgb = p * 3;
    device ushort4* out = packed + p * (CHANNELS / 4);
    out[0] = ushort4(a[rgb], a[rgb+1], a[rgb+2], b[rgb]);
    out[1] = ushort4(b[rgb+1], b[rgb+2], fa[p].xy);
    out[2] = ushort4(fa[p].zw, fb[p].xy);
    out[3] = ushort4(fb[p].zw, t[p], mask[p]);
    out[4] = features[2*p];
    out[5] = features[2*p+1];
    out[6] = flow[p];
#if CHANNELS == 32
    out[7] = ushort4(0);
#endif
}
