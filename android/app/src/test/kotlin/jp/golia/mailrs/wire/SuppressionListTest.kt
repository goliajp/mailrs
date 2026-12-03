package jp.golia.mailrs.wire

import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Test

class SuppressionListTest {
    @Test
    fun readsCurrentAndLegacyEntries() {
        val input = """{"items":[{"email":"new@example.test","source":"complaint"},"old@example.test"]}"""
        val list = Json.decodeFromString<Admin.SuppressionList>(input)
        assertEquals(listOf("new@example.test", "old@example.test"), list.items)
    }
}
