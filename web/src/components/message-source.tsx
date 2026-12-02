import { toast } from '@goliapkg/gds'
import { useState } from 'react'

import { ActionButton } from '@/components/ui/form-controls'
import { type Key, useT } from '@/i18n'
import { errorText } from '@/lib/error-text'
import { wireGetMessageSource } from '@/wire/endpoints/mail'

export function MessageSource({ uid }: { uid: number }) {
  const t = useT()
  const [source, setSource] = useState<null | string>(null)
  const [loading, setLoading] = useState(false)

  const load = async () => {
    setLoading(true)
    try {
      setSource(await wireGetMessageSource(uid))
    } catch (e) {
      toast.error(errorText(e, t('source.failed')))
    } finally {
      setLoading(false)
    }
  }

  if (source !== null) {
    return (
      <div className="mt-2">
        <div className="mb-1 flex items-center gap-3">
          <ActionButton density="compact" onClick={() => setSource(null)} variant="mutedLink">
            {t('source.hide')}
          </ActionButton>
          <ActionButton
            density="compact"
            onClick={() => {
              void navigator.clipboard.writeText(source)
              toast.success(t('common.copied'))
            }}
            variant="mutedLink"
          >
            {t('common.copy')}
          </ActionButton>
        </div>
        {/* Monospaced and not re-wrapped: a folded header means
            something, and rewrapping it to the pane width would be
            showing a different message than the one that arrived. */}
        <pre className="bg-bg-secondary text-fg-muted max-h-96 overflow-auto rounded p-2 text-xs">
          {source}
        </pre>
      </div>
    )
  }

  return (
    <ActionButton
      className="mt-2"
      density="compact"
      disabled={loading}
      onClick={() => void load()}
      variant="mutedLink"
    >
      {t(viewLabel(loading))}
    </ActionButton>
  )
}

/**
 * The message as it arrived, headers and all.
 *
 * The one view in this app that shows what the server was given rather
 * than what it made of it — which is where the answer lives when a
 * message landed in Junk, or claims to be from someone it is not.
 * `Authentication-Results` is the line worth finding, and it is near
 * the top.
 *
 * The route has been live since before this client existed and no web
 * page ever called it; iOS gained a viewer this week and this is the
 * other half.
 */

function viewLabel(loading: boolean): Key {
  if (loading) return 'source.loading'
  return 'source.view'
}
