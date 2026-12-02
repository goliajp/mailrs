import type { WireSession } from '@/wire/schemas/sessions'

import { toast } from '@goliapkg/gds'
import { useQuery } from '@tanstack/react-query'

import { ActionButton } from '@/components/ui/form-controls'
import { Panel } from '@/components/ui/panel'
import { useDateTime, useT } from '@/i18n'
import { queryClient } from '@/lib/query-client'
import { device } from '@/lib/user-agent'
import { wireEndOtherSessions, wireEndSession, wireListSessions } from '@/wire/endpoints/sessions'

import { SubsectionHeading } from './_shared'
import { errorText } from './rules-shared'

const sessionsKey = ['settings', 'sessions'] as const

/**
 * Where this account is signed in. A session that is not the reader's can
 * be signed out here; the reader is also mailed when a new device signs in.
 */
export function SessionsCard() {
  const t = useT()
  const query = useQuery({
    queryKey: sessionsKey,
    queryFn: ({ signal }) => wireListSessions(signal),
  })
  const refresh = () => queryClient.invalidateQueries({ queryKey: sessionsKey })
  const end = async (id: string) => {
    try {
      await wireEndSession(id)
      toast.success(t('sessions.signedOut'))
    } catch (e) {
      toast.error(errorText(e))
    } finally {
      void refresh()
    }
  }
  const endOthers = async () => {
    try {
      const { ended } = await wireEndOtherSessions()
      toast.success(t('sessions.signedOutOthers', { n: ended }))
    } catch (e) {
      toast.error(errorText(e))
    } finally {
      void refresh()
    }
  }
  return (
    <div className="space-y-3">
      <SubsectionHeading title={t('sessions.title')} />
      {query.isError || (!query.data && query.fetchStatus !== 'fetching') ? (
        <div className="flex items-center gap-2 text-sm" role="alert">
          {t('sessions.unavailable')}
          <ActionButton onClick={() => void query.refetch()} type="button" variant="secondary">
            {t('common.retry')}
          </ActionButton>
        </div>
      ) : query.data?.length ? (
        <Panel as="ul">
          {query.data.map((s) => (
            <SessionRow key={s.id} onEnd={() => end(s.id)} session={s} />
          ))}
        </Panel>
      ) : (
        <p className="text-fg-muted text-sm" role="status">
          {t(query.data ? 'sessions.empty' : 'common.loading')}
        </p>
      )}
      {!query.isError && query.data && query.data.length > 1 && (
        <ActionButton onClick={endOthers} type="button" variant="secondary">
          {t('sessions.signOutOthers')}
        </ActionButton>
      )}
    </div>
  )
}

function SessionRow({ onEnd, session }: { onEnd: () => void; session: WireSession }) {
  const t = useT()
  const dateTime = useDateTime()
  return (
    <li className="flex items-center justify-between gap-3 px-4 py-3 text-sm">
      <div className="min-w-0">
        <p className="truncate font-medium">
          {device(session.user_agent)}
          {session.current && (
            <span className="text-success ml-2 text-xs">{t('sessions.thisDevice')}</span>
          )}
        </p>
        <p className="text-fg-muted truncate text-xs">
          {t('sessions.where', {
            ip: session.ip || t('sessions.unknownAddress'),
            when: dateTime(session.last_seen),
          })}
        </p>
      </div>
      {!session.current && (
        <ActionButton onClick={onEnd} type="button" variant="secondary">
          {t('sessions.signOut')}
        </ActionButton>
      )}
    </li>
  )
}
