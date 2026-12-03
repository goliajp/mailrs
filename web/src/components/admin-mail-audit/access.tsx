import type { ReactNode } from 'react'

import { useMutation } from '@tanstack/react-query'
import { useEffect, useState } from 'react'

import { DirectoryField, DirectoryForm } from '@/components/admin-page/directory-form'
import { ActionButton, TextField } from '@/components/ui/form-controls'
import { useT } from '@/i18n'
import { errorText } from '@/lib/error-text'
import { formatFullDate } from '@/lib/format'
import { http } from '@/lib/http'
import { saveEml } from '@/lib/message-export'
import { z } from '@/lib/zod'
import { wireFetch } from '@/wire/client'
import { adminDelete } from '@/wire/endpoints/admin'

const grantSchema = z.object({ expires_at: z.number(), id: z.string().uuid(), reason: z.string() })
type Grant = z.infer<typeof grantSchema>
export function RawDownload({
  account,
  reason,
  subject,
  uid,
}: {
  account: string
  reason: string
  subject: string
  uid: number
}) {
  const t = useT()
  const download = useMutation({
    mutationFn: async () => {
      const grant = await issue(account, { raw: uid }, reason)
      try {
        const res = await http(
          `/api/admin/audit/messages/${uid}/raw?user=${encodeURIComponent(account)}`,
          { headers: { 'X-Mailrs-Audit-Grant': grant.id } }
        )
        if (!res.ok) throw Error(t('export.failed'))
        saveEml(await res.blob(), uid, subject)
      } finally {
        await revoke(grant.id)
      }
    },
  })
  return (
    <>
      <ActionButton disabled={download.isPending} onClick={() => download.mutate()} variant="link">
        {t('admin.mailAudit.download')}
      </ActionButton>
      {download.error && <span role="alert">{errorText(download.error, t('export.failed'))}</span>}
    </>
  )
}
export function ThreadAccess({
  account,
  children,
  threadId,
}: {
  account: string
  children: (grant: Grant) => ReactNode
  threadId: string
}) {
  const t = useT()
  const [reason, setReason] = useState('')
  const [grant, setGrant] = useState<Grant | null>(null)
  const start = useMutation({
    onSuccess: setGrant,
    mutationFn: () => issue(account, { thread: threadId }, reason.trim()),
  })
  const end = useMutation({ mutationFn: revoke, onSuccess: () => setGrant(null) })
  useEffect(() => {
    if (!grant) return
    const expire = () => {
      if (Date.now() >= grant.expires_at * 1000) setGrant(null)
    }
    const timer = setTimeout(expire, Math.max(0, grant.expires_at * 1000 - Date.now()))
    document.addEventListener('visibilitychange', expire)
    return () => {
      clearTimeout(timer)
      document.removeEventListener('visibilitychange', expire)
    }
  }, [grant])
  if (grant)
    return (
      <>
        <div className="mb-3 flex flex-wrap items-center gap-3">
          <span>
            {t('admin.mailAudit.accessUntil', { time: formatFullDate(grant.expires_at) })}
          </span>
          <ActionButton
            disabled={end.isPending}
            onClick={() => end.mutate(grant.id)}
            variant="secondary"
          >
            {t('admin.mailAudit.endAccess')}
          </ActionButton>
          {end.error && <p role="alert">{errorText(end.error, t('admin.opFailed'))}</p>}
        </div>
        {children(grant)}
      </>
    )
  return (
    <DirectoryForm
      onSubmit={(e) => {
        e.preventDefault()
        if (reason.trim() && !start.isPending) start.mutate()
      }}
    >
      <DirectoryField label={t('admin.mailAudit.reason')}>
        <TextField
          maxLength={500}
          onChange={(e) => setReason(e.target.value)}
          required
          value={reason}
        />
      </DirectoryField>
      <ActionButton disabled={start.isPending || !reason.trim()} type="submit" variant="primary">
        {t('admin.mailAudit.startAccess')}
      </ActionButton>
      {start.error && <p role="alert">{errorText(start.error, t('admin.opFailed'))}</p>}
    </DirectoryForm>
  )
}

function issue(user: string, resource: { raw: number } | { thread: string }, reason: string) {
  return wireFetch(grantSchema, {
    body: { reason, resource, user },
    method: 'POST',
    path: '/management/audit-access',
  })
}

function revoke(id: string) {
  return adminDelete('/management/audit-access/' + encodeURIComponent(id))
}
