import { useAtom, useAtomValue } from 'jotai'
import { SlidersHorizontal } from 'lucide-react'
import { memo, useRef, useState } from 'react'

import { InboxSectionChips } from '@/components/inbox-section-bar'
import { ActionButton } from '@/components/ui/form-controls'
import { MenuSurface } from '@/components/ui/menu-surface'
import { useDismissPopover } from '@/hooks/use-dismiss-popover'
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
  const panelRef = useDismissPopover(filtersOpen, () => setFiltersOpen(false))

  const { data: categories = [] } = useCategoriesQuery(selectedDomainsVal)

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
          <ActionButton
            aria-selected={activeList === id}
            key={id}
            onClick={() => handleTab(id)}
            role="tab"
            tabIndex={tabStop(activeList === id || (activeList === 'label' && id === 'inbox'))}
            type="button"
            variant="segment"
          >
            <span>{t(MAIL_LISTS[id].label)}</span>
          </ActionButton>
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
        <ActionButton
          aria-expanded={filtersOpen}
          aria-label={t('filters.toggle')}
          className="relative size-7"
          onClick={() => setFiltersOpen((prev) => !prev)}
          title={t('filters.title')}
          variant="icon"
        >
          <SlidersHorizontal className="h-4 w-4" />
          {hasAdvancedFilters && (
            <span className="bg-accent absolute -top-0.5 -right-0.5 h-2 w-2 rounded-full" />
          )}
        </ActionButton>

        {filtersOpen && (
          <MenuSurface className="w-56 p-3 text-xs" position="belowEnd">
            <div className="mb-3">
              <label className="text-fg-muted mb-1 block font-medium">{t('filters.sort')}</label>
              <div className="flex gap-1">
                {sortOptions(searchQuery).map((s) => (
                  <ActionButton
                    aria-pressed={sortOrder === s}
                    className="capitalize"
                    density="compact"
                    key={s}
                    onClick={() => setSortOrder(s)}
                    variant="tab"
                  >
                    {t(sortLabel(s))}
                  </ActionButton>
                ))}
              </div>
            </div>

            <div className="mb-3">
              <label className="text-fg-muted mb-1 block font-medium">
                {t('filters.priority')}
              </label>
              <div className="flex flex-wrap gap-1">
                {([null, 'important', 'other'] as ImportanceSection[]).map((s) => (
                  <ActionButton
                    aria-pressed={section === s}
                    density="compact"
                    key={s ?? 'all'}
                    onClick={() => {
                      if (section === s) setSection(null)
                      else setSection(s)
                    }}
                    variant="tab"
                  >
                    {t(sectionLabel(s))}
                  </ActionButton>
                ))}
              </div>
            </div>

            {categories.length > 0 && (
              <div className="mb-3">
                <label className="text-fg-muted mb-1 block font-medium">
                  {t('filters.category')}
                </label>
                <div className="flex flex-wrap gap-1">
                  <ActionButton
                    aria-pressed={activeCategory === null}
                    density="compact"
                    onClick={() => setActiveCategory(null)}
                    variant="tab"
                  >
                    {t('sends.all')}
                  </ActionButton>
                  {categories.map((cat) => (
                    <ActionButton
                      aria-pressed={activeCategory === cat.category}
                      className="capitalize"
                      density="compact"
                      key={cat.category}
                      onClick={() => {
                        if (activeCategory === cat.category) setActiveCategory(null)
                        else setActiveCategory(cat.category)
                      }}
                      variant="tab"
                    >
                      {cat.category}
                    </ActionButton>
                  ))}
                </div>
              </div>
            )}

            {hasAdvancedFilters && (
              <ActionButton
                className="mt-3 w-full"
                onClick={() => {
                  setSortOrder('newest')
                  setActiveCategory(null)
                  setSelectedDomains([])
                  setSection(null)
                  setFiltersOpen(false)
                }}
                variant="outline"
              >
                {t('filters.reset')}
              </ActionButton>
            )}
          </MenuSurface>
        )}
      </div>
    </div>
  )
})
