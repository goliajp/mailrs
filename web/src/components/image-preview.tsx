import { X } from 'lucide-react'
import { useState } from 'react'

import { MobileModal } from '@/components/mobile-modal'
import { ActionButton } from '@/components/ui/form-controls'
import { useT } from '@/i18n'

export function ImagePreview({
  compact,
  name,
  url,
}: {
  compact?: boolean
  name: string
  url: string
}) {
  const t = useT()
  const [open, setOpen] = useState(false)
  return (
    <>
      <ActionButton
        aria-haspopup="dialog"
        onClick={() => setOpen(true)}
        title={t('attachment.enlarge', { name })}
        type="button"
        variant="thumbnail"
      >
        <img
          alt={name}
          className={compact ? 'size-10 object-cover' : 'max-h-32 object-contain'}
          decoding="async"
          loading="lazy"
          src={url}
        />
      </ActionButton>
      {open && (
        <MobileModal
          ariaLabel={t('attachment.imagePreview', { name })}
          className="bg-black/70"
          onClose={() => setOpen(false)}
          open
        >
          <ActionButton
            aria-label={t('attachment.closePreview')}
            className="absolute top-4 right-4"
            onClick={() => setOpen(false)}
            type="button"
            variant="overlay"
          >
            <X aria-hidden className="size-5" />
          </ActionButton>
          <img
            alt={name}
            className="max-h-[90dvh] max-w-[90vw] rounded-md object-contain shadow-lg"
            decoding="async"
            src={url}
          />
        </MobileModal>
      )}
    </>
  )
}
