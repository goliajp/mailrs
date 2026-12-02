import { useState } from 'react'

import { ActionButton } from '@/components/ui/form-controls'
import { either, useT } from '@/i18n'

/// A PDF attachment shown in place, on request. Not sandboxed: Chrome
/// shows no PDF in a sandboxed frame, and the server serves the part as
/// `application/pdf` with `nosniff`, framed only by this site. Callers
/// offer it only for a part declared `application/pdf`; a name ending in
/// `.pdf` is the sender's word and would be served as whatever it says.
export function PdfPreview({ filename, url }: { filename: string; url: string }) {
  const t = useT()
  const [open, setOpen] = useState(false)
  return (
    <>
      <ActionButton
        aria-expanded={open}
        density="compact"
        onClick={() => setOpen((v) => !v)}
        type="button"
        variant="secondary"
      >
        {t(either(open, 'pdf.hidePreview', 'compose.preview'))}
      </ActionButton>
      {open && (
        <iframe
          className="border-border h-96 w-full basis-full border-t"
          src={url}
          title={filename}
        />
      )}
    </>
  )
}
