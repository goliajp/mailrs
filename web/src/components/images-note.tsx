import { ActionButton } from '@/components/ui/form-controls'
import { useT } from '@/i18n'
const NOTE = 'border-border bg-bg-secondary text-fg-secondary border-b px-3 py-2 text-xs'

/** Above mail in Junk or held, whose images are not fetched unless asked. */
export function ImagesHeldNote({ onShow }: { onShow: () => void }) {
  const t = useT()
  return (
    <p className={NOTE}>
      {t('images.heldNote')}{' '}
      <ActionButton onClick={onShow} type="button" variant="link">
        {t('images.showAnyway')}
      </ActionButton>
    </p>
  )
}

/** Above a message whose images the settings keep from showing. */
export function ImagesHiddenNote({
  mode,
  onShow,
  onTrust,
  sender,
}: {
  mode: string
  onShow: () => void
  onTrust?: () => void
  sender?: string
}) {
  const t = useT()
  if (mode === 'never') {
    return <p className={NOTE}>{t('images.hiddenBySettings')}</p>
  }
  return (
    <p className={NOTE}>
      {t('images.hidden')}{' '}
      <ActionButton onClick={onShow} type="button" variant="link">
        {t('images.show')}
      </ActionButton>
      {onTrust && sender && (
        <>
          {' · '}
          <ActionButton onClick={onTrust} type="button" variant="link">
            {t('images.alwaysFrom', { sender })}
          </ActionButton>
        </>
      )}
    </p>
  )
}

const WAIT_TEXT = { loading: 'images.loading', missing: 'images.missing' } as const

/** Above a message whose images the server is fetching now, or gave up on. */
export function ImagesWaitNote({ state }: { state: keyof typeof WAIT_TEXT }) {
  const t = useT()
  return (
    <p className={NOTE} role="status">
      {t(WAIT_TEXT[state])}
    </p>
  )
}

/** Above a message whose trackers were taken out: who wanted to know it was read. */
export function TrackersNote({ count, hosts }: { count: number; hosts: string[] }) {
  const t = useT()
  const named = hosts.filter((h) => h !== '')
  return (
    <p className={NOTE} title={t('trackers.explain')}>
      {t('trackers.blocked', { count })}
      {named.length > 0 && <> · {named.join(', ')}</>}
    </p>
  )
}
