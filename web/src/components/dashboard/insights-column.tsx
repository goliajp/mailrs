import type { CategoryCount, ConversationSummary } from '@/lib/types'

import { AlertTriangle, Mail, ShieldAlert, TrendingUp, Users } from 'lucide-react'

import { SenderAvatar } from '@/components/sender-avatar'
import { ActionButton } from '@/components/ui/form-controls'
import { useT } from '@/i18n'

import { formatBytes } from './_shared'
import { CategoryBar } from './category-bar'
import { Section } from './section'

type FolderInfo = { name: string; total: number; unseen: number }
type InsightsColumnProps = {
  categoryData: CategoryCount[]
  folders: FolderInfo[]
  onOpenThread: (threadId: string) => void
  securityAlerts: ConversationSummary[]
  storageBytes: number
  topSenders: TopSender[]
  totalCategorized: number
  totalMessages: number
}

type TopSender = { count: number; email: string; name: string }

export function InsightsColumn({
  categoryData,
  folders,
  onOpenThread,
  securityAlerts,
  storageBytes,
  topSenders,
  totalCategorized,
  totalMessages,
}: InsightsColumnProps) {
  const t = useT()
  const populatedFolders = folders.filter((folder) => folder.total > 0).slice(0, 8)
  return (
    <div className="space-y-6">
      {securityAlerts.length > 0 && (
        <Section icon={ShieldAlert} title={t('home.securityAlerts')}>
          <div className="space-y-0.5">
            {securityAlerts.map((c) => (
              <ActionButton
                className="px-2 py-1.5"
                key={c.thread_id}
                onClick={() => onOpenThread(c.thread_id)}
                type="button"
                variant="row"
              >
                <div className="flex h-6 w-6 shrink-0 items-center justify-center rounded-full bg-red-500/10">
                  <AlertTriangle className="h-3.5 w-3.5 text-red-500" />
                </div>
                <div className="min-w-0 flex-1">
                  <p className="text-fg truncate text-sm font-medium">
                    {c.subject || t('mobile.noSubject')}
                  </p>
                  <p className="text-danger truncate text-xs">{c.category}</p>
                </div>
              </ActionButton>
            ))}
          </div>
        </Section>
      )}

      {categoryData.length > 0 && (
        <Section icon={TrendingUp} title={t('home.categories')}>
          <div className="space-y-2.5">
            {categoryData.map((cat) => (
              <CategoryBar
                category={cat.category}
                count={cat.count}
                key={cat.category}
                total={totalCategorized}
              />
            ))}
          </div>
        </Section>
      )}

      {topSenders.length > 0 && (
        <Section icon={Users} title={t('home.topContacts')}>
          <div className="space-y-0.5">
            {topSenders.map((s, idx) => (
              <div
                className="hover:bg-bg-secondary flex items-center gap-2.5 rounded-md px-2 py-1.5 transition-colors"
                key={`${s.email}-${idx}`}
              >
                <SenderAvatar sender={`${s.name} <${s.email}>`} size={28} />
                <div className="min-w-0 flex-1">
                  <p className="text-fg truncate text-sm font-medium">{s.name}</p>
                  <p className="text-fg-muted truncate text-xs">{s.email}</p>
                </div>
                <span className="bg-bg-secondary text-fg-muted md:text-tiny shrink-0 rounded-full px-1.5 py-0.5 text-xs tabular-nums">
                  {s.count}
                </span>
              </div>
            ))}
          </div>
        </Section>
      )}

      {totalMessages > 0 && (
        <Section icon={Mail} title={t('home.mailbox')}>
          <div className="space-y-2 px-2 text-sm">
            <div className="flex items-center justify-between">
              <span className="text-fg-muted">{t('home.totalEmails')}</span>
              <span className="text-fg font-medium tabular-nums">
                {totalMessages.toLocaleString()}
              </span>
            </div>
            <div className="flex items-center justify-between">
              <span className="text-fg-muted">{t('home.storage')}</span>
              <span className="text-fg font-medium tabular-nums">{formatBytes(storageBytes)}</span>
            </div>
          </div>
        </Section>
      )}

      {populatedFolders.length > 0 && (
        <Section icon={Mail} title={t('home.folders')}>
          <table aria-label={t('home.folders')} className="w-full table-fixed text-sm">
            <thead className="text-fg-muted text-xs">
              <tr>
                <th scope="col">
                  <span className="sr-only">{t('home.folderName')}</span>
                </th>
                <th className="w-16 px-2 pb-1 text-right font-normal" scope="col">
                  {t('home.folderUnread')}
                </th>
                <th className="w-14 px-2 pb-1 text-right font-normal" scope="col">
                  {t('home.folderTotal')}
                </th>
              </tr>
            </thead>
            <tbody>
              {populatedFolders.map((f) => (
                <tr key={f.name}>
                  <th
                    className="text-fg-secondary px-2 py-1.5 text-left font-normal [overflow-wrap:anywhere]"
                    scope="row"
                  >
                    {f.name}
                  </th>
                  <td className="text-fg-secondary px-2 text-right tabular-nums">{f.unseen}</td>
                  <td className="text-fg-secondary px-2 text-right tabular-nums">{f.total}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </Section>
      )}
    </div>
  )
}
