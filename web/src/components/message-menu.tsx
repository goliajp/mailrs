import { toast } from '@goliapkg/gds'
import { MoreVertical } from 'lucide-react'
import { useState } from 'react'

import { ActionButton } from '@/components/ui/form-controls'
import { MenuSurface } from '@/components/ui/menu-surface'
import { useBlockSender } from '@/hooks/use-block-sender'
import { useDismissPopover } from '@/hooks/use-dismiss-popover'
import { type Key, useT } from '@/i18n'
import { type FeedbackAction, recordFeedback } from '@/lib/api'
import { errorText } from '@/lib/error-text'

const FEEDBACK_ITEMS: {
  action: FeedbackAction
  danger: boolean
  icon: string
  label: Key
}[] = [
  { action: 'mark_important', danger: false, icon: '!', label: 'feedback.important' },
  { action: 'mark_vip', danger: false, icon: '★', label: 'feedback.vip' },
  { action: 'mark_spam', danger: true, icon: '⚠', label: 'feedback.spam' },
]

type Confirming = 'block' | 'mark_spam' | null

/**
 * One message's own menu: feedback on its sender, and blocking them.
 *
 * Block puts the `From:` address on the reader's blacklist and the
 * conversation in Junk (`use-block-sender.ts`). It replaced a "Block
 * sender" item that only recorded feedback, which nothing reads, so
 * blocking from here used to do nothing at all. Not offered on the
 * reader's own messages: their own replies would go to Junk with it.
 */
export function MessageMenu({
  own,
  senderEmail,
  threadId,
}: {
  own: boolean
  senderEmail: string
  threadId: string
}) {
  const t = useT()
  const [open, setOpen] = useState(false)
  const [confirming, setConfirming] = useState<Confirming>(null)
  const canBlock = !own && senderEmail.includes('@')
  const sender = useBlockSender(threadId, senderEmail, open && canBlock)
  const offerBlock = canBlock && sender.ready
  const address = senderEmail.trim().toLowerCase()

  const close = () => {
    setOpen(false)
    setConfirming(null)
  }

  const ref = useDismissPopover(open, close)

  const sendFeedback = async (action: FeedbackAction) => {
    close()
    if (!senderEmail) return
    try {
      const result = await recordFeedback(senderEmail, action)
      if (result.success) {
        toast.success(result.message ?? t('feedback.recorded'))
      } else {
        toast.error(result.message ?? t('common.failed'))
      }
    } catch (err) {
      toast.error(errorText(err, t('common.failed')))
    }
  }

  const confirm = () => {
    const what = confirming
    close()
    if (what === 'block') {
      void sender.block()
      return
    }
    if (what === 'mark_spam') void sendFeedback('mark_spam')
  }

  const pickFeedback = (action: FeedbackAction) => {
    if (action === 'mark_spam') {
      setConfirming(action)
      return
    }
    void sendFeedback(action)
  }

  const unblock = () => {
    close()
    void sender.unblock()
  }

  return (
    <div className="relative" ref={ref}>
      <ActionButton
        aria-expanded={open}
        onClick={() => (open ? close() : setOpen(true))}
        title={t('feedback.title')}
        type="button"
        variant="icon"
      >
        <MoreVertical className="h-3.5 w-3.5" />
      </ActionButton>
      {open && (
        <MenuSurface position="belowEnd">
          {confirming && (
            <div className="px-3 py-2">
              <ConfirmText address={address} allowed={sender.allowed} confirming={confirming} />
              <div className="mt-2 flex gap-2">
                <ActionButton
                  density="compact"
                  onClick={() => setConfirming(null)}
                  type="button"
                  variant="secondary"
                >
                  {t('common.cancel')}
                </ActionButton>
                <ActionButton onClick={confirm} type="button" variant="danger">
                  {t('common.confirm')}
                </ActionButton>
              </div>
            </div>
          )}
          {!confirming && (
            <>
              <p className="text-fg-muted md:text-mini truncate px-3 py-1 text-xs">{senderEmail}</p>
              {FEEDBACK_ITEMS.map((item) => (
                <MenuItem
                  danger={item.danger}
                  icon={item.icon}
                  key={item.action}
                  label={t(item.label)}
                  onClick={() => pickFeedback(item.action)}
                />
              ))}
              {offerBlock && sender.blocked && (
                <MenuItem
                  danger={false}
                  icon="✘"
                  label={t('block.unblockItem', { address })}
                  onClick={unblock}
                />
              )}
              {offerBlock && !sender.blocked && (
                <MenuItem
                  danger
                  icon="✘"
                  label={t('block.item', { address })}
                  onClick={() => setConfirming('block')}
                />
              )}
            </>
          )}
        </MenuSurface>
      )}
    </div>
  )
}

function ConfirmText({
  address,
  allowed,
  confirming,
}: {
  address: string
  allowed: boolean
  confirming: 'block' | 'mark_spam'
}) {
  const t = useT()
  if (confirming === 'mark_spam') {
    return <p className="text-fg-secondary text-xs">{t('feedback.confirmSpam')}</p>
  }
  return (
    <>
      <p className="text-fg-secondary text-xs break-words">{t('block.confirm', { address })}</p>
      {allowed && (
        <p className="text-warning mt-1 text-xs break-words">
          {t('block.confirmAllowed', { address })}
        </p>
      )}
    </>
  )
}

function MenuItem({
  danger,
  icon,
  label,
  onClick,
}: {
  danger: boolean
  icon: string
  label: string
  onClick: () => void
}) {
  return (
    <ActionButton
      onClick={onClick}
      type="button"
      variant={danger ? 'destructiveMenuItem' : 'menuItem'}
    >
      <span className="w-4 shrink-0 text-center">{icon}</span>
      <span className="min-w-0 truncate">{label}</span>
    </ActionButton>
  )
}
