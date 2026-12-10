package io.snowed

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonPrimitive
import java.io.File
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.fail
import kotlin.time.Instant
import kotlin.uuid.Uuid

@Serializable private enum class SongKind { original, cover }

/** Kotlin model of the record in `tests/interop/song.json`; mirrors the Swift `Song` in InteropFixtureTests.swift. */
// Uses the standard-library Uuid and Instant, which Snowed writes as UUID and DateTime.
@Serializable private data class Song(
    val id: Uuid,
    val title: String,
    val plays: UInt,
    val bpm: Double,
    val artwork: ByteArray,
    val addedAt: Instant,
    val price: SnowedDecimal,
    val tags: List<String>,
    val rating: Byte?,
    val enabled: Boolean = true,
    val kind: SongKind,
    val playsByYear: Map<Long, UInt>,
    val ratings: Map<String, Long>,
) {
    private fun fields() = listOf(id, title, plays, bpm, artwork.toList(), addedAt, price, tags, rating, enabled, kind, playsByYear, ratings)
    override fun equals(other: Any?) = other is Song && fields() == other.fields()
    override fun hashCode() = title.hashCode()
}

/** Typed fixtures shared with Swift (see `tests/interop/README.md`). */
class InteropFixtureTest {
    private val snowed = SnowedFormat()

    /** The writer's format for a fixture: its `target`, every other option at its default. */
    private fun format(target: String) = SnowedFormat { this.target = EncodingTarget.of(target) }

    private val fixtures: List<JsonObject> by lazy {
        var dir: File? = File(System.getProperty("user.dir")).absoluteFile
        while (dir != null && !File(dir, "tests/interop/song.json").isFile) dir = dir.parentFile
        val file = dir?.let { File(it, "tests/interop/song.json") } ?: fail("tests/interop/song.json not found")
        (Json.parseToJsonElement(file.readText()) as JsonObject)["fixtures"]!!.let { it as JsonArray }.map { it as JsonObject }
    }

    private fun song(rating: Byte?) = Song(
        Uuid.parse("550e8400-e29b-41d4-a716-446655440000"), "Blue Monk", 4_000_000_000u, 92.5,
        byteArrayOf(0xDE.toByte(), 0xAD.toByte(), 0xBE.toByte(), 0xEF.toByte()), Instant.fromEpochMilliseconds(1_700_000_000_500),
        SnowedDecimal("1.25"), listOf("jazz", "piano"), rating, true, SongKind.cover,
        linkedMapOf(2023L to 10u, 2024L to 20u), linkedMapOf("alice" to 5L, "bob" to 4L),
    )

    @Test fun dumpForFixtures() {
        if (System.getenv("SNOWED_DUMP_FIXTURES") == null) return
        for (target in EncodingTarget.entries) for (r in listOf<Byte?>(4, null)) println("FIXTURE kotlin target=$target rating=$r " +
            format(target.version).encodeToByteArray(song(r)).joinToString(" ") { "%02X".format(it.toInt() and 0xFF) })
    }

    private fun JsonObject.rating(): Byte? = this["rating"].let { if (it == null || it is JsonNull) null else it.jsonPrimitive.int.toByte() }
    private fun JsonObject.hex() = this["hex"]!!.jsonPrimitive.content
    private fun JsonObject.name() = this["name"]!!.jsonPrimitive.content
    private fun JsonObject.target() = this["target"]!!.jsonPrimitive.content

    @Test fun decodesEveryFixture() {
        if (fixtures.isEmpty()) fail("no fixtures")
        for (fx in fixtures) {
            val bytes = fx.hex().split(' ').map { it.toInt(16).toByte() }.toByteArray()
            assertEquals(song(fx.rating()), snowed.decodeFromByteArray<Song>(bytes), fx.name())
        }
    }

    @Test fun encoderStillWritesKotlinFixtures() {
        val mine = fixtures.filter { it["writer"]!!.jsonPrimitive.content == "kotlin" }
        // Both targets must be covered, so a fixture file without them can't pass vacuously.
        assertEquals(setOf("0.3", "0.4"), mine.map { it.target() }.toSet())
        for (fx in mine) {
            val hex = format(fx.target()).encodeToByteArray(song(fx.rating())).joinToString(" ") { "%02X".format(it.toInt() and 0xFF) }
            assertEquals(fx.hex(), hex, "${fx.name()}: Kotlin's typed output changed; see tests/interop/README.md")
        }
    }
}
