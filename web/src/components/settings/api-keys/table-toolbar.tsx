import { Braces, Hash, Search, Trash2, X } from 'lucide-react'

import { ActionButton, SelectField, TextField } from '@/components/ui/form-controls'
import { type Key, useT } from '@/i18n'

import { PAGE_SIZES } from './table-model'

/**
 * Search + result count + row-size control, with the bulk-action strip
 * taking over the row whenever a selection exists.
 */
export function TableToolbar({
  filtered,
  onClearSelection,
  onCopyIds,
  onCopyJson,
  onQueryChange,
  onRevokeSelected,
  onSizeChange,
  query,
  selectedCount,
  size,
  total,
}: {
  filtered: number
  onClearSelection: () => void
  onCopyIds: () => void
  onCopyJson: () => void
  onQueryChange: (value: string) => void
  onRevokeSelected: () => void
  onSizeChange: (value: number) => void
  query: string
  selectedCount: number
  size: number
  total: number
}) {
  const t = useT()
  if (selectedCount > 0) {
    return (
      <div className="border-accent/40 bg-accent/5 flex flex-wrap items-center gap-2 rounded-lg border px-3 py-2">
        <span className="text-sm font-medium tabular-nums">
          {t('settings.apiKeys.selected', { count: selectedCount })}
        </span>
        <span className="bg-border h-4 w-px" />
        <BulkButton icon={<Hash aria-hidden className="h-3.5 w-3.5" />} onClick={onCopyIds}>
          {t('settings.apiKeys.copyIds')}
        </BulkButton>
        <BulkButton icon={<Braces aria-hidden className="h-3.5 w-3.5" />} onClick={onCopyJson}>
          {t('settings.apiKeys.copyJson')}
        </BulkButton>
        <BulkButton
          danger
          icon={<Trash2 aria-hidden className="h-3.5 w-3.5" />}
          onClick={onRevokeSelected}
        >
          {t('settings.apiKeys.revoke')}
        </BulkButton>
        <ActionButton
          className="ml-auto"
          density="compact"
          onClick={onClearSelection}
          type="button"
          variant="secondary"
        >
          <X aria-hidden className="h-3.5 w-3.5" />
          {t('settings.apiKeys.clear')}
        </ActionButton>
      </div>
    )
  }

  return (
    <div className="flex flex-wrap items-center gap-3">
      <div className="relative w-full min-w-0 sm:max-w-sm">
        <Search
          aria-hidden
          className="text-fg-muted pointer-events-none absolute top-1/2 left-2.5 h-4 w-4 -translate-y-1/2"
        />
        <TextField
          aria-label={t('settings.apiKeys.search')}
          className="w-full pr-8 pl-8"
          onChange={(e) => onQueryChange(e.target.value)}
          placeholder={t('settings.apiKeys.searchPlaceholder')}
          type="search"
          value={query}
        />
        {query.length > 0 && (
          <ActionButton
            aria-label={t('settings.apiKeys.clearSearch')}
            className="absolute top-1/2 right-0 -translate-y-1/2"
            onClick={() => onQueryChange('')}
            type="button"
            variant="icon"
          >
            <X aria-hidden className="h-3.5 w-3.5" />
          </ActionButton>
        )}
      </div>

      <span className="text-fg-muted ml-auto text-xs tabular-nums" role="status">
        {t(countLabel(filtered, total), { filtered, total })}
      </span>

      <label className="text-fg-muted flex items-center gap-1.5 text-xs">
        {t('settings.apiKeys.rows')}
        <SelectField
          aria-label={t('settings.apiKeys.rowsPerPage')}
          onChange={(e) => onSizeChange(Number(e.target.value))}
          value={size}
        >
          {PAGE_SIZES.map((option) => (
            <option key={option} value={option}>
              {option}
            </option>
          ))}
        </SelectField>
      </label>
    </div>
  )
}

function BulkButton({
  children,
  danger = false,
  icon,
  onClick,
}: {
  children: React.ReactNode
  danger?: boolean
  icon: React.ReactNode
  onClick: () => void
}) {
  return (
    <ActionButton
      density="compact"
      onClick={onClick}
      type="button"
      variant={danger ? 'destructiveLink' : 'outline'}
    >
      {icon}
      {children}
    </ActionButton>
  )
}

function countLabel(filtered: number, total: number): Key {
  if (filtered === total) return 'settings.apiKeys.countAll'
  return 'settings.apiKeys.countSome'
}
