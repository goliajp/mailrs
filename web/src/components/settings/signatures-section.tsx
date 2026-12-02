import type { Signature } from './_shared'

import { toast } from '@goliapkg/gds'
import { useQuery } from '@tanstack/react-query'
import { useState } from 'react'

import { ActionButton, ChoiceField, TextAreaField, TextField } from '@/components/ui/form-controls'
import { Panel } from '@/components/ui/panel'
import { SectionHeader } from '@/components/ui/section-header'
import { type Key, useT } from '@/i18n'
import { errorText } from '@/lib/error-text'
import { queryClient } from '@/lib/query-client'
import { settingsKeys } from '@/lib/query-keys'
import {
  wireCreateSignature,
  wireDeleteSignature,
  wireListSignatures,
} from '@/wire/endpoints/settings'

import { ConfirmDialog } from './_shared'

export function SignaturesSection() {
  const t = useT()
  const { data: signatures = [] } = useQuery({
    queryKey: settingsKeys.signatures(),
    queryFn: () => wireListSignatures().then((items) => [...items]),
  })
  const [editing, setEditing] = useState<null | Partial<Signature>>(null)
  const [saving, setSaving] = useState(false)
  const [deleteTarget, setDeleteTarget] = useState<null | number>(null)

  const invalidate = () => queryClient.invalidateQueries({ queryKey: settingsKeys.signatures() })

  const handleSave = async () => {
    if (!editing?.name?.trim()) return
    setSaving(true)
    try {
      await wireCreateSignature({
        html_content: editing.html_content ?? '',
        id: editing.id,
        is_default: editing.is_default ?? false,
        name: editing.name.trim(),
        text_content: editing.text_content ?? '',
      })
      toast.success(t(savedLabel(Boolean(editing.id))))
      setEditing(null)
      void invalidate()
    } catch (e) {
      toast.error(errorText(e, t('settings.signatures.saveFailed')))
    } finally {
      setSaving(false)
    }
  }

  const handleDelete = async (id: number) => {
    try {
      await wireDeleteSignature(id)
      toast.success(t('settings.signatures.deleted'))
      setDeleteTarget(null)
      void invalidate()
    } catch (e) {
      toast.error(errorText(e, t('settings.signatures.deleteFailed')))
      setDeleteTarget(null)
    }
  }

  return (
    <div className="space-y-6">
      <SectionHeader
        actions={
          <ActionButton
            onClick={() =>
              setEditing({
                html_content: '',
                is_default: false,
                name: '',
                text_content: '',
              })
            }
            variant="primary"
          >
            {t('settings.signatures.add')}
          </ActionButton>
        }
        title={t('settings.cat.signatures')}
      />

      {editing && (
        <Panel className="space-y-3">
          <TextField
            aria-label={t('settings.signatures.name')}
            autoFocus
            className="w-full"
            onChange={(e) => setEditing({ ...editing, name: e.target.value })}
            placeholder={t('settings.signatures.name')}
            value={editing.name ?? ''}
          />
          <div>
            <label className="text-fg-secondary mb-1 block text-xs font-medium">
              {t('settings.signatures.text')}
            </label>
            <TextAreaField
              aria-label={t('settings.signatures.text')}
              className="w-full"
              onChange={(e) => setEditing({ ...editing, text_content: e.target.value })}
              rows={3}
              value={editing.text_content ?? ''}
            />
          </div>
          <div>
            <label className="text-fg-secondary mb-1 block text-xs font-medium">
              {t('settings.signatures.html')}
            </label>
            <TextAreaField
              aria-label={t('settings.signatures.html')}
              className="w-full"
              onChange={(e) => setEditing({ ...editing, html_content: e.target.value })}
              rows={3}
              value={editing.html_content ?? ''}
            />
          </div>
          <label className="flex items-center gap-2 text-sm">
            <ChoiceField
              checked={editing.is_default ?? false}
              onChange={(e) => setEditing({ ...editing, is_default: e.target.checked })}
              type="checkbox"
            />
            {t('settings.signatures.defaultSignature')}
          </label>
          <div className="flex gap-2">
            <ActionButton disabled={saving} onClick={handleSave} variant="primary">
              {t(saveLabel(saving))}
            </ActionButton>
            <ActionButton onClick={() => setEditing(null)} variant="secondary">
              {t('common.cancel')}
            </ActionButton>
          </div>
        </Panel>
      )}

      {signatures.length === 0 && !editing && (
        <p className="text-fg-muted text-sm">{t('settings.signatures.empty')}</p>
      )}

      {signatures.map((sig) => (
        <Panel key={sig.id}>
          <div className="flex items-start justify-between">
            <div>
              <span className="text-sm font-medium">{sig.name}</span>
              {sig.is_default && (
                <span className="bg-success/10 text-success ml-2 rounded-full px-2 py-0.5 text-xs">
                  {t('settings.signatures.default')}
                </span>
              )}
              {sig.text_content && (
                <p className="text-fg-muted mt-1 text-xs whitespace-pre-wrap">
                  {sig.text_content.slice(0, 120)}
                  {sig.text_content.length > 120 ? '...' : ''}
                </p>
              )}
            </div>
            <div className="flex gap-2">
              <ActionButton className="text-xs" onClick={() => setEditing(sig)} variant="link">
                {t('settings.signatures.edit')}
              </ActionButton>
              <ActionButton
                className="text-xs"
                onClick={() => setDeleteTarget(sig.id)}
                variant="destructiveLink"
              >
                {t('settings.rules.delete')}
              </ActionButton>
            </div>
          </div>
        </Panel>
      ))}

      {deleteTarget !== null && (
        <ConfirmDialog
          message={t('settings.signatures.deleteConfirm')}
          onCancel={() => setDeleteTarget(null)}
          onConfirm={() => handleDelete(deleteTarget)}
        />
      )}
    </div>
  )
}

function savedLabel(existing: boolean): Key {
  if (existing) return 'settings.signatures.updated'
  return 'settings.signatures.created'
}

function saveLabel(saving: boolean): Key {
  if (saving) return 'settings.saving'
  return 'settings.save'
}
