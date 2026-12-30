package app.ridevoice

import kotlin.math.abs

// Independent IMA ADPCM frames. Header: sequence (BE), predictor (LE), index, reserved.
object VoiceCodec {
    const val SAMPLES = 160
    const val PACKET = 86
    private val steps = intArrayOf(7,8,9,10,11,12,13,14,16,17,19,21,23,25,28,31,34,37,41,45,50,55,60,66,73,80,88,97,107,118,130,143,157,173,190,209,230,253,279,307,337,371,408,449,494,544,598,658,724,796,876,963,1060,1166,1282,1411,1552,1707,1878,2066,2272,2499,2749,3024,3327,3660,4026,4428,4871,5358,5894,6484,7132,7845,8630,9493,10442,11487,12635,13899,15289,16818,18500,20350,22385,24623,27086,29794,32767)
    private val adjust = intArrayOf(-1,-1,-1,-1,2,4,6,8)
    private fun advance(p: Int, index: Int, nibble: Int): Pair<Int, Int> {
        val step = steps[index]
        var diff = step shr 3
        if (nibble and 1 != 0) diff += step shr 2
        if (nibble and 2 != 0) diff += step shr 1
        if (nibble and 4 != 0) diff += step
        return Pair((p + if (nibble and 8 != 0) -diff else diff).coerceIn(-32768,32767),
            (index + adjust[nibble and 7]).coerceIn(0,88))
    }
    fun encode(pcm: ShortArray, sequence: Int): ByteArray {
        val out = ByteArray(PACKET)
        var p = pcm[0].toInt()
        var index = 40
        out[0] = (sequence shr 8).toByte(); out[1] = sequence.toByte()
        out[2] = p.toByte(); out[3] = (p shr 8).toByte(); out[4] = index.toByte()
        for (i in 1 until SAMPLES) {
            var delta = pcm[i].toInt() - p
            var code = if (delta < 0) 8 else 0
            delta = abs(delta)
            var step = steps[index]
            if (delta >= step) { code = code or 4; delta -= step }
            step = step shr 1
            if (delta >= step) { code = code or 2; delta -= step }
            step = step shr 1
            if (delta >= step) code = code or 1
            val pos = i - 1
            out[6 + pos / 2] = (out[6 + pos / 2].toInt() or (code shl ((pos % 2) * 4))).toByte()
            val next = advance(p, index, code); p = next.first; index = next.second
        }
        return out
    }
    fun decode(packet: ByteArray): ShortArray? {
        if (packet.size != PACKET) return null
        var p = ((packet[3].toInt() shl 8) or (packet[2].toInt() and 255)).toShort().toInt()
        var index = (packet[4].toInt() and 255).coerceIn(0,88)
        val pcm = ShortArray(SAMPLES); pcm[0] = p.toShort()
        for (i in 1 until SAMPLES) {
            val pos = i - 1
            val code = (packet[6 + pos / 2].toInt() shr ((pos % 2) * 4)) and 15
            val next = advance(p, index, code); p = next.first; index = next.second
            pcm[i] = p.toShort()
        }
        return pcm
    }
}
