import type { WireWebhook } from '@/wire/schemas/settings'

import { toast } from '@goliapkg/gds'
import { useQuery } from '@tanstack/react-query'
import { useState } from 'react'

import {
  AdminEmptyState,
  AdminErrorState,
  AdminTable,
  AdminTableSkeleton,
  type Column,
} from '@/components/admin-page'
import { ActionButton, SelectField, TextField } from '@/components/ui/form-controls'
import { Panel } from '@/components/ui/panel'
import { type Key, useT } from '@/i18n'
import { SectionPage } from '@/layouts/section-page'
import { errorText } from '@/lib/error-text'
import { queryClient } from '@/lib/query-client'
import { settingsKeys } from '@/lib/query-keys'
import { wireCreateWebhook, wireDeleteWebhook, wireListWebhooks } from '@/wire/endpoints/settings'

import { ConfirmDialog } from './_shared'

/** The events a subscription can name (crates/core-api/src/webhook_events.rs, `ALL`). */
const EVENTS = [
  'mail.received',
  'mail.held',
  'mail.sent',
  'mail.delivered',
  'mail.deferred',
  'mail.bounced',
  'thread.read',
  'thread.archived',
  'thread.trashed',
  'thread.starred',
  'thread.labelled',
  'thread.assigned',
  'calendar.invite_answered',
] as const

export function WebhooksSection() {
  const t = useT()
  const query = useQuery({
    queryKey: settingsKeys.webhooks(),
    queryFn: () => wireListWebhooks().then((items) => [...items]),
  })
  const [adding, setAdding] = useState(false)
  const [form, setForm] = useState({
    event_type: 'mail.received',
    filter_sender: '',
    filter_thread_id: '',
    url: '',
  })
  const [createdSecret, setCreatedSecret] = useState<null | string>(null)
  const [deleteTarget, setDeleteTarget] = useState<null | string>(null)
  const [creating, setCreating] = useState(false)

  const invalidate = () => queryClient.invalidateQueries({ queryKey: settingsKeys.webhooks() })

  const handleCreate = async () => {
    if (!form.url.trim() || creating) return
    setCreating(true)
    try {
      const data = await wireCreateWebhook({
        event_type: form.event_type,
        url: form.url.trim(),
        ...(form.filter_sender.trim() ? { filter_sender: form.filter_sender.trim() } : {}),
        ...(form.filter_thread_id.trim() ? { filter_thread_id: form.filter_thread_id.trim() } : {}),
      })
      toast.success(t('settings.webhooks.created'))
      setCreatedSecret(data.signing_secret)
      setForm({
        event_type: 'mail.received',
        filter_sender: '',
        filter_thread_id: '',
        url: '',
      })
      setAdding(false)
      void invalidate()
    } catch (e) {
      toast.error(errorText(e, t('settings.webhooks.createFailed')))
    } finally {
      setCreating(false)
    }
  }

  const handleDelete = async (id: string) => {
    try {
      await wireDeleteWebhook(id)
      toast.success(t('settings.webhooks.deleted'))
      setDeleteTarget(null)
      void invalidate()
    } catch (e) {
      toast.error(errorText(e, t('settings.webhooks.deleteFailed')))
      setDeleteTarget(null)
    }
  }

  const copyToClipboard = (text: string) => {
    navigator.clipboard.writeText(text).then(() => toast.success(t('settings.copiedToClipboard')))
  }

  const columns: Column<WireWebhook>[] = [
    { header: t('settings.webhooks.url'), key: 'url', cell: (w) => w.url },
    { header: t('settings.webhooks.eventType'), key: 'event', cell: (w) => w.event_type },
    {
      header: t('settings.webhooks.filterSender'),
      key: 'sender',
      cell: (w) => w.filter_sender ?? '—',
    },
    {
      header: t('settings.webhooks.filterThread'),
      key: 'thread',
      cell: (w) => w.filter_thread_id ?? '—',
    },
    { header: t('admin.col.status'), key: 'status', cell: (w) => t(activeLabel(w.active)) },
    {
      align: 'end',
      header: t('admin.col.actions'),
      hideHeader: true,
      key: 'actions',
      cell: (w) => (
        <ActionButton onClick={() => setDeleteTarget(w.id)} variant="destructiveLink">
          {t('settings.rules.delete')}
        </ActionButton>
      ),
    },
  ]
  return (
    <SectionPage
      actions={
        <ActionButton onClick={() => setAdding(true)} variant="primary">
          {t('settings.webhooks.add')}
        </ActionButton>
      }
      title={t('settings.cat.webhooks')}
    >
      {createdSecret && (
        <div className="border-warning bg-warning/10 rounded-lg border p-4" role="status">
          <p className="mb-2 text-sm font-semibold">{t('settings.webhooks.secret')}</p>
          <p className="text-fg-secondary mb-2 text-xs">{t('settings.webhooks.secretOnce')}</p>
          <div className="flex items-center gap-2">
            <code className="bg-bg-secondary flex-1 rounded px-3 py-1.5 font-mono text-sm">
              {createdSecret}
            </code>
            <ActionButton onClick={() => copyToClipboard(createdSecret)} variant="primary">
              {t('common.copy')}
            </ActionButton>
          </div>
          <ActionButton
            className="mt-2"
            density="compact"
            onClick={() => setCreatedSecret(null)}
            variant="mutedLink"
          >
            {t('compose.dismiss')}
          </ActionButton>
        </div>
      )}

      {adding && (
        <Panel className="space-y-3">
          <TextField
            aria-label={t('settings.webhooks.url')}
            autoFocus
            className="w-full"
            onChange={(e) => setForm({ ...form, url: e.target.value })}
            placeholder="https://example.com/webhook"
            type="url"
            value={form.url}
          />
          <div>
            <label className="text-fg-secondary mb-1 block text-xs font-medium">
              {t('settings.webhooks.eventType')}
            </label>
            <SelectField
              aria-label={t('settings.webhooks.eventType')}
              className="w-full"
              onChange={(e) => setForm({ ...form, event_type: e.target.value })}
              value={form.event_type}
            >
              {EVENTS.map((ev) => (
                <option key={ev} value={ev}>
                  {ev}
                </option>
              ))}
            </SelectField>
          </div>
          <TextField
            aria-label={t('settings.webhooks.filterSender')}
            className="w-full"
            onChange={(e) => setForm({ ...form, filter_sender: e.target.value })}
            placeholder={t('settings.webhooks.filterSenderOptional')}
            value={form.filter_sender}
          />
          <TextField
            aria-label={t('settings.webhooks.filterThread')}
            className="w-full"
            onChange={(e) => setForm({ ...form, filter_thread_id: e.target.value })}
            placeholder={t('settings.webhooks.filterThreadOptional')}
            value={form.filter_thread_id}
          />
          <div className="flex gap-2">
            <ActionButton disabled={creating} onClick={handleCreate} variant="primary">
              {t(createLabel(creating))}
            </ActionButton>
            <ActionButton onClick={() => setAdding(false)} variant="secondary">
              {t('common.cancel')}
            </ActionButton>
          </div>
        </Panel>
      )}

      {query.isPending ? (
        <AdminTableSkeleton cols={columns.length} headers={columns.map((c) => c.header)} />
      ) : query.isError ? (
        <AdminErrorState
          error={query.error}
          onRetry={() => void query.refetch()}
          what={t('settings.cat.webhooks')}
        />
      ) : query.data.length ? (
        <AdminTable
          columns={columns}
          label={t('settings.cat.webhooks')}
          rowKey={(w) => w.id}
          rows={query.data}
        />
      ) : (
        !adding && <AdminEmptyState title={t('settings.webhooks.empty')} />
      )}

      {deleteTarget !== null && (
        <ConfirmDialog
          message={t('settings.webhooks.deleteConfirm')}
          onCancel={() => setDeleteTarget(null)}
          onConfirm={() => handleDelete(deleteTarget)}
        />
      )}
    </SectionPage>
  )
}

function activeLabel(active: boolean): Key {
  if (active) return 'settings.active'
  return 'settings.inactive'
}

function createLabel(creating: boolean): Key {
  if (creating) return 'settings.creating'
  return 'settings.create'
}
