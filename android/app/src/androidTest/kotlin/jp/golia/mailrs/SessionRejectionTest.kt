package jp.golia.mailrs

import androidx.test.core.app.ApplicationProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import jp.golia.mailrs.wire.MailList
import jp.golia.mailrs.wire.MailrsClient
import jp.golia.mailrs.wire.Texts
import jp.golia.mailrs.wire.TokenStore
import jp.golia.mailrs.wire.withSession
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import okhttp3.Request
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.net.HttpURLConnection
import java.net.URL
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

@RunWith(AndroidJUnit4::class)
class SessionRejectionTest {
    private val server = StubServer.base()
    private val store = TokenStore(ApplicationProvider.getApplicationContext())

    private fun fixture(action: String) {
        val conn = URL("$server/debug/$action").openConnection() as HttpURLConnection
        try {
            conn.requestMethod = "POST"
            assertEquals(200, conn.responseCode)
        } finally {
            conn.disconnect()
        }
    }

    @Test
    fun a_cancelled_read_stays_cancelled_after_a_restart() = abandonedRead(changeSession = false)

    @Test
    fun a_signed_out_read_is_not_retried_after_a_restart() = abandonedRead(changeSession = true)

    private fun abandonedRead(changeSession: Boolean) = runBlocking {
        fixture("reset")
        store.write(TokenStore.Session(server, "fixture", "old@example.test"))
        val app = MailrsClient(store)
        fun state() = org.json.JSONObject(URL("$server/debug/restart-state").readText())
        try {
            fixture("restarting/1?path=/api/status")
            val read = async(start = CoroutineStart.UNDISPATCHED) { app.get("/api/status") }
            kotlinx.coroutines.withTimeout(5000) {
                while (state().getInt("remaining") > 0) delay(10)
            }
            if (changeSession) {
                app.signOut()
                assertTrue(read.await() is MailrsClient.Outcome.Err)
            } else {
                read.cancelAndJoin()
            }
            assertEquals(0, state().getInt("served_after"))
        } finally {
            fixture("reset")
            store.clear()
        }
    }

    @Test
    fun a_write_in_progress_keeps_the_session_it_started_with() = runBlocking {
        fixture("reset")
        val old = TokenStore.Session("https://old.example.test", "old-fixture-token", "old@example.test")
        store.write(old)
        val app = MailrsClient(store)
        val started = CountDownLatch(1)
        val resume = CountDownLatch(1)
        try {
            val inFlight = async(start = CoroutineStart.UNDISPATCHED) {
                app.withActiveSession { owner ->
                    started.countDown()
                    check(resume.await(10, TimeUnit.SECONDS))
                    MailrsClient.Outcome.Ok(owner)
                }
            }
            assertTrue(started.await(10, TimeUnit.SECONDS))
            app.signOut()
            assertTrue(app.login(server, "new@example.test", "fixture") is MailrsClient.Outcome.Ok)
            resume.countDown()
            assertEquals(old, (inFlight.await() as MailrsClient.Outcome.Ok).value)
            assertEquals("new@example.test", store.read()?.address)
        } finally {
            resume.countDown()
            store.clear()
        }
    }

    @Test
    fun management_refusal_preserves_mailbox_until_a_mailbox_request_is_rejected() = runBlocking {
        fixture("reset")
        try {
            val current = TokenStore.Session(server, "fixture", "owner@example.test")
            store.write(current)
            val app = MailrsClient(store)
            var signedOut = false
            app.onSessionRejected = { signedOut = true }
            fixture("reject-session")
            val failure = app.get("/api/admin/accounts") as MailrsClient.Outcome.Err
            assertEquals(Texts.get(R.string.error_management_signin), failure.message)
            assertFalse(signedOut)
            assertEquals(current, store.read())
            assertTrue(app.conversations(MailList.Inbox) is MailrsClient.Outcome.Err)
            assertTrue(signedOut)
        } finally {
            fixture("reset")
            store.clear()
        }
    }

    @Test
    fun refused_old_requests_leave_the_new_mailbox_signed_in() = runBlocking {
        fixture("reset")
        try {
            store.write(TokenStore.Session(server, "expired-test-token", "old@example.test"))
            val app = MailrsClient(store)
            val worker = MailrsClient(store)
            val old = Request.Builder().url("$server/api/conversations")
            val appRequest = old.withSession(requireNotNull(app.session)).build()
            val workerRequest = old.withSession(requireNotNull(worker.session)).build()
            var signedOut = false
            app.onSessionRejected = { signedOut = true }
            assertTrue(app.login(server, "new@example.test", "fixture") is MailrsClient.Outcome.Ok)
            val current = requireNotNull(app.session)
            fixture("reject-session")
            assertTrue(app.send(appRequest) is MailrsClient.Outcome.Err)
            assertTrue(worker.send(workerRequest) is MailrsClient.Outcome.Err)
            assertFalse(signedOut)
            assertEquals(current, app.session)
            assertEquals(current, store.read())
            fixture("reset")
            val restored = MailrsClient(store)
            assertTrue(restored.conversations(MailList.Inbox) is MailrsClient.Outcome.Ok)
        } finally {
            fixture("reset")
            store.clear()
        }
    }
}
