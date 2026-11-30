package io.snowed

import kotlinx.serialization.Serializable
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith

private const val NFC_E = "é"          // é, 2 UTF-8 bytes
private const val NFD_E = "é"         // e + combining acute, 3 UTF-8 bytes
private const val KELVIN = "K"         // Kelvin sign; NFC is ASCII "K"
private const val QA = "क़"             // Devanagari QA, 3 bytes; NFC is 2 code points, 6 bytes

@Serializable private data class Cafe(val café: Int)  // property name in NFC
@Serializable private data class CafeNfd(@SnowedName("café") val c: Int)

/** Spec §6.1: keys are NFC on the wire and when matched; NFC collisions are errors. */
class KeyNormalizationTest {
    private val f = SnowedFormat()

    private fun obj(vararg rawKeys: String): ByteArray {
        val w = SnowedWriter()
        w.writeObjectBegin()
        for ((i, k) in rawKeys.withIndex()) {
            val b = k.encodeToByteArray()
            w.writeKeyBytes(b) // raw bytes, not normalized, like another implementation might write
            w.writeInt64(i.toLong())
        }
        w.writeObjectEnd()
        return w.toByteArray()
    }

    private fun keysOf(bytes: ByteArray) = (f.decodeFromByteArray<SnowedValue>(bytes) as SnowedValue.Object).entries.keys

    @Test fun nfdKeyDecodesAsNfc() {
        assertEquals(setOf("caf$NFC_E"), keysOf(obj("caf$NFD_E")))
        assertEquals(Cafe(0), f.decodeFromByteArray(obj("caf$NFD_E")))
        assertEquals(Cafe(0), f.decodeFromByteArray(obj("caf$NFC_E")))
        assertEquals(mapOf("caf$NFC_E" to 0), f.decodeFromByteArray<Map<String, Int>>(obj("caf$NFD_E")))
    }

    @Test fun nonNfcFieldNameMatchesEitherForm() {
        assertEquals(CafeNfd(0), f.decodeFromByteArray(obj("caf$NFD_E")))
        assertEquals(CafeNfd(0), f.decodeFromByteArray(obj("caf$NFC_E")))
        assertEquals(setOf("caf$NFC_E"), keysOf(f.encodeToByteArray(CafeNfd(1))))
    }

    @Test fun encoderWritesNfc() {
        val bytes = f.encodeToByteArray(CafeNfd(1))
        assertEquals(setOf("caf$NFC_E"), keysOf(bytes))
        val raw = f.encodeToByteArray<SnowedValue>(SnowedValue.Object(mapOf(KELVIN to SnowedValue.Null)))
        assertEquals(setOf("K"), keysOf(raw))
    }

    @Test fun decodeCollisionIsAnErrorWhateverTheDuplicatePolicy() {
        for (policy in DuplicateKeyHandling.entries) {
            val g = SnowedFormat { duplicateKeys = policy }
            for (pair in listOf(listOf(NFC_E, NFD_E), listOf(NFD_E, NFC_E), listOf("K", KELVIN))) {
                val bytes = obj(*pair.toTypedArray())
                assertFailsWith<SnowedDecodeException>("$policy $pair") { g.decodeFromByteArray<SnowedValue>(bytes) }
                assertFailsWith<SnowedDecodeException>("$policy $pair") { g.decodeFromByteArray<Map<String, Int>>(bytes) }
            }
        }
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<Cafe>(obj("caf$NFC_E", "caf$NFD_E")) }
    }

    @Test fun identicalNonAsciiDuplicatesFollowThePolicy() {
        val bytes = obj(NFD_E, NFD_E)
        assertEquals(mapOf(NFC_E to 1), f.decodeFromByteArray<Map<String, Int>>(bytes))
        assertEquals(mapOf(NFC_E to 0), SnowedFormat { duplicateKeys = DuplicateKeyHandling.FirstWins }.decodeFromByteArray<Map<String, Int>>(bytes))
        assertFailsWith<SnowedDecodeException> {
            SnowedFormat { duplicateKeys = DuplicateKeyHandling.Error }.decodeFromByteArray<Map<String, Int>>(bytes)
        }
    }

    @Test fun mapKeysAreValuesAndKeepTheirForm() {
        // Map keys go in a Key-Value Array (§5.11.1): not normalized, so both forms survive.
        val m = linkedMapOf(NFC_E to 1, NFD_E to 2, "K" to 3, KELVIN to 4)
        assertEquals(m, f.decodeFromByteArray<Map<String, Int>>(f.encodeToByteArray(m)))
    }

    @Test fun encodeCollisionIsAnError() {
        assertFailsWith<SnowedEncodeException> {
            f.encodeToByteArray<SnowedValue>(SnowedValue.Object(mapOf(NFC_E to SnowedValue.Null, NFD_E to SnowedValue.Null)))
        }
        assertFailsWith<SnowedEncodeException> {
            f.encodeToByteArray<SnowedValue>(SnowedValue.Object(mapOf("ȩ́" to SnowedValue.Null, "ȩ́" to SnowedValue.Null)))
        }
    }

    @Test fun lengthLimitAppliesToTheNfcForm() {
        fun record(key: String) = SnowedValue.Object(mapOf(key to SnowedValue.Null))
        // 86 × NFD é = 258 bytes as written, 172 after NFC: allowed.
        f.encodeToByteArray<SnowedValue>(record(NFD_E.repeat(86)))
        // 85 × QA = 255 bytes as written, 510 after NFC: rejected.
        assertFailsWith<SnowedEncodeException> { f.encodeToByteArray<SnowedValue>(record(QA.repeat(85))) }
    }

    @Test fun decodedKeyMustFitAfterNfc() {
        // 85 × QA is 255 bytes on the wire but 510 after NFC: it couldn't be re-encoded.
        assertFailsWith<SnowedDecodeException> { f.decodeFromByteArray<SnowedValue>(obj(QA.repeat(85))) }
        // 85 × NFD é is 255 bytes on the wire and 170 after NFC: fine.
        assertEquals(setOf(NFC_E.repeat(85)), keysOf(obj(NFD_E.repeat(85))))
    }
}
