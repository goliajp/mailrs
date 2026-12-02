import { toast } from '@goliapkg/gds'
import { useAtom } from 'jotai'
import { Bookmark, ListFilter, Search, X } from 'lucide-react'
import { useState } from 'react'
import { useNavigate } from 'react-router'

import { ActionButton, TextField } from '@/components/ui/form-controls'
import {
  useCreateSavedSearch,
  useDeleteSavedSearch,
  useSavedSearches,
} from '@/hooks/use-saved-searches'
import { useT } from '@/i18n'
import { searchQueryAtom } from '@/store/ui'

/** Shown while searching: makes a rule of what is in the box. */
export function CreateRuleButton() {
  const t = useT()
  const [query] = useAtom(searchQueryAtom)
  const navigate = useNavigate()
  return (
    <ActionButton
      aria-label={t('search.createRule')}
      className="h-7 w-7"
      onClick={() => navigate(`/settings?tab=rules&rule_query=${encodeURIComponent(query.trim())}`)}
      title={t('search.createRule')}
      type="button"
      variant="icon"
    >
      <ListFilter aria-hidden="true" className="h-4 w-4" />
    </ActionButton>
  )
}

/** The user's saved searches under the labels; each runs its query. */
export function SavedSearchBar() {
  const t = useT()
  const { data } = useSavedSearches()
  const [query, setQuery] = useAtom(searchQueryAtom)
  const remove = useDeleteSavedSearch()
  const saved = data ?? []
  if (saved.length === 0) return null
  return (
    <div
      aria-label={t('search.saved')}
      className="border-border flex gap-1 overflow-x-auto border-b px-3 py-1.5 text-xs"
      role="toolbar"
    >
      {saved.map((s) => (
        <span className={chipClass(query.trim() === s.query)} key={s.id}>
          <ActionButton
            aria-pressed={query.trim() === s.query}
            onClick={() => setQuery(s.query)}
            title={s.query}
            type="button"
            variant="mutedLink"
          >
            <Search aria-hidden="true" className="h-3 w-3" />
            <span className="max-w-32 truncate">{s.name}</span>
          </ActionButton>
          <ActionButton
            aria-label={t('search.deleteNamed', { name: s.name })}
            onClick={() => remove.mutate(s.id, { onError: (e) => toast.error(errorText(e)) })}
            type="button"
            variant="mutedLink"
          >
            <X aria-hidden="true" className="h-3 w-3" />
          </ActionButton>
        </span>
      ))}
    </div>
  )
}

/** Shown while searching: saves what is in the box under a name. */
export function SaveSearchButton() {
  const t = useT()
  const [query] = useAtom(searchQueryAtom)
  const [open, setOpen] = useState(false)
  const [name, setName] = useState('')
  const create = useCreateSavedSearch()
  const save = () => {
    create.mutate(
      { name, query },
      {
        onError: (e) => toast.error(errorText(e)),
        onSuccess: () => {
          toast.success(t('search.savedToast'))
          setOpen(false)
        },
      }
    )
  }
  return (
    <div className="relative">
      <ActionButton
        aria-expanded={open}
        aria-label={t('search.save')}
        className="h-7 w-7"
        onClick={() => {
          setName(query.trim())
          setOpen(!open)
        }}
        title={t('search.save')}
        type="button"
        variant="icon"
      >
        <Bookmark aria-hidden="true" className="h-4 w-4" />
      </ActionButton>
      {open && (
        <form
          className="bg-surface border-border absolute top-9 right-0 z-20 flex w-64 flex-col gap-2 rounded-xl border p-3 shadow-lg"
          onSubmit={(e) => {
            e.preventDefault()
            save()
          }}
        >
          <label className="text-fg-secondary text-xs" htmlFor="saved-search-name">
            {t('search.name')}
          </label>
          <TextField
            autoFocus
            id="saved-search-name"
            maxLength={64}
            onChange={(e) => setName(e.target.value)}
            value={name}
          />
          <div className="flex justify-end gap-2">
            <ActionButton onClick={() => setOpen(false)} type="button" variant="secondary">
              {t('common.cancel')}
            </ActionButton>
            <ActionButton
              disabled={name.trim().length === 0 || create.isPending}
              type="submit"
              variant="primary"
            >
              {t('search.saveButton')}
            </ActionButton>
          </div>
        </form>
      )}
    </div>
  )
}

function chipClass(active: boolean): string {
  const base = 'flex shrink-0 items-center gap-1.5 rounded-md px-2 py-0.5 transition-colors'
  if (active) return `${base} bg-bg-tertiary text-fg font-medium`
  return `${base} text-fg-secondary hover:bg-bg-secondary`
}

function errorText(err: unknown): string {
  if (err instanceof Error) return err.message
  return 'Something went wrong'
}
