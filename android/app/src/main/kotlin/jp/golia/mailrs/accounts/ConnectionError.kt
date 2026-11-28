package jp.golia.mailrs.accounts

import java.security.cert.CertPathValidatorException
import java.security.cert.CertificateException
import javax.net.ssl.SSLPeerUnverifiedException
import jp.golia.mailrs.R
import jp.golia.mailrs.wire.Texts

internal fun connectionError(error: Exception): String {
    val certificateRejected = generateSequence<Throwable>(error) { it.cause }.any {
        it is CertificateException || it is CertPathValidatorException || it is SSLPeerUnverifiedException
    }
    return if (certificateRejected) Texts.get(R.string.acct_certificate_rejected)
    else error.message ?: error.toString()
}
