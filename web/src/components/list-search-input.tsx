import type { ReactNode } from 'react'

import { useAtom, useSetAtom } from 'jotai'
import { PanelLeftOpen, Search, X } from 'lucide-react'
import { useId, useState } from 'react'

import { ActionButton, TextField } from '@/components/ui/form-controls'
import { useT } from '@/i18n'
import { foldersOpenAtom } from '@/store/folders-column'
import { searchQueryAtom } from '@/store/ui'

/**
 * The search header every mail list draws.
 *
 * It owns `searchQueryAtom` rather than taking a value and a setter:
 * one question per screen, and a caller cannot wire it to the wrong
 * one. Draft and Send each had a private atom until 2026-08-05, so the
 * same box asked something different depending on which chip was lit
 * and whatever you had typed vanished when you changed tab.
 *
 * `children` are the trailing controls of the row — batch select, mark
 * all read, compose. Only the conversation lists have any; they used to
 * be the reason that list hand-rolled a byte-identical copy of this
 * markup instead of using it.
 *
 * While the folder column is collapsed the row starts with the button
 * that opens it again, so every list can bring it back.
 *
 * `hint` is a line under the empty box while it has focus. The search
 * operators used to be the placeholder, which a list column cut off after
 * three of them; iOS shows them the same way, under the field.
 */
export function ListSearchInput({
  children,
  hint,
  label,
  placeholder,
}: {
  children?: ReactNode
  hint?: string
  label: string
  placeholder?: string
}) {
  const t = useT()
  const hintId = useId()
  const [value, setValue] = useAtom(searchQueryAtom)
  const [focused, setFocused] = useState(false)
  const setFoldersOpen = useSetAtom(foldersOpenAtom)
  const active = value.trim().length > 0
  const showHint = !!hint && focused && value === ''
  return (
    <div className="border-border min-h-pane-header flex flex-col justify-center border-b px-3 py-1.5">
      <div className="flex items-center gap-2">
        <ActionButton
          aria-label={t('folders.expand')}
          className="folders-closed:flex hidden"
          onClick={() => setFoldersOpen(true)}
          title={t('folders.expand')}
          type="button"
          variant="icon"
        >
          <PanelLeftOpen aria-hidden="true" className="h-4 w-4" />
        </ActionButton>
        <div className="relative flex-1" role="search">
          <Search
            aria-hidden="true"
            className="text-fg-muted absolute top-1/2 left-2.5 h-4 w-4 -translate-y-1/2"
          />
          <TextField
            aria-describedby={hintIdOf(showHint, hintId)}
            aria-label={label}
            className="w-full pr-8 pl-9"
            onBlur={() => setFocused(false)}
            onChange={(e) => setValue(e.target.value)}
            onFocus={() => setFocused(true)}
            placeholder={placeholder ?? t('search.placeholder')}
            type="text"
            value={value}
          />
          {active && (
            <ActionButton
              aria-label={t('search.clear')}
              className="absolute top-1/2 right-1.5 size-7 -translate-y-1/2"
              onClick={() => setValue('')}
              type="button"
              variant="icon"
            >
              <X className="h-4 w-4" />
            </ActionButton>
          )}
        </div>
        {children}
      </div>
      {showHint && (
        <p className="text-fg-muted mt-1.5 px-1 text-xs break-words" id={hintId}>
          {hint}
        </p>
      )}
    </div>
  )
}

function hintIdOf(shown: boolean, id: string): string | undefined {
  if (shown) return id
  return undefined
}
