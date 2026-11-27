import { useQuery } from '@tanstack/react-query'
import { useEffect, useId, useState } from 'react'

import { contactsKeys } from '@/lib/query-keys'
import { insertContactSuggestion, recipientSearchTerm } from '@/lib/recipients'
import { fetchContactSuggestions } from '@/wire/endpoints/contacts'

export function ContactAutocomplete({
  autoFocus = false,
  className = '',
  id,
  onChange,
  placeholder = 'recipient@example.com',
  value,
}: {
  autoFocus?: boolean
  className?: string
  id?: string
  onChange: (value: string) => void
  placeholder?: string
  value: string
}) {
  const listId = useId()
  const [open, setOpen] = useState(false)
  const [active, setActive] = useState<null | string>(null)
  const [debounced, setDebounced] = useState('')
  const term = open ? recipientSearchTerm(value) : ''

  useEffect(() => {
    if (term.length < 2) return
    const timer = setTimeout(() => setDebounced(term), 300)
    return () => clearTimeout(timer)
  }, [term])

  const ready = term.length >= 2 && term === debounced
  const { data } = useQuery({
    enabled: ready,
    queryKey: contactsKeys.search(debounced),
    retry: false,
    staleTime: 30 * 1000,
    queryFn: ({ signal }) => fetchContactSuggestions(debounced, 5, signal),
  })
  const suggestions = ready ? (data ?? []) : []
  const expanded = suggestions.length > 0
  const activeIndex = active === null ? -1 : suggestions.indexOf(active)

  function close() {
    setOpen(false)
    setActive(null)
  }

  function select(contact: string) {
    onChange(insertContactSuggestion(value, contact))
    close()
  }

  function handleKeyDown(e: React.KeyboardEvent<HTMLInputElement>) {
    if (e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229) return
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      setOpen(true)
      if (!expanded) return
      e.preventDefault()
      const next = e.key === 'ArrowDown' ? activeIndex + 1 : activeIndex - 1
      setActive(suggestions[next < 0 ? suggestions.length - 1 : next % suggestions.length])
    } else if (expanded && e.key === 'Enter' && activeIndex >= 0) {
      e.preventDefault()
      select(suggestions[activeIndex])
    } else if (open && e.key === 'Escape') {
      if (expanded) {
        e.preventDefault()
        e.stopPropagation()
      }
      close()
    }
  }

  return (
    <div className="relative flex-1">
      <input
        aria-activedescendant={activeIndex < 0 ? undefined : `${listId}-${activeIndex}`}
        aria-autocomplete="list"
        aria-controls={expanded ? listId : undefined}
        aria-expanded={expanded}
        autoFocus={autoFocus}
        className={className || 'text-fg w-full bg-transparent py-2 text-sm outline-none'}
        id={id}
        onBlur={close}
        onChange={(e) => {
          setActive(null)
          setOpen(true)
          onChange(e.target.value)
        }}
        onFocus={() => setOpen(true)}
        onKeyDown={handleKeyDown}
        placeholder={placeholder}
        role="combobox"
        type="text"
        value={value}
      />
      {expanded && (
        <div
          aria-labelledby={id ? `${id}-label` : undefined}
          className="border-border bg-surface absolute top-full left-0 z-50 mt-1 w-full max-w-md rounded-lg border shadow-lg"
          id={listId}
          role="listbox"
        >
          {suggestions.map((s, i) => (
            <button
              aria-selected={i === activeIndex}
              className={`block w-full px-3 py-2 text-left text-sm break-all whitespace-normal transition-colors ${
                i === activeIndex
                  ? 'bg-accent/10 text-accent'
                  : 'text-fg-secondary hover:bg-bg-secondary'
              }`}
              id={`${listId}-${i}`}
              key={s}
              onClick={() => select(s)}
              onPointerDown={(e) => e.preventDefault()}
              role="option"
              tabIndex={-1}
              type="button"
            >
              {s}
            </button>
          ))}
        </div>
      )}
    </div>
  )
}
