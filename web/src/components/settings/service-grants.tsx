import { useQuery } from '@tanstack/react-query'
import { useState } from 'react'

import {
  AdminEmptyState,
  AdminErrorState,
  AdminTable,
  AdminTableSkeleton,
  type Column,
  ConfirmAction,
} from '@/components/admin-page'
import { Copyable } from '@/components/copy-button'
import { ActionButton, ChoiceField, TextField } from '@/components/ui/form-controls'
import { Panel } from '@/components/ui/panel'
import { useT } from '@/i18n'
import { formatFullDate } from '@/lib/format'
import { settingsKeys } from '@/lib/query-keys'
import { z } from '@/lib/zod'
import { wireFetch } from '@/wire/client'

import { Field, SubsectionHeading } from './_shared'
import { CreatedKeyPanel } from './api-keys/created-key-panel'

const actions = ['list_conversations', 'read_conversation', 'send_mail'] as const
const status = ['active', 'expired', 'retired', 'restored', 'revoked'] as const
const row = z.object({
  actions: z.array(z.enum(actions)),
  credential_id: z.string().nullable(),
  expires_at: z.number(),
  id: z.string(),
  send_as: z.array(z.string()).default([]),
  service_id: z.string(),
  service_name: z.string(),
  status: z.enum(status),
})
type Grant = z.infer<typeof row>
const endpoint = '/auth/service-grants'
const page = z.object({ items: z.array(row) })
const issued = z.object({ credential_id: z.string(), secret: z.string() })
type Draft = {
  actions: Grant['actions']
  expires: string
  id: string
  sendAs: string
  service: string
}

export function ServiceGrants() {
  const t = useT()
  const list = useQuery({
    queryKey: settingsKeys.serviceGrants(),
    queryFn: ({ signal }) => wireFetch(page, { path: endpoint, signal }),
  })
  const [draft, setDraft] = useState<Draft | null>(null)
  const [pending, setPending] = useState(false)
  const [error, setError] = useState('')
  const [secret, setSecret] = useState<null | { id: string; key: string; prefix: string }>(null)
  const [confirm, setConfirm] = useState<null | { mode: 'revoke' | 'rotate'; row: Grant }>(null)
  const run = async (operation: () => Promise<void>) => {
    if (pending) return
    setPending(true)
    setError('')
    try {
      await operation()
      setConfirm(null)
    } catch (e) {
      setError(e instanceof Error ? e.message : t('settings.unknownError'))
      setConfirm(null)
    } finally {
      await list.refetch()
      setPending(false)
    }
  }
  const issue = async (entry: Grant) => {
    setSecret(null)
    const reply = await wireFetch(issued, {
      body: { previous_credential_id: entry.credential_id },
      method: 'POST',
      path: endpoint + '/' + entry.id + '/credential',
    })
    setSecret({ id: reply.credential_id, key: reply.secret, prefix: reply.credential_id })
  }
  const columns: Column<Grant>[] = [
    {
      header: t('admin.services.title'),
      key: 'service',
      cell: (g) => (
        <>
          <strong>{g.service_name}</strong> <Copyable value={g.service_id}>{g.service_id}</Copyable>
        </>
      ),
    },
    {
      header: t('services.actions'),
      key: 'actions',
      cell: (g) => [...g.actions.map((a) => t(`services.${a}`)), ...g.send_as].join(' · '),
    },
    { header: t('services.expires'), key: 'expires', cell: (g) => formatFullDate(g.expires_at) },
    { header: t('admin.col.status'), key: 'status', cell: (g) => t(`services.${g.status}`) },
    {
      header: t('admin.col.actions'),
      key: 'manage',
      cell: (g) =>
        g.status === 'active' && (
          <>
            <ActionButton
              disabled={pending}
              onClick={() =>
                g.credential_id ? setConfirm({ mode: 'rotate', row: g }) : void run(() => issue(g))
              }
              variant="link"
            >
              {t(g.credential_id ? 'services.rotate' : 'services.issue')}
            </ActionButton>{' '}
            <ActionButton
              disabled={pending}
              onClick={() => setConfirm({ mode: 'revoke', row: g })}
              variant="destructiveLink"
            >
              {t('services.revoke')}
            </ActionButton>
          </>
        ),
    },
  ]
  return (
    <section aria-label={t('services.title')}>
      <SubsectionHeading title={t('services.title')} />
      {!draft && (
        <ActionButton
          disabled={pending}
          onClick={() =>
            setDraft({ actions: [], expires: '', id: crypto.randomUUID(), sendAs: '', service: '' })
          }
          variant="outline"
        >
          {t('services.grant')}
        </ActionButton>
      )}
      {draft && (
        <Panel
          as="form"
          onSubmit={(event) => {
            event.preventDefault()
            void run(async () => {
              await wireFetch(row, {
                body: {
                  actions: draft.actions,
                  expires_at: Math.floor(new Date(draft.expires).getTime() / 1000),
                  ...(draft.actions.includes('send_mail') && draft.sendAs.trim()
                    ? {
                        send_as: draft.sendAs
                          .split(',')
                          .map((a) => a.trim())
                          .filter(Boolean),
                      }
                    : {}),
                  service_id: draft.service.trim(),
                },
                method: 'PUT',
                path: endpoint + '/' + draft.id,
              })
              setDraft(null)
            })
          }}
        >
          <Field htmlFor="service-consent-id" label={t('admin.services.id')}>
            <TextField
              disabled={pending}
              id="service-consent-id"
              onChange={(e) => setDraft({ ...draft, service: e.target.value })}
              required
              value={draft.service}
            />
          </Field>
          <Field htmlFor="service-consent-expiry" label={t('services.expires')}>
            <TextField
              disabled={pending}
              id="service-consent-expiry"
              onChange={(e) => setDraft({ ...draft, expires: e.target.value })}
              required
              type="datetime-local"
              value={draft.expires}
            />
          </Field>
          {actions.map((a) => (
            <Field htmlFor={'grant-' + a} key={a} label={t(`services.${a}`)}>
              <ChoiceField
                checked={draft.actions.includes(a)}
                disabled={pending}
                id={'grant-' + a}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    actions: e.target.checked
                      ? [...draft.actions, a]
                      : draft.actions.filter((x) => x !== a),
                  })
                }
                type="checkbox"
              />
            </Field>
          ))}
          {draft.actions.includes('send_mail') && (
            <Field htmlFor="service-consent-senders" label={t('services.sendAs')}>
              <TextField
                disabled={pending}
                id="service-consent-senders"
                multiple
                onChange={(e) => setDraft({ ...draft, sendAs: e.target.value })}
                type="email"
                value={draft.sendAs}
              />
            </Field>
          )}
          <ActionButton disabled={pending || !draft.actions.length} type="submit" variant="primary">
            {t('services.grant')}
          </ActionButton>
          <ActionButton
            disabled={pending}
            onClick={() => setDraft(null)}
            type="button"
            variant="secondary"
          >
            {t('common.cancel')}
          </ActionButton>
        </Panel>
      )}
      {error && <p role="alert">{error}</p>}
      {secret && <CreatedKeyPanel created={secret} onDismiss={() => setSecret(null)} service />}
      {list.isPending ? (
        <AdminTableSkeleton cols={5} />
      ) : list.isError ? (
        <AdminErrorState
          error={list.error}
          onRetry={() => void list.refetch()}
          what={t('services.title')}
        />
      ) : list.data.items.length ? (
        <AdminTable
          columns={columns}
          label={t('services.title')}
          rowKey={(g) => g.id}
          rows={list.data.items}
        />
      ) : (
        <AdminEmptyState title={t('services.empty')} />
      )}
      {confirm && (
        <ConfirmAction
          confirmLabel={t('common.confirm')}
          consequence={t('services.ends', { name: confirm.row.service_name })}
          onCancel={() => setConfirm(null)}
          onConfirm={() =>
            void run(async () => {
              if (confirm.mode === 'rotate') await issue(confirm.row)
              else {
                await wireFetch(z.undefined(), {
                  allowEmpty: true,
                  method: 'DELETE',
                  path: endpoint + '/' + confirm.row.id,
                })
                setSecret(null)
              }
            })
          }
          pending={pending}
          title={t(confirm.mode === 'revoke' ? 'services.revoke' : 'services.rotate')}
        />
      )}
    </section>
  )
}
