package jp.golia.mailrs

import android.content.Context
import androidx.test.core.app.ApplicationProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import jp.golia.mailrs.wire.MailCache
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.util.UUID

@RunWith(AndroidJUnit4::class)
class MailCacheKeyTest {
    @Test
    fun upgrade_keeps_known_folders_and_reloads_ambiguous_ids() {
        val context = ApplicationProvider.getApplicationContext<Context>()
        val dir = File(context.cacheDir, UUID.randomUUID().toString())
        val cache = MailCache(context, dir)
        try {
            check(dir.mkdir())
            for (file in listOf("conversations-Inbox", "conversations-Inbox_reply", "conversations-Label_work_a", "thread-work_a")) {
                File(dir, "$file.json").writeText("[]")
            }
            assertEquals(0, cache.readConversations("Inbox")?.size)
            assertEquals(0, cache.readConversations("Inbox.reply")?.size)
            for (id in listOf("work/a", "work_a", "work-a", "Work-a", "x".repeat(512))) {
                val label = "Label-$id"
                assertNull(cache.readConversations(label))
                assertNull(cache.readMessages(id))
                cache.writeConversations(emptyList(), label)
                cache.writeMessages(emptyList(), id)
                val reopened = MailCache(context, dir)
                assertEquals(0, reopened.readConversations(label)?.size)
                assertEquals(0, reopened.readMessages(id)?.size)
            }
        } finally {
            cache.clear()
        }
    }
}
