// WebKit can retain a failed module preload across a document reload.
const failedModules = new Set<string>()

export async function reloadRoute() {
  if (failedModules.size) {
    await Promise.allSettled(
      [...failedModules].map(async (url) => {
        // Static module bytes bypass the authenticated JSON API client.
        // eslint-disable-next-line no-restricted-globals
        const response = await fetch(url, { cache: 'reload', signal: AbortSignal.timeout(5000) })
        await response.arrayBuffer()
      })
    )
  }
  location.reload()
}

export function trackFailedModulePreloads() {
  window.addEventListener(
    'error',
    ({ target }) => {
      if (
        target instanceof HTMLLinkElement &&
        target.relList.contains('modulepreload') &&
        new URL(target.href, location.href).origin === location.origin
      ) {
        failedModules.add(target.href)
      }
    },
    true
  )
}
