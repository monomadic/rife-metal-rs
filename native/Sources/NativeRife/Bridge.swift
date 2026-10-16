import AVFoundation
import Foundation
import RifeMetal
import RifeVideoCore

// Rust owns scheduling and process/file policy; native objects never cross the ABI unretained.
private func blocking<T>(_ body: @escaping () async throws -> T) throws -> T {
    let ready = DispatchSemaphore(value: 0)
    var result: Result<T, Error>!
    Task { result = await Result { try await body() }; ready.signal() }
    ready.wait()
    return try result.get()
}
private extension Result where Failure == Error {
    init(catching body: () async throws -> Success) async {
        do { self = .success(try await body()) } catch { self = .failure(error) }
    }
}
private final class Frame { let value: DecodedFrame; init(_ value: DecodedFrame) { self.value = value } }
private final class Context {
    let decoder: HardwareDecoder
    var queue: DecodeQueue?
    let stream: RifeStream
    let writer: FrameWriter
    let model: URL
    var error = ""
    var finished = false
    var inference = 0.0, writing = 0.0, flushing = 0.0
    init(_ data: Data) throws {
        let config = try JSONSerialization.jsonObject(with: data) as! [String: Any]
        let input = URL(fileURLWithPath: config["input"] as! String)
        decoder = try blocking { try await HardwareDecoder(url: input) }
        model = (config["model"] as? String).map { URL(fileURLWithPath: $0) } ?? RifeConfiguration.bundledModelURL
        let engine = try RifeInterpolator(configuration: RifeConfiguration(modelURL: model,
            qualityTier: RifeQualityTier(rawValue: config["tier"] as! String)!))
        stream = try engine.makeStream(width: decoder.info.width, height: decoder.info.height)
        let info = decoder.info
        let codec = Codec(rawValue: config["codec"] as! String)!
        let video = URL(fileURLWithPath: config["video"] as! String)
        let directory = URL(fileURLWithPath: config["directory"] as! String)
        let rate = try FrameRate(config["fps"] as! String)
        if codec == .av1 {
            let t = info.transform
            let angle = Double(-atan2(t.b,t.a)*180 / .pi)
            guard abs(t.a*t.d-t.b*t.c-1)<0.001, abs(hypot(t.a,t.b)-1)<0.001,
                  abs(angle/90-(angle/90).rounded())<0.001 else { throw Failure("AV1 supports right-angle rotation only") }
            writer = try AV1Writer(url: video, directory: directory, info: info, rate: rate,
                crf: config["crf"] as! Int, preset: config["preset"] as! Int)
        } else {
            writer = try HardwareWriter(url: video, info: info, rate: rate, codec: codec,
                profile: ProResProfile(rawValue: config["prores_profile"] as! String)!, mbps: config["mbps"] as? Double)
        }
    }
    deinit { queue?.cancel(); if !finished { writer.cancel() } }
    func info() -> [String: Any] {
        let i = decoder.info
        return ["width":i.width,"height":i.height,"input_nominal_fps":i.fps,
            "end_value":i.end.value,"end_scale":i.end.isNumeric ? i.end.timescale : 0,
            "rotation":Double(-atan2(i.transform.b,i.transform.a)*180 / .pi),
            "hardware_decode_verified":decoder.hardwareVerified,"model":model.path,
            "decode_call_s":decoder.decodeSeconds,"interpolation_call_s":inference,
            "writer_append_s":writing,"encoder_flush_s":flushing]
    }
}
private func context(_ p: UnsafeMutableRawPointer) -> Context { Unmanaged<Context>.fromOpaque(p).takeUnretainedValue() }
private func frame(_ p: UnsafeMutableRawPointer) -> Frame { Unmanaged<Frame>.fromOpaque(p).takeUnretainedValue() }
private func message(_ text: String, _ buffer: UnsafeMutablePointer<CChar>, _ size: Int) {
    let bytes = Array(text.utf8.prefix(max(0,size-1)))
    for (i,b) in bytes.enumerated() { buffer[i] = CChar(bitPattern:b) }
    if size>0 { buffer[bytes.count]=0 }
}
@_cdecl("rm_open")
public func rm_open(_ json: UnsafePointer<CChar>, _ errorBuffer: UnsafeMutablePointer<CChar>, _ size: Int) -> UnsafeMutableRawPointer? {
    do { return try Unmanaged.passRetained(Context(Data(String(cString:json).utf8))).toOpaque() }
    catch { message(String(describing:error),errorBuffer,size); return nil }
}
@_cdecl("rm_close") public func rm_close(_ p: UnsafeMutableRawPointer) { Unmanaged<Context>.fromOpaque(p).release() }
@_cdecl("rm_release") public func rm_release(_ p: UnsafeMutableRawPointer) { Unmanaged<Frame>.fromOpaque(p).release() }
@_cdecl("rm_string_free") public func rm_string_free(_ p: UnsafeMutablePointer<CChar>) { free(p) }
@_cdecl("rm_error") public func rm_error(_ p: UnsafeMutableRawPointer) -> UnsafeMutablePointer<CChar>? { strdup(context(p).error) }
@_cdecl("rm_info") public func rm_info(_ p: UnsafeMutableRawPointer) -> UnsafeMutablePointer<CChar>? {
    let data = try! JSONSerialization.data(withJSONObject: context(p).info(), options: [.sortedKeys])
    return strdup(String(decoding:data,as:UTF8.self))
}
@_cdecl("rm_next") public func rm_next(_ p: UnsafeMutableRawPointer, _ time: UnsafeMutablePointer<Int64>) -> UnsafeMutableRawPointer? {
    let c=context(p); c.error=""
    do {
        if c.queue == nil { c.queue = DecodeQueue(c.decoder) }
        guard let value=try c.queue!.next() else { return nil }
        guard value.time.isNumeric, value.time.epoch == 0 else { throw Failure("invalid source timestamp") }
        time[0]=value.time.value; time[1]=Int64(value.time.timescale)
        time[2]=value.duration.value; time[3]=value.duration.isNumeric ? Int64(value.duration.timescale) : 0
        return Unmanaged.passRetained(Frame(value)).toOpaque()
    } catch { c.error=String(describing:error); return nil }
}
@_cdecl("rm_push") public func rm_push(_ p: UnsafeMutableRawPointer, _ input: UnsafeMutableRawPointer,
    _ phases: UnsafePointer<Float>?, _ count: Int, _ outputs: UnsafeMutablePointer<UnsafeMutableRawPointer?>?) -> Int32 {
    let c=context(p), start=uptime(); defer { c.inference += uptime()-start }
    do {
        guard count>=0 && count<=16 else { throw Failure("too many interpolation phases") }
        let times = count == 0 ? [] : Array(UnsafeBufferPointer(start:phases!,count:count))
        let buffers = try autoreleasepool { try c.stream.push(frame(input).value.buffer,timesteps:times) }
        guard buffers.count == count else { throw Failure("unexpected RIFE output count") }
        for (i,b) in buffers.enumerated() { outputs![i]=Unmanaged.passRetained(Frame(DecodedFrame(buffer:b,time:.zero,duration:.invalid))).toOpaque() }
        return 0
    } catch { c.error=String(describing:error); return -1 }
}
@_cdecl("rm_write") public func rm_write(_ p: UnsafeMutableRawPointer, _ f: UnsafeMutableRawPointer, _ value: Int64, _ scale: Int32) -> Int32 {
    let c=context(p), b=frame(f).value.buffer, start=uptime(); defer { c.writing += uptime()-start }
    do { try blocking { try await c.writer.append(b,at:CMTime(value:value,timescale:scale)) }; return 0 }
    catch { c.error=String(describing:error); return -1 }
}
@_cdecl("rm_finish") public func rm_finish(_ p: UnsafeMutableRawPointer, _ value: Int64, _ scale: Int32) -> Int32 {
    let c=context(p), start=uptime(); defer { c.flushing += uptime()-start }
    do { try blocking { try await c.writer.finish(at:CMTime(value:value,timescale:scale)) }; c.finished=true; return 0 }
    catch { c.error=String(describing:error); return -1 }
}
