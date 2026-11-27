// A login can resume a mailbox view or a server-side authorization request.
export function loginReturnUrl(value: null | string, origin: string): null | string {
  if (!value) return null
  try {
    const url = new URL(value, origin)
    if (
      (url.protocol === 'https:' || url.protocol === 'http:') &&
      url.origin === origin &&
      !url.username &&
      !url.password
    ) {
      return url.href
    }
  } catch {
    // An invalid destination falls back to the inbox after sign-in.
  }
  return null
}
