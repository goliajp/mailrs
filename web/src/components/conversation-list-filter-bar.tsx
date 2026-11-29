import { useAtom, useAtomValue } from 'jotai'
import { SlidersHorizontal } from 'lucide-react'
import { memo, useEffect, useRef, useState } from 'react'

import { InboxSectionChips } from '@/components/inbox-section-bar'
import { useCategoriesQuery } from '@/hooks/use-mail-queries'
import { useOpenList } from '@/hooks/use-open-list'
import { useWidestLabel } from '@/hooks/use-widest-label'
import { type Key, useT } from '@/i18n'
import { MAIL_LIST_TABS, MAIL_LISTS } from '@/lib/mail-lists'
import { rovingKeyDown, tabStop } from '@/lib/roving'
import {
  activeListAtom,
  categoryFilterAtom,
  type ImportanceSection,
  importanceSectionAtom,
  searchQueryAtom,
  selectedDomainsAtom,
  type SortOrder,
  sortOrderAtom,
} from '@/store/ui'

// The tabs are `lib/mail-lists.ts`, in the order it lists them. They
// were a literal here with a `resolveActiveTab()` beside it that
// reconstructed which one was current out of five other atoms; the tab
// is now the state and those atoms are read off it.
//
// 2026-07-16 — two fixed rows (user layout); selection is shown by a
// deeper/solid background (no per-tab colors, no ring) — a uniform
// segmented-control look.
function panelChipClass(isActive: boolean, extra: string): string {
  const base = `rounded-md px-2 py-0.5 transition-colors ${extra}`
  if (isActive) return `${base} bg-fg text-bg`
  return `${base} text-fg-secondary hover:bg-bg-secondary`
}

function sectionLabel(s: ImportanceSection): Key {
  if (s === null) return 'filters.priority.all'
  if (s === 'important') return 'filters.priority.important'
  return 'filters.priority.other'
}

function sortLabel(s: SortOrder): Key {
  if (s === 'unread') return 'filters.sort.unread'
  if (s === 'relevance') return 'filters.sort.relevance'
  if (s === 'oldest') return 'filters.sort.oldest'
  return 'filters.sort.newest'
}

// `relevance` is only offered while a search is running — for a plain
// list it means the same thing as `newest`, and a chip that changes
// nothing is worse than one that is absent.
function sortOptions(query: string): SortOrder[] {
  if (query.trim().length > 0) return ['relevance', 'newest', 'oldest', 'unread']
  return ['newest', 'oldest', 'unread']
}

function tabButtonClass(isActive: boolean): string {
  // `w-full`: the cell decides the width. A label never wraps: a tab
  // broken over two lines reads as two things. The columns are never
  // narrower than the widest label (see the grid), so none is cut either.
  const base =
    'h-full w-full cursor-pointer rounded-md px-1.5 py-1 text-xs leading-tight whitespace-nowrap transition-colors'
  if (isActive) return `${base} bg-border-strong text-fg font-semibold`
  return `${base} bg-bg-secondary text-fg-muted hover:bg-bg-tertiary hover:text-fg-secondary font-medium`
}

// memo'd because FilterBar takes no props — every parent re-render would
// otherwise re-create the tabs + filter-panel JSX even though the
// atom-backed state is identical.
export const FilterBar = memo(function FilterBar() {
  const activeList = useAtomValue(activeListAtom)
  const [section, setSection] = useAtom(importanceSectionAtom)
  const [sortOrder, setSortOrder] = useAtom(sortOrderAtom)
  const searchQuery = useAtomValue(searchQueryAtom)
  const [activeCategory, setActiveCategory] = useAtom(categoryFilterAtom)
  const [selectedDomains, setSelectedDomains] = useAtom(selectedDomainsAtom)
  const selectedDomainsVal = useAtomValue(selectedDomainsAtom)
  const [filtersOpen, setFiltersOpen] = useState(false)
  const t = useT()
  const panelRef = useRef<HTMLDivElement>(null)

  const { data: categories = [] } = useCategoriesQuery(selectedDomainsVal)

  useEffect(() => {
    if (!filtersOpen) return
    const handler = (e: MouseEvent) => {
      if (panelRef.current && !panelRef.current.contains(e.target as Node)) {
        setFiltersOpen(false)
      }
    }
    document.addEventListener('mousedown', handler)
    return () => document.removeEventListener('mousedown', handler)
  }, [filtersOpen])

  const handleTab = useOpenList()
  const tabsRef = useRef<HTMLDivElement>(null)
  const tabLabels = MAIL_LIST_TABS.map((id) => t(MAIL_LISTS[id].label)).join('\n')
  const widestTab = useWidestLabel(tabsRef, tabLabels)

  const hasAdvancedFilters =
    sortOrder !== 'newest' ||
    (activeCategory !== null && activeCategory !== 'spam' && activeCategory !== 'scam') ||
    selectedDomains.length > 0 ||
    section === 'important' ||
    section === 'other'

  let filterBtnClass = 'text-fg-muted hover:bg-bg-secondary'
  if (filtersOpen || hasAdvancedFilters) filterBtnClass = 'text-accent'

  return (
    <div className="border-border flex items-start gap-1 border-b px-3 py-1.5">
      {/* One grid over every row, not a flex row each. Wrapped flex
          sizes every tab to its own label, so `Inbox` was narrow,
          `Archived` was wide, and the next row started under nothing in
          particular. Equal columns, as many as fit, none narrower than
          the widest label in the reader's language: a narrower list
          gets more rows, not broken labels. */}
      <div
        aria-label={t('list.tabs')}
        className="folders:hidden grid min-w-0 flex-1 gap-1 max-sm:auto-cols-max max-sm:grid-flow-col max-sm:grid-rows-[repeat(2,44px)] max-sm:overflow-x-auto sm:grid-cols-[repeat(auto-fill,minmax(calc(var(--tab-min)_+_0.75rem),1fr))]"
        onKeyDown={(e) => rovingKeyDown(e, '[role="tab"]', 'horizontal')}
        ref={tabsRef}
        role="tablist"
        style={{ '--tab-min': `${widestTab}px` } as React.CSSProperties}
      >
        {MAIL_LIST_TABS.map((id) => (
          <button
            aria-selected={activeList === id}
            className={tabButtonClass(activeList === id)}
            key={id}
            onClick={() => handleTab(id)}
            role="tab"
            tabIndex={tabStop(activeList === id || (activeList === 'label' && id === 'inbox'))}
            type="button"
          >
            <span>{t(MAIL_LISTS[id].label)}</span>
          </button>
        ))}
      </div>

      {/* Beside the filters rather than inside them: which mailboxes
          you are reading is a standing choice, not one of the
          refinements you open a panel to change. It renders nothing
          until there is a second account to leave out. */}

      {/* While the folder column shows (xl and up, not collapsed) the
          tabs above give way to it, so the inbox sections take their
          place here; otherwise they keep a row of their own
          (`InboxSectionBar`). */}
      <InboxSectionChips className="folders:flex hidden min-w-0 flex-1 items-center gap-1 self-center" />

      {/* Kept at the right edge at every width. With the folder column
          on screen the tabs give way to it and this was left as the row's only
          child, at its left end, where the panel — anchored to the
          button's right edge — opened under the folder column. */}
      <div className="relative ml-auto" ref={panelRef}>
        <button
          aria-label={t('filters.toggle')}
          className={`relative flex h-7 w-7 items-center justify-center rounded-md transition-all duration-150 ${filterBtnClass}`}
          onClick={() => setFiltersOpen((prev) => !prev)}
          title={t('filters.title')}
        >
          <SlidersHorizontal className="h-4 w-4" />
          {hasAdvancedFilters && (
            <span className="bg-accent absolute -top-0.5 -right-0.5 h-2 w-2 rounded-full" />
          )}
        </button>

        {filtersOpen && (
          <div className="border-border bg-surface absolute top-full right-0 z-50 mt-1 w-56 rounded-lg border p-3 text-xs shadow-lg">
            <div className="mb-3">
              <label className="text-fg-muted mb-1 block font-medium">{t('filters.sort')}</label>
              <div className="flex gap-1">
                {sortOptions(searchQuery).map((s) => (
                  <button
                    className={panelChipClass(sortOrder === s, 'capitalize')}
                    key={s}
                    onClick={() => setSortOrder(s)}
                  >
                    {t(sortLabel(s))}
                  </button>
                ))}
              </div>
            </div>

            <div className="mb-3">
              <label className="text-fg-muted mb-1 block font-medium">
                {t('filters.priority')}
              </label>
              <div className="flex flex-wrap gap-1">
                {([null, 'important', 'other'] as ImportanceSection[]).map((s) => (
                  <button
                    className={panelChipClass(section === s, '')}
                    key={s ?? 'all'}
                    onClick={() => {
                      if (section === s) setSection(null)
                      else setSection(s)
                    }}
                  >
                    {t(sectionLabel(s))}
                  </button>
                ))}
              </div>
            </div>

            {categories.length > 0 && (
              <div className="mb-3">
                <label className="text-fg-muted mb-1 block font-medium">
                  {t('filters.category')}
                </label>
                <div className="flex flex-wrap gap-1">
                  <button
                    className={panelChipClass(activeCategory === null, '')}
                    onClick={() => setActiveCategory(null)}
                  >
                    {t('sends.all')}
                  </button>
                  {categories.map((cat) => (
                    <button
                      className={panelChipClass(activeCategory === cat.category, 'capitalize')}
                      key={cat.category}
                      onClick={() => {
                        if (activeCategory === cat.category) setActiveCategory(null)
                        else setActiveCategory(cat.category)
                      }}
                    >
                      {cat.category}
                    </button>
                  ))}
                </div>
              </div>
            )}

            {hasAdvancedFilters && (
              <button
                className="border-border text-fg-muted hover:bg-bg-secondary mt-3 w-full rounded-md border py-1 text-center transition-colors"
                onClick={() => {
                  setSortOrder('newest')
                  setActiveCategory(null)
                  setSelectedDomains([])
                  setSection(null)
                  setFiltersOpen(false)
                }}
              >
                {t('filters.reset')}
              </button>
            )}
          </div>
        )}
      </div>
    </div>
  )
})
