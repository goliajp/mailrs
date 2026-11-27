package jp.golia.mailrs.wire

import jp.golia.mailrs.R
import okhttp3.Request

/** What a refused write says: the person decides whether to try again. */
val RESTARTING: String get() = Texts.get(R.string.error_restarting)

private const val MAX_WAIT_MS = 30_000L

/**
 * A 503: the server restarting during a deploy. A read is sent once more
 * after the `Retry-After` the server gives. A write is never repeated —
 * sending, moving or deleting twice could do it twice — and says so instead.
 */
internal fun MailrsClient.restarting(
    request: Request,
    retryAfter: String?,
    retried: Boolean,
): MailrsClient.Outcome<String> {
    if (request.method != "GET" || retried) return MailrsClient.Outcome.Err(RESTARTING, "restarting")
    Thread.sleep(retryAfterMs(retryAfter))
    if (!canRetry(request)) return MailrsClient.Outcome.Err(Texts.get(R.string.error_not_signed_in))
    return send(request, retried = true)
}

internal fun retryAfterMs(header: String?): Long {
    val value = header?.trim().orEmpty()
    if (value.isEmpty() || value.any { it !in '0'..'9' }) return 5_000L
    val digits = value.trimStart('0')
    if (digits.isEmpty()) return 5_000L
    if (digits.length > 2) return MAX_WAIT_MS
    return minOf(digits.toLong() * 1000, MAX_WAIT_MS)
}
