import { toast } from '@goliapkg/gds'
import { useQuery } from '@tanstack/react-query'
import { useState } from 'react'

import { ActionButton, TextAreaField, TextField } from '@/components/ui/form-controls'
import { Panel } from '@/components/ui/panel'
import { SectionHeader } from '@/components/ui/section-header'
import { useT } from '@/i18n'
import { errorText } from '@/lib/error-text'
import { queryClient } from '@/lib/query-client'
import { mailKeys } from '@/lib/query-keys'
import {
  wireCreateTemplate,
  wireDeleteTemplate,
  wireListTemplates,
} from '@/wire/endpoints/templates'

import { ConfirmDialog } from './_shared'

/** Templates the composer offers in its "Template" picker; the same list, so a change shows there at once. */
export function TemplatesSection() {
  const t = useT()
  const { data: templates = [], isLoading } = useQuery({
    queryKey: mailKeys.templates(),
    queryFn: ({ signal }) => wireListTemplates(signal),
  })
  const [name, setName] = useState('')
  const [subject, setSubject] = useState('')
  const [body, setBody] = useState('')
  const [saving, setSaving] = useState(false)
  const [deleting, setDeleting] = useState<null | number>(null)

  const refresh = () => queryClient.invalidateQueries({ queryKey: mailKeys.templates() })

  const create = async () => {
    setSaving(true)
    try {
      await wireCreateTemplate({ name: name.trim(), subject, text_body: body })
      setName('')
      setSubject('')
      setBody('')
      toast.success(t('settings.templates.saved'))
      void refresh()
    } catch (e) {
      toast.error(errorText(e, t('settings.templates.saveFailed')))
    } finally {
      setSaving(false)
    }
  }

  const remove = async (id: number) => {
    setDeleting(null)
    try {
      await wireDeleteTemplate(id)
      void refresh()
    } catch (e) {
      toast.error(errorText(e, t('settings.templates.deleteFailed')))
    }
  }

  return (
    <div className="space-y-6">
      <SectionHeader subtitle={t('settings.templates.intro')} title={t('settings.cat.templates')} />

      <Panel className="space-y-3">
        <TextField
          aria-label={t('settings.templates.name')}
          className="w-full"
          maxLength={100}
          onChange={(e) => setName(e.target.value)}
          placeholder={t('settings.templates.name')}
          value={name}
        />
        <TextField
          aria-label={t('settings.templates.subject')}
          className="w-full"
          onChange={(e) => setSubject(e.target.value)}
          placeholder={t('settings.templates.subject')}
          value={subject}
        />
        <TextAreaField
          aria-label={t('settings.templates.body')}
          className="min-h-32 w-full font-mono"
          onChange={(e) => setBody(e.target.value)}
          placeholder={t('settings.templates.bodyPlaceholder')}
          value={body}
        />
        <ActionButton
          disabled={saving || name.trim() === '' || body.trim() === ''}
          onClick={create}
          type="button"
          variant="primary"
        >
          {t('settings.templates.add')}
        </ActionButton>
      </Panel>

      {isLoading && <p className="text-fg-muted text-sm">{t('common.loading')}</p>}
      {!isLoading && templates.length === 0 && (
        <p className="text-fg-muted text-sm">{t('settings.templates.empty')}</p>
      )}
      <ul className="space-y-2">
        {templates.map((tpl) => (
          <Panel as="li" className="flex items-start justify-between gap-4" key={tpl.id}>
            <div className="min-w-0">
              <p className="truncate text-sm font-medium">{tpl.name}</p>
              {tpl.subject && <p className="text-fg-secondary truncate text-xs">{tpl.subject}</p>}
              <p className="text-fg-muted mt-1 line-clamp-2 text-xs whitespace-pre-wrap">
                {tpl.text_body}
              </p>
            </div>
            <ActionButton
              aria-label={t('settings.templates.deleteNamed', { name: tpl.name })}
              density="compact"
              onClick={() => setDeleting(tpl.id)}
              type="button"
              variant="destructiveLink"
            >
              {t('labels.delete')}
            </ActionButton>
          </Panel>
        ))}
      </ul>
      {deleting !== null && (
        <ConfirmDialog
          message={t('settings.templates.deleteConfirm')}
          onCancel={() => setDeleting(null)}
          onConfirm={() => void remove(deleting)}
        />
      )}
    </div>
  )
}
