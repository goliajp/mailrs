import { toast } from '@goliapkg/gds'
import { useAtom } from 'jotai'
import { Check, Trash2 } from 'lucide-react'
import { useState } from 'react'

import { LabelDot } from '@/components/label-chip'
import { MobileModal } from '@/components/mobile-modal'
import { ActionButton, TextField } from '@/components/ui/form-controls'
import { useConversationRows } from '@/hooks/use-current-list'
import {
  useCreateLabel,
  useDeleteLabel,
  useLabels,
  useSetThreadLabel,
  useUpdateLabel,
} from '@/hooks/use-labels'
import { type Key, useT } from '@/i18n'
import { labelColor } from '@/lib/label-colors'
import { labelPickerAtom } from '@/store/ui'
import { LABEL_COLORS, type WireLabel } from '@/wire/schemas/labels'

/**
 * Put labels on the conversations it was opened for, make a new one, or
 * rename, recolour and delete them. A label is ticked when every one of the
 * conversations has it.
 */
export function LabelPicker() {
  const t = useT()
  const [open, setOpen] = useAtom(labelPickerAtom)
  const [managing, setManaging] = useState(false)
  const close = () => {
    setOpen(null)
    setManaging(false)
  }
  if (!open) return null
  return (
    <MobileModal onClose={close} open>
      <div className="bg-surface border-border mx-4 w-full max-w-sm rounded-xl border p-4 shadow-xl">
        <div className="mb-3 flex items-center justify-between">
          <h3 className="text-fg text-sm font-semibold">{t(title(managing))}</h3>
          <ActionButton
            className="text-xs"
            onClick={() => setManaging(!managing)}
            type="button"
            variant="link"
          >
            {t(switchLabel(managing))}
          </ActionButton>
        </div>
        {managing && <ManageLabels />}
        {!managing && <ApplyLabels threadIds={open.threadIds} />}
      </div>
    </MobileModal>
  )
}

function ApplyLabels({ threadIds }: { threadIds: string[] }) {
  const t = useT()
  const { data: labels = [] } = useLabels()
  const { rows } = useConversationRows()
  const setLabel = useSetThreadLabel()
  const create = useCreateLabel()
  const [name, setName] = useState('')
  const picked = rows.filter((r) => threadIds.includes(r.thread_id))
  const onAll = (id: string) =>
    picked.length > 0 && picked.every((r) => (r.labels ?? []).includes(id))
  const toggle = (l: WireLabel) =>
    setLabel.mutate(
      { id: l.id, on: !onAll(l.id), threadIds },
      { onError: (e) => toast.error(errorText(e)) }
    )
  const add = () =>
    create.mutate(
      { color: 'gray', name },
      {
        onError: (e) => toast.error(errorText(e)),
        onSuccess: (l) => {
          setName('')
          setLabel.mutate({ id: l.id, on: true, threadIds })
        },
      }
    )
  return (
    <div>
      <ul className="max-h-72 overflow-y-auto">
        {labels.map((l) => (
          <li key={l.id}>
            <ActionButton
              aria-checked={onAll(l.id)}
              onClick={() => toggle(l)}
              role="menuitemcheckbox"
              type="button"
              variant="menuItem"
            >
              <span className="flex h-4 w-4 items-center justify-center">
                {onAll(l.id) && <Check className="h-3.5 w-3.5" />}
              </span>
              <LabelDot color={l.color} />
              <span className="truncate">{l.name}</span>
            </ActionButton>
          </li>
        ))}
        {labels.length === 0 && (
          <li className="text-fg-muted px-2 py-1.5 text-sm">{t('labels.empty')}</li>
        )}
      </ul>
      <form
        className="border-border mt-3 flex gap-2 border-t pt-3"
        onSubmit={(e) => {
          e.preventDefault()
          if (name.trim()) add()
        }}
      >
        <TextField
          aria-label={t('labels.new')}
          className="flex-1"
          onChange={(e) => setName(e.target.value)}
          placeholder={t('labels.new')}
          value={name}
        />
        <ActionButton disabled={!name.trim() || create.isPending} type="submit" variant="primary">
          {t('appPasswords.create')}
        </ActionButton>
      </form>
    </div>
  )
}

function errorText(err: unknown): string {
  if (err instanceof Error) return err.message
  return 'Something went wrong'
}

function ManageLabels() {
  const t = useT()
  const { data: labels = [] } = useLabels()
  return (
    <ul className="max-h-80 space-y-2 overflow-y-auto">
      {labels.map((l) => (
        <ManageRow key={l.id} label={l} />
      ))}
      {labels.length === 0 && <li className="text-fg-muted text-sm">{t('labels.empty')}</li>}
    </ul>
  )
}

function ManageRow({ label }: { label: WireLabel }) {
  const t = useT()
  const update = useUpdateLabel()
  const remove = useDeleteLabel()
  const [name, setName] = useState(label.name)
  const [asking, setAsking] = useState(false)
  const save = (change: { color?: string; name?: string }) =>
    update.mutate({ change, id: label.id }, { onError: (e) => toast.error(errorText(e)) })
  return (
    <li className="border-border rounded-md border p-2">
      <div className="flex items-center gap-2">
        <TextField
          aria-label={t('labels.nameOf', { name: label.name })}
          className="flex-1"
          onBlur={() => {
            if (name.trim() && name !== label.name) save({ name })
          }}
          onChange={(e) => setName(e.target.value)}
          value={name}
        />
        <ActionButton
          aria-label={t('labels.deleteNamed', { name: label.name })}
          className="size-7"
          onClick={() => setAsking(true)}
          type="button"
          variant="destructiveIcon"
        >
          <Trash2 className="h-4 w-4" />
        </ActionButton>
      </div>
      <div className="mt-2 flex gap-1.5">
        {LABEL_COLORS.map((c) => (
          <ActionButton
            aria-label={c}
            aria-pressed={label.color === c}
            key={c}
            onClick={() => save({ color: c })}
            style={{ backgroundColor: labelColor(c) }}
            type="button"
            variant="swatch"
          />
        ))}
      </div>
      {asking && (
        <div className="mt-2 text-xs">
          <p className="text-fg-secondary">{t('labels.deleteConfirm', { name: label.name })}</p>
          <div className="mt-1.5 flex justify-end gap-2">
            <ActionButton
              density="compact"
              onClick={() => setAsking(false)}
              type="button"
              variant="secondary"
            >
              {t('common.cancel')}
            </ActionButton>
            <ActionButton
              onClick={() => remove.mutate(label.id, { onError: (e) => toast.error(errorText(e)) })}
              type="button"
              variant="danger"
            >
              {t('labels.delete')}
            </ActionButton>
          </div>
        </div>
      )}
    </li>
  )
}

function switchLabel(managing: boolean): Key {
  if (managing) return 'common.done'
  return 'labels.manage'
}

function title(managing: boolean): Key {
  if (managing) return 'labels.manageTitle'
  return 'labels.title'
}
