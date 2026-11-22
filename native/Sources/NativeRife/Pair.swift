// In-memory RGB16 adapter for hosts. The model itself consumes 8-bit BGRA.
import Foundation
import CoreVideo
import RifeMetal

private final class PairEngine {
    let engine: RifeInterpolator
    let width: Int, height: Int
    let a: CVPixelBuffer, b: CVPixelBuffer
    var stream: RifeStream?
    init(_ width: Int, _ height: Int, _ tier: String) throws {
        guard (16...8192).contains(width), (16...4320).contains(height),
              let quality = RifeQualityTier(rawValue: tier) else { throw Failure("invalid geometry or quality tier") }
        self.width = width; self.height = height
        engine = try RifeInterpolator(configuration: .bundled(qualityTier: quality))
        func buffer() throws -> CVPixelBuffer {
            var result: CVPixelBuffer?
            let status = CVPixelBufferCreate(kCFAllocatorDefault, width, height,
                kCVPixelFormatType_32BGRA, [kCVPixelBufferIOSurfacePropertiesKey: [:]] as CFDictionary, &result)
            guard status == kCVReturnSuccess, let result else { throw Failure("pixel buffer allocation failed") }
            return result
        }
        a = try buffer(); b = try buffer()
    }
    func fill(_ buffer: CVPixelBuffer, _ rgb: UnsafePointer<UInt16>) throws {
        guard CVPixelBufferLockBaseAddress(buffer, []) == kCVReturnSuccess else { throw Failure("pixel buffer lock failed") }
        defer { CVPixelBufferUnlockBaseAddress(buffer, []) }
        let base = CVPixelBufferGetBaseAddress(buffer)!.assumingMemoryBound(to: UInt8.self)
        let stride = CVPixelBufferGetBytesPerRow(buffer)
        DispatchQueue.concurrentPerform(iterations: min(height,16)) { chunk in
            let chunks = min(self.height,16)
            for y in (chunk*self.height/chunks)..<((chunk+1)*self.height/chunks) { for x in 0..<self.width {
            let src = (y * width + x) * 3, dst = y * stride + x * 4
            base[dst] = UInt8((UInt32(rgb[src+2])+128)/257)
            base[dst+1] = UInt8((UInt32(rgb[src+1])+128)/257)
            base[dst+2] = UInt8((UInt32(rgb[src])+128)/257)
            base[dst+3] = 255
        } } }
    }
    func run(_ left: UnsafePointer<UInt16>, _ right: UnsafePointer<UInt16>, _ phase: Float,
             _ output: UnsafeMutablePointer<UInt16>) throws {
        guard phase.isFinite, phase > 0, phase < 1 else { throw Failure("phase must be in (0,1)") }
        try fill(a, left); try fill(b, right)
        let result = try engine.interpolate(previous: a, current: b, timesteps: [phase])[0]
        try copy(result, output)
    }
    func copy(_ result: CVPixelBuffer, _ output: UnsafeMutablePointer<UInt16>) throws {
        guard CVPixelBufferLockBaseAddress(result, .readOnly) == kCVReturnSuccess else { throw Failure("output lock failed") }
        defer { CVPixelBufferUnlockBaseAddress(result, .readOnly) }
        let base = CVPixelBufferGetBaseAddress(result)!.assumingMemoryBound(to: UInt8.self)
        let stride = CVPixelBufferGetBytesPerRow(result)
        DispatchQueue.concurrentPerform(iterations: min(height,16)) { chunk in
            let chunks = min(self.height,16)
            for y in (chunk*self.height/chunks)..<((chunk+1)*self.height/chunks) { for x in 0..<self.width {
            let dst = (y * width + x) * 3, src = y * stride + x * 4
            output[dst] = UInt16(base[src+2])*257
            output[dst+1] = UInt16(base[src+1])*257
            output[dst+2] = UInt16(base[src])*257
        } } }
    }
    func batch(_ left: UnsafePointer<UInt16>, _ right: UnsafePointer<UInt16>,
               _ phases: [Float], _ reuse: Bool, _ outputs: UnsafePointer<UnsafeMutablePointer<UInt16>?>) throws {
        guard phases.count <= 16, phases.allSatisfy({ $0.isFinite && $0 > 0 && $0 < 1 }) else { throw Failure("invalid phases") }
        if stream == nil { stream = try engine.makeStream(width: width, height: height) }
        let stream = stream!
        if !reuse {
            stream.reset()
            try fill(a,left)
            _ = try stream.push(a,timesteps: [])
        }
        try fill(b,right)
        let buffers = try stream.push(b,timesteps: phases)
        guard buffers.count == phases.count else { throw Failure("unexpected streaming output count") }
        for (i,buffer) in buffers.enumerated() {
            guard let output=outputs[i] else { throw Failure("missing output pointer") }
            try copy(buffer,output)
        }
    }
    func reset() { stream?.reset() }

}
private func pairError(_ error: Error, _ p: UnsafeMutablePointer<CChar>, _ size: Int) {
    guard size > 0 else { return }
    let bytes = Array(String(describing: error).utf8.prefix(size-1))
    for (i,b) in bytes.enumerated() { p[i] = CChar(bitPattern: b) }
    p[bytes.count] = 0
}
// Versioned ABI: packed width*height*3 RGB16 elements, caller owns all arrays.
@_cdecl("rm_pair_open_v1")
public func rm_pair_open_v1(_ w: Int32, _ h: Int32, _ tier: UnsafePointer<CChar>,
    _ errorBuffer: UnsafeMutablePointer<CChar>, _ size: Int) -> UnsafeMutableRawPointer? {
    do { return try Unmanaged.passRetained(PairEngine(Int(w), Int(h), String(cString: tier))).toOpaque() }
    catch { pairError(error, errorBuffer, size); return nil }
}
@_cdecl("rm_pair_close_v1")
public func rm_pair_close_v1(_ p: UnsafeMutableRawPointer) { Unmanaged<PairEngine>.fromOpaque(p).release() }
@_cdecl("rm_pair_run_v1")
public func rm_pair_run_v1(_ p: UnsafeMutableRawPointer, _ a: UnsafePointer<UInt16>,
    _ b: UnsafePointer<UInt16>, _ phase: Float, _ output: UnsafeMutablePointer<UInt16>,
    _ errorBuffer: UnsafeMutablePointer<CChar>, _ size: Int) -> Int32 {
    do {
        try autoreleasepool { try Unmanaged<PairEngine>.fromOpaque(p).takeUnretainedValue().run(a,b,phase,output) }
        return 1
    } catch { pairError(error, errorBuffer, size); return 0 }
}

// Version 2 batches all phases for a source pair and optionally reuses the
// cached right frame as this pair's left. Caller resets at every discontinuity.
@_cdecl("rm_pair_batch_v2")
public func rm_pair_batch_v2(_ p: UnsafeMutableRawPointer, _ a: UnsafePointer<UInt16>,
    _ b: UnsafePointer<UInt16>, _ phases: UnsafePointer<Float>, _ count: Int,
    _ reuse: Int32, _ outputs: UnsafePointer<UnsafeMutablePointer<UInt16>?>,
    _ errorBuffer: UnsafeMutablePointer<CChar>, _ size: Int) -> Int32 {
    do {
        guard count >= 0 && count <= 16 else { throw Failure("invalid phase count") }
        try autoreleasepool {
            try Unmanaged<PairEngine>.fromOpaque(p).takeUnretainedValue().batch(a,b,
                Array(UnsafeBufferPointer(start:phases,count:count)),reuse != 0,outputs)
        }
        return 1
    } catch { pairError(error,errorBuffer,size); return 0 }
}
@_cdecl("rm_pair_reset_v2")
public func rm_pair_reset_v2(_ p: UnsafeMutableRawPointer) {
    Unmanaged<PairEngine>.fromOpaque(p).takeUnretainedValue().reset()
}
