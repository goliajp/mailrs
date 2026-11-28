package jp.golia.mailrs.accounts

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import androidx.test.core.app.ApplicationProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import java.security.KeyStore
import java.util.UUID
import javax.crypto.KeyGenerator
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class AccountCredentialTest {
    @Test fun failedEncryptionPreservesSettingsAndPasswordUntilRetry() {
        val context = ApplicationProvider.getApplicationContext<Context>()
        val store = AccountStore(context)
        val alias = "mailrs.test." + UUID.randomUUID()
        val account = MailAccount.make("reader-${UUID.randomUUID()}@example.test", "Original")
        val replacement = account.copy(displayName = "Replacement")
        val keystore = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        try {
            // An HMAC key cannot encrypt an AES-GCM password.
            KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_HMAC_SHA256, "AndroidKeyStore").apply {
                init(KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_SIGN).build())
                generateKey()
            }
            val unavailable = AccountStore(context, alias)
            assertFalse(unavailable.saveVerifiedAccount(account, "first-fixture"))
            assertFalse(store.load().any { it.id == account.id })
            assertTrue(store.saveVerifiedAccount(account, "first-fixture"))
            assertFalse(unavailable.saveVerifiedAccount(replacement, "second-fixture"))
            assertEquals(account, store.load().single { it.id == account.id })
            assertEquals("first-fixture", store.secret(account.id))
            assertTrue(store.saveVerifiedAccount(replacement, "second-fixture"))
            assertEquals(replacement, store.load().single { it.id == account.id })
            assertEquals("second-fixture", store.secret(account.id))
        } finally {
            keystore.deleteEntry(alias)
            store.remove(account.id)
        }
    }
}
