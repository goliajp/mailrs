import type { AgentKey } from '../_shared'
import type { SortDir, SortField } from './table-model'

import { ArrowDown, ArrowUp, ChevronsUpDown, Trash2 } from 'lucide-react'
import { useEffect, useRef } from 'react'

import { ActionButton, ChoiceField } from '@/components/ui/form-controls'
import { useT } from '@/i18n'

import { CopyButton } from './copy-button'
import { formatAbsolute, formatRelative, parseEpochSeconds } from './format'
import { describeScopes } from './scopes'

const CELL = 'border-border/60 border-b px-3 py-2.5 align-middle'

/**
 * The API keys data grid. Header cells are sticky against the table's own
 * scrollport so the column meaning survives a long page.
 */
export function KeyTable({
  now,
  onRevoke,
  onSort,
  onToggleAll,
  onToggleRow,
  rows,
  selected,
  sortDir,
  sortField,
}: {
  now: Date
  onRevoke: (key: AgentKey) => void
  onSort: (field: SortField) => void
  onToggleAll: (checked: boolean) => void
  onToggleRow: (id: string, checked: boolean) => void
  rows: readonly AgentKey[]
  selected: ReadonlySet<string>
  sortDir: SortDir
  sortField: SortField
}) {
  const t = useT()
  const allChecked = rows.length > 0 && rows.every((row) => selected.has(row.id))
  const someChecked = rows.some((row) => selected.has(row.id))

  return (
    <div className="border-border overflow-hidden rounded-lg border">
      <div className="max-h-[60vh] overflow-auto">
        <table className="w-full border-separate border-spacing-0 text-left">
          <thead>
            <tr className="bg-bg-secondary sticky top-0 z-10">
              <th className={`${CELL} w-10`} scope="col">
                <HeaderCheckbox
                  checked={allChecked}
                  indeterminate={someChecked && !allChecked}
                  onChange={onToggleAll}
                />
              </th>
              <SortHeader
                dir={sortDir}
                field="name"
                label={t('settings.rules.name')}
                onSort={onSort}
                sortField={sortField}
              />
              <SortHeader
                dir={sortDir}
                field="prefix"
                label={t('settings.apiKeys.col.key')}
                onSort={onSort}
                sortField={sortField}
              />
              <SortHeader
                dir={sortDir}
                field="scopes"
                label={t('settings.apiKeys.access')}
                onSort={onSort}
                sortField={sortField}
              />
              <SortHeader
                dir={sortDir}
                field="created"
                label={t('settings.apiKeys.col.created')}
                onSort={onSort}
                sortField={sortField}
              />
              <SortHeader
                dir={sortDir}
                field="id"
                label={t('settings.apiKeys.col.id')}
                onSort={onSort}
                sortField={sortField}
              />
              <th className={`${CELL} w-24`} scope="col">
                <span className="sr-only">{t('settings.apiKeys.col.actions')}</span>
              </th>
            </tr>
          </thead>
          <tbody>
            {rows.map((row) => (
              <KeyRow
                key={row.id}
                now={now}
                onRevoke={() => onRevoke(row)}
                onToggle={(checked) => onToggleRow(row.id, checked)}
                row={row}
                selected={selected.has(row.id)}
              />
            ))}
          </tbody>
        </table>
      </div>
    </div>
  )
}

function ariaSort(active: boolean, dir: SortDir): 'ascending' | 'descending' | 'none' {
  if (!active) return 'none'
  if (dir === 'asc') return 'ascending'
  return 'descending'
}

function CreatedCell({ now, raw }: { now: Date; raw: string }) {
  const date = parseEpochSeconds(raw)
  if (!date) return <span className="text-fg-muted">—</span>
  return (
    <span className="flex flex-col leading-tight">
      <span className="tabular-nums select-text">{formatAbsolute(date)}</span>
      <span className="text-fg-muted text-mini">{formatRelative(date, now)}</span>
    </span>
  )
}

function HeaderCheckbox({
  checked,
  indeterminate,
  onChange,
}: {
  checked: boolean
  indeterminate: boolean
  onChange: (checked: boolean) => void
}) {
  const t = useT()
  const ref = useRef<HTMLInputElement>(null)

  useEffect(() => {
    if (ref.current) ref.current.indeterminate = indeterminate
  }, [indeterminate])

  return (
    <ChoiceField
      aria-label={t('settings.apiKeys.selectPage')}
      checked={checked}
      onChange={(e) => onChange(e.target.checked)}
      ref={ref}
      type="checkbox"
    />
  )
}

function KeyRow({
  now,
  onRevoke,
  onToggle,
  row,
  selected,
}: {
  now: Date
  onRevoke: () => void
  onToggle: (checked: boolean) => void
  row: AgentKey
  selected: boolean
}) {
  const t = useT()
  return (
    <tr className={rowClass(selected)}>
      <td className={CELL}>
        <ChoiceField
          aria-label={t('settings.apiKeys.selectRow', { name: row.name })}
          checked={selected}
          onChange={(e) => onToggle(e.target.checked)}
          type="checkbox"
        />
      </td>
      <td className={`${CELL} text-sm font-medium select-text`}>
        {row.name}
        {row.expires_at && (
          <div className="text-fg-muted text-xs">
            {t('settings.apiKeys.expiresAt', { time: formatAbsolute(new Date(row.expires_at)) })}
          </div>
        )}
      </td>
      <td className={CELL}>
        <span className="flex items-center gap-1">
          <code className="text-fg-secondary text-mid font-mono select-text">{row.prefix}</code>
          <span className="text-fg-muted text-mid font-mono">…</span>
          <CopyButton label={t('settings.apiKeys.prefixLabel')} value={row.prefix} />
        </span>
      </td>
      <td className={CELL}>
        <ScopeBadge scopes={row.scopes} />
      </td>
      <td className={`${CELL} text-mid`}>
        <CreatedCell now={now} raw={row.created_at} />
      </td>
      <td className={`${CELL} text-fg-muted text-mid font-mono tabular-nums select-text`}>
        {row.id}
      </td>
      <td className={`${CELL} text-right`}>
        <ActionButton density="compact" onClick={onRevoke} type="button" variant="destructiveLink">
          <Trash2 aria-hidden className="h-3.5 w-3.5" />
          {t('settings.apiKeys.revoke')}
        </ActionButton>
      </td>
    </tr>
  )
}

function rowClass(selected: boolean): string {
  if (selected) return 'bg-accent/5'
  return 'hover:bg-bg-secondary/60 transition-colors'
}

function ScopeBadge({ scopes }: { scopes: readonly string[] }) {
  const t = useT()
  const described = describeScopes(scopes, t)
  return <span className={scopeClass(described.tone)}>{described.label}</span>
}

function scopeClass(tone: 'elevated' | 'normal'): string {
  const base = 'inline-flex rounded px-1.5 py-0.5 font-mono text-mini select-text'
  if (tone === 'elevated') return `${base} bg-warning/15 text-warning`
  return `${base} bg-bg-secondary text-fg-secondary`
}

function SortHeader({
  dir,
  field,
  label,
  onSort,
  sortField,
}: {
  dir: SortDir
  field: SortField
  label: string
  onSort: (field: SortField) => void
  sortField: SortField
}) {
  const active = field === sortField
  return (
    <th aria-sort={ariaSort(active, dir)} className={CELL} scope="col">
      <ActionButton onClick={() => onSort(field)} type="button" variant="sortHeader">
        {label}
        <SortIcon active={active} dir={dir} />
      </ActionButton>
    </th>
  )
}

function SortIcon({ active, dir }: { active: boolean; dir: SortDir }) {
  if (!active) return <ChevronsUpDown aria-hidden className="h-3 w-3 opacity-40" />
  if (dir === 'asc') return <ArrowUp aria-hidden className="text-accent h-3 w-3" />
  return <ArrowDown aria-hidden className="text-accent h-3 w-3" />
}
