import Foundation
import simd

/// VCNV v1. Las coordenadas usan milímetros desde la esquina superior izquierda.
struct CanvasBuffer: Sendable {
    struct ObjectBounds: Sendable {
        let id: UInt64
        let min: SIMD2<Float>
        let max: SIMD2<Float>
    }

    static let headerSize = 40
    static let segmentStride = 28
    static let boundsStride = 24

    let revision: UInt64
    let paper: SIMD2<Float>
    let margin: Float
    let segmentCount: Int
    let data: Data
    let bounds: [ObjectBounds]

    init?(data: Data) {
        guard data.count >= Self.headerSize else { return nil }
        guard let decoded = data.withUnsafeBytes({ (bytes: UnsafeRawBufferPointer) -> Decoded? in
            func u16(_ i: Int) -> UInt16 { UInt16(littleEndian: bytes.loadUnaligned(fromByteOffset: i, as: UInt16.self)) }
            func u32(_ i: Int) -> UInt32 { UInt32(littleEndian: bytes.loadUnaligned(fromByteOffset: i, as: UInt32.self)) }
            func u64(_ i: Int) -> UInt64 { UInt64(littleEndian: bytes.loadUnaligned(fromByteOffset: i, as: UInt64.self)) }
            func f32(_ i: Int) -> Float { Float(bitPattern: u32(i)) }
            guard u32(0) == 0x564E4356, u16(4) == 1, Int(u16(6)) == Self.headerSize else { return nil }
            let paper = SIMD2(f32(16), f32(20))
            let margin = f32(24)
            let segments = Int(u32(28))
            let count = Int(u32(32))
            let boundsStart = Self.headerSize + segments * Self.segmentStride
            guard paper.x.isFinite, paper.y.isFinite, paper.x > 0, paper.y > 0,
                  margin.isFinite, margin >= 0,
                  boundsStart + count * Self.boundsStride == bytes.count else { return nil }
            let bounds = (0..<count).map { index in
                let base = boundsStart + index * Self.boundsStride
                return ObjectBounds(id: u64(base), min: SIMD2(f32(base + 8), f32(base + 12)),
                                    max: SIMD2(f32(base + 16), f32(base + 20)))
            }
            return Decoded(revision: u64(8), paper: paper, margin: margin, segments: segments, bounds: bounds)
        }) else { return nil }
        revision = decoded.revision
        paper = decoded.paper
        margin = decoded.margin
        segmentCount = decoded.segments
        bounds = decoded.bounds
        self.data = data
    }

    private struct Decoded {
        let revision: UInt64
        let paper: SIMD2<Float>
        let margin: Float
        let segments: Int
        let bounds: [ObjectBounds]
    }
}
