import AVFoundation
import Foundation
import Darwin

struct Failure: Error, CustomStringConvertible {
    let description: String
    init(_ description: String) { self.description = description }
}
func uptime() -> Double { ProcessInfo.processInfo.systemUptime }
func logTail(_ url: URL) -> String {
    guard let file = try? FileHandle(forReadingFrom: url) else { return "no encoder log" }
    defer { try? file.close() }
    let end = (try? file.seekToEnd()) ?? 0
    try? file.seek(toOffset: end > 8000 ? end - 8000 : 0)
    return String(data: (try? file.readToEnd()) ?? Data(), encoding: .utf8) ?? "unreadable encoder log"
}
func executable(_ name: String) throws -> URL {
    let paths = (ProcessInfo.processInfo.environment["PATH"] ?? "/opt/homebrew/bin:/usr/bin:/bin").split(separator: ":")
    for path in paths {
        let url = URL(fileURLWithPath: String(path)).appendingPathComponent(name)
        if FileManager.default.isExecutableFile(atPath: url.path) { return url }
    }
    throw Failure("\(name) is required on PATH")
}
enum Codec: String { case hevc, prores, av1 }
enum ProResProfile: String {
    case proxy, lt, standard, hq, p4444 = "4444", xq
    var avCodec: AVVideoCodecType {
        switch self {
        case .proxy: return .proRes422Proxy
        case .lt: return .proRes422LT
        case .standard: return .proRes422
        case .hq: return .proRes422HQ
        case .p4444: return .proRes4444
        case .xq: return AVVideoCodecType(rawValue: "ap4x")
        }
    }
}
