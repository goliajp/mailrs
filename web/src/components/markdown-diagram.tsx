import mermaidScript from 'mermaid/dist/mermaid.min.js?url'
import { useEffect, useMemo, useRef, useState } from 'react'

import { useT } from '@/i18n'
import frameScript from '@/lib/markdown-diagram-frame.js?url&no-inline'

export function MarkdownDiagram({ source }: { source: string }) {
  const t = useT()
  const frame = useRef<HTMLIFrameElement>(null)
  const [height, setHeight] = useState(96)
  const [failed, setFailed] = useState(false)
  const doc = useMemo(() => {
    const nonce = Array.from(crypto.getRandomValues(new Uint8Array(16)), (v) =>
      v.toString(16).padStart(2, '0')
    ).join('')
    const escape = (value: string) =>
      value.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('"', '&quot;')
    const script = (path: string) =>
      `<script nonce="${nonce}" src="${escape(new URL(path, location.href).href)}"></script>`
    return `<!doctype html><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'nonce-${nonce}'; style-src 'unsafe-inline'; img-src data:; form-action 'none'; base-uri 'none'"><style>body{margin:0;background:white;color:#222;font:14px system-ui}#diagram{padding:8px;text-align:center}svg{max-width:100%;height:auto}</style><div id="diagram"></div><pre hidden id="source">${escape(source)}</pre>${script(mermaidScript)}${script(frameScript)}`
  }, [source])
  useEffect(() => {
    const timer = window.setTimeout(() => setFailed(true), 30000)
    const handle = (event: MessageEvent) => {
      if (event.source !== frame.current?.contentWindow || event.data?.type !== 'mailrs-diagram')
        return
      window.clearTimeout(timer)
      if (event.data.error) setFailed(true)
      else if (typeof event.data.height === 'number' && Number.isFinite(event.data.height))
        setHeight(Math.max(48, Math.min(1600, event.data.height)))
    }
    window.addEventListener('message', handle)
    return () => {
      window.clearTimeout(timer)
      window.removeEventListener('message', handle)
    }
  }, [])
  if (failed || source.length > 50000)
    return (
      <div>
        <p>{t('read.markdown.diagramError')}</p>
        <pre>
          <code>{source}</code>
        </pre>
      </div>
    )
  return (
    <iframe
      className="w-full border-0"
      height={height}
      ref={frame}
      referrerPolicy="no-referrer"
      sandbox="allow-scripts"
      srcDoc={doc}
      title={t('read.markdown.diagram')}
    />
  )
}
