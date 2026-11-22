import CoreMedia
import Foundation

public struct FrameRate: Equatable {
    public let numerator: Int32
    public let denominator: Int32
    public init(_ text: String) throws {
        let parts = text.split(separator: "/", omittingEmptySubsequences: false)
        guard (1...2).contains(parts.count), let n = Int32(parts[0]),
              let d = parts.count == 2 ? Int32(parts[1]) : 1,
              n > 0, d > 0, Double(n) / Double(d) <= 240 else {
            throw TimelineError("fps must be a positive rational <= 240 (60 or 60000/1001)")
        }
        numerator = n; denominator = d
    }
    public var value: Double { Double(numerator) / Double(denominator) }
    public func time(_ index: Int64) -> CMTime { CMTime(value: index * Int64(denominator), timescale: numerator) }
}

public struct TimelineError: Error, CustomStringConvertible {
    public let description: String
    public init(_ description: String) { self.description = description }
}
