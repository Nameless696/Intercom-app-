import Foundation

enum VoiceCodec {
    static let samples = 160
    static let packetSize = 86
    private static let steps = [7,8,9,10,11,12,13,14,16,17,19,21,23,25,28,31,34,37,41,45,50,55,60,66,73,80,88,97,107,118,130,143,157,173,190,209,230,253,279,307,337,371,408,449,494,544,598,658,724,796,876,963,1060,1166,1282,1411,1552,1707,1878,2066,2272,2499,2749,3024,3327,3660,4026,4428,4871,5358,5894,6484,7132,7845,8630,9493,10442,11487,12635,13899,15289,16818,18500,20350,22385,24623,27086,29794,32767]
    private static let adjust = [-1,-1,-1,-1,2,4,6,8]
    private static func advance(_ p: Int, _ index: Int, _ code: Int) -> (Int, Int) {
        let step = steps[index]
        var diff = step >> 3
        if code & 1 != 0 { diff += step >> 2 }
        if code & 2 != 0 { diff += step >> 1 }
        if code & 4 != 0 { diff += step }
        return (max(-32768, min(32767, p + (code & 8 != 0 ? -diff : diff))),
                max(0, min(88, index + adjust[code & 7])))
    }
    static func encode(_ pcm: [Float], sequence: UInt16) -> Data {
        let input = pcm.prefix(samples).map { Int(max(-32768, min(32767, Int($0 * 32768)))) }
        guard input.count == samples else { return Data() }
        var p = input[0], index = 40
        var out = [UInt8](repeating: 0, count: packetSize)
        out[0] = UInt8(sequence >> 8); out[1] = UInt8(sequence & 255)
        out[2] = UInt8(truncatingIfNeeded: p); out[3] = UInt8(truncatingIfNeeded: p >> 8)
        out[4] = UInt8(index)
        for i in 1..<samples {
            var delta = input[i] - p
            var code = delta < 0 ? 8 : 0
            delta = abs(delta)
            var step = steps[index]
            if delta >= step { code |= 4; delta -= step }
            step >>= 1
            if delta >= step { code |= 2; delta -= step }
            step >>= 1
            if delta >= step { code |= 1 }
            let pos = i - 1
            out[6 + pos / 2] |= UInt8(code << ((pos % 2) * 4))
            (p, index) = advance(p, index, code)
        }
        return Data(out)
    }
    static func decode(_ data: Data) -> [Float]? {
        let bytes = Array(data)
        guard bytes.count == packetSize else { return nil }
        var p = Int(Int16(bitPattern: UInt16(bytes[2]) | UInt16(bytes[3]) << 8))
        var index = min(88, Int(bytes[4]))
        var pcm = [Float](repeating: 0, count: samples)
        pcm[0] = Float(p) / 32768
        for i in 1..<samples {
            let pos = i - 1
            let code = Int(bytes[6 + pos / 2] >> ((pos % 2) * 4)) & 15
            (p, index) = advance(p, index, code)
            pcm[i] = Float(p) / 32768
        }
        return pcm
    }
}
