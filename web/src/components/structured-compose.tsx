import type {
  AnyBlock,
  QuoteBlockData,
  SignatureBlockData,
  TextBlockData,
} from '@/components/composer/types'
import type { DraftBodyLayout } from '@/wire/schemas/mail'

import { X } from 'lucide-react'
import {
  forwardRef,
  lazy,
  type ReactNode,
  Suspense,
  useCallback,
  useImperativeHandle,
  useRef,
  useState,
} from 'react'

import { AddBlockMenu } from '@/components/composer/add-block-menu'
import { DividerBlock } from '@/components/composer/blocks/divider-block'
import { QuoteBlock } from '@/components/composer/blocks/quote-block'
import { TextBlock } from '@/components/composer/blocks/text-block'
import { EmailPreview } from '@/components/composer/email-preview'
import { renderBlockHtml, renderBlockText } from '@/components/composer/renderers/html-renderer'
import { createBlock } from '@/components/composer/types'
import { useBlockComposer } from '@/components/composer/use-block-composer'
import { either, useT } from '@/i18n'
import { renderMarkdownToHtml } from '@/lib/render-markdown'

// SignatureBlock pulls in tiptap + prosemirror + lowlight + highlight.js
// (≈700 kB raw). it only renders when the user has signatures enabled AND
// is actively composing — separate chunk so the chat-list path never pays
// for it. `marked` is similarly hoisted: only the "render-for-send" code
// path needs it, so dynamic-import keeps it out of the hot bundle.
const SignatureBlock = lazy(() =>
  import('@/components/composer/blocks/signature-block').then((m) => ({
    default: m.SignatureBlock,
  }))
)

// keep backward-compatible type; rich is gone, markdown is the only authoring mode
export type EditorMode = 'markdown' | 'preview'

export type StructuredComposeHandle = {
  clearCompose: () => void
  getContent: () => StructuredContent
  getDraftLayout: () => DraftBodyLayout | undefined
  getDraftMarkdown: () => string
  getEditorMode: () => EditorMode
  getMarkdown: () => string
  restoreDraft: (markdown: string, layout?: DraftBodyLayout) => void
  /** @deprecated use setMarkdown; html input is stripped to text */
  setComposeContent: (html: string) => void
  setMarkdown: (markdown: string) => void
}

export type StructuredContent = {
  compose: { html: string; text: string }
  fullHtml: string
  fullText: string
  quoted: { html: string; text: string }
  signature: { html: string; text: string }
}

type Props = {
  disabled?: boolean
  mode?: 'forward' | 'new' | 'reply'
  /** Files picked or dropped; the composer keeps them, not the editor. */
  onAttach: (files: File[]) => void
  onSubmit: () => void
  placeholder?: string
  quotedHeader?: string
  quotedHeaderHtml?: string
  quotedHtml?: string
  signature?: string
  signatureEnabled?: boolean
}

export const StructuredCompose = forwardRef<StructuredComposeHandle, Props>(
  function StructuredCompose(
    {
      disabled,
      mode = 'new',
      onAttach,
      onSubmit,
      placeholder,
      quotedHeader = '',
      quotedHeaderHtml,
      quotedHtml,
      signature,
      signatureEnabled,
    },
    ref
  ) {
    const t = useT()
    const fileInputRef = useRef<HTMLInputElement>(null)
    const scrollAreaRef = useRef<HTMLDivElement>(null)

    const {
      addBlock,
      blocks,
      clearCompose,
      getAssembled,
      removeBlock,
      replaceAuthoredBlocks,
      updateBlock,
    } = useBlockComposer({
      mode: mode ?? 'new',
      quotedHeader,
      quotedHeaderHtml,
      quotedHtml,
      signature,
      signatureEnabled,
    })

    // Template insertion and polishing edit the first text block.
    const blocksRef = useRef(blocks)
    blocksRef.current = blocks

    const firstTextBlock = useCallback(() => {
      return blocksRef.current.find((b) => b.type === 'text')
    }, [])

    useImperativeHandle(
      ref,
      () => ({
        clearCompose,
        getContent: () => {
          const assembled = getAssembled()
          const authored = authoredBlocks(blocks)
          const sigBlock = blocks.find((b) => b.type === 'signature')
          const quoteBlock = blocks.find((b) => b.type === 'quote')
          return {
            compose: {
              html: authored
                .map((b) =>
                  b.type === 'text'
                    ? renderTextBlockHtml(b.data as TextBlockData)
                    : renderBlockHtml(b)
                )
                .join(''),
              text: authored.map(renderBlockText).join('\n\n'),
            },
            fullHtml: assembled.html,
            fullText: assembled.text,
            quoted: quoteBlock
              ? { html: (quoteBlock.data as QuoteBlockData).html, text: '' }
              : { html: '', text: '' },
            signature: sigBlock
              ? {
                  html: (sigBlock.data as SignatureBlockData).html,
                  text: (sigBlock.data as SignatureBlockData).text,
                }
              : { html: '', text: '' },
          }
        },
        getDraftLayout: () => {
          const authored = authoredBlocks(blocksRef.current)
          if (authored.length <= 1 && authored[0]?.type === 'text') return
          if (!authored.every((b) => b.type === 'divider' || b.type === 'text')) return
          return authored.map((b) =>
            b.type === 'divider'
              ? { type: 'divider' }
              : { type: 'text', utf16_length: renderBlockText(b).length }
          )
        },
        getDraftMarkdown: () => authoredBlocks(blocksRef.current).map(renderBlockText).join('\n\n'),
        getEditorMode: () => 'markdown',
        getMarkdown: () => {
          const tb = firstTextBlock()
          return tb ? (tb.data as TextBlockData).content : ''
        },
        restoreDraft: (markdown, layout) => replaceAuthoredBlocks(restoreBlocks(markdown, layout)),
        setComposeContent: (html: string) => {
          const md = htmlToText(html)
          const tb = firstTextBlock()
          if (!tb) return
          updateBlock(tb.id, { content: md, format: 'markdown', html: '' })
        },
        setMarkdown: (markdown: string) => {
          const tb = firstTextBlock()
          if (!tb) return
          updateBlock(tb.id, { content: markdown, format: 'markdown', html: '' })
        },
      }),
      [blocks, clearCompose, firstTextBlock, getAssembled, replaceAuthoredBlocks, updateBlock]
    )

    // click empty space → focus the textarea inside the first text block
    const handleAreaClick = useCallback((e: React.MouseEvent<HTMLDivElement>) => {
      if (e.target !== scrollAreaRef.current) return
      const ta = scrollAreaRef.current.querySelector<HTMLTextAreaElement>('textarea')
      ta?.focus()
    }, [])

    const handleFileSelect = useCallback(() => {
      if (fileInputRef.current) {
        fileInputRef.current.value = ''
        fileInputRef.current.click()
      }
    }, [])

    const handleFilesAdded = useCallback(
      (e: React.ChangeEvent<HTMLInputElement>) => {
        const selected = Array.from(e.target.files ?? [])
        if (selected.length > 0) onAttach(selected)
        e.target.value = ''
      },
      [onAttach]
    )

    // drag-and-drop attachment support (non-image files; image drops inside
    // the textarea convert to markdown and stop propagation, so they never
    // reach this handler)
    // Whole-mail preview. It belongs here rather than in the text block
    // because only the composer knows every block — and a preview of one
    // block is what made the old one lie.
    const [previewing, setPreviewing] = useState(false)

    const [dragging, setDragging] = useState(false)
    const dragCounter = useRef(0)
    const handleDragEnter = useCallback((e: React.DragEvent) => {
      e.preventDefault()
      dragCounter.current++
      if (e.dataTransfer.types.includes('Files')) setDragging(true)
    }, [])
    const handleDragLeave = useCallback((e: React.DragEvent) => {
      e.preventDefault()
      dragCounter.current--
      if (dragCounter.current === 0) setDragging(false)
    }, [])
    const handleDragOver = useCallback((e: React.DragEvent) => {
      e.preventDefault()
    }, [])
    const handleDrop = useCallback(
      (e: React.DragEvent) => {
        e.preventDefault()
        dragCounter.current = 0
        setDragging(false)
        const files = Array.from(e.dataTransfer.files)
        if (files.length > 0) onAttach(files)
      },
      [onAttach]
    )

    // wrapper that shows a delete button on hover for removable blocks
    const Removable = useCallback(
      ({
        children,
        className = '',
        id,
      }: {
        children: ReactNode
        className?: string
        id: string
      }) => (
        <div className={`group relative ${className}`}>
          {children}
          <button
            aria-label={t('composer.removeBlock')}
            className="touch-target bg-surface text-fg-muted hover:bg-danger/10 hover:text-danger absolute top-1 right-2 z-10 rounded-full p-1 opacity-100 shadow-sm transition-opacity md:p-0.5 md:opacity-0 md:group-hover:opacity-100"
            onClick={() => removeBlock(id)}
            type="button"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      ),
      [removeBlock, t]
    )

    const multipleTextBlocks = blocks.filter((block) => block.type === 'text').length > 1
    const renderBlock = (block: AnyBlock, index: number) => {
      const key = block.id
      const isFirstText = block.type === 'text' && index === 0
      const isAutoManaged = block.type === 'signature' || block.type === 'quote'
      const canRemove = !isFirstText && !isAutoManaged

      switch (block.type) {
        case 'divider':
          return (
            <div className="group relative flex items-center px-4" key={key}>
              <div className="flex-1">
                <DividerBlock />
              </div>
              <button
                aria-label={t('composer.removeDivider')}
                className="touch-target bg-surface text-fg-muted hover:bg-danger/10 hover:text-danger ml-2 shrink-0 rounded-full p-1 opacity-100 shadow-sm transition-opacity md:p-0.5 md:opacity-0 md:group-hover:opacity-100"
                onClick={() => removeBlock(block.id)}
                type="button"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            </div>
          )

        case 'quote':
          return (
            <QuoteBlock
              data={block.data as QuoteBlockData}
              key={key}
              mode={mode === 'forward' ? 'forward' : 'reply'}
              onChange={(data) => updateBlock(block.id, data)}
            />
          )

        case 'signature':
          return (
            <Suspense fallback={null} key={key}>
              <SignatureBlock
                data={block.data as SignatureBlockData}
                disabled={disabled}
                onChange={(data) => updateBlock(block.id, data)}
              />
            </Suspense>
          )

        case 'text':
          return canRemove ? (
            <Removable id={block.id} key={key}>
              <TextBlock
                compact={multipleTextBlocks}
                data={block.data as TextBlockData}
                disabled={disabled}
                onChange={(data) => updateBlock(block.id, data)}
                onSubmit={onSubmit}
                placeholder={t('composer.continue')}
              />
            </Removable>
          ) : (
            <TextBlock
              compact={multipleTextBlocks}
              data={block.data as TextBlockData}
              disabled={disabled}
              key={key}
              onChange={(data) => updateBlock(block.id, data)}
              onSubmit={onSubmit}
              placeholder={placeholder}
            />
          )

        default:
          return null
      }
    }

    return (
      <div
        className="relative flex h-full flex-col"
        onDragEnter={handleDragEnter}
        onDragLeave={handleDragLeave}
        onDragOver={handleDragOver}
        onDrop={handleDrop}
      >
        {dragging && (
          <div className="border-accent bg-accent/10 absolute inset-0 z-10 flex items-center justify-center rounded-lg border-2 border-dashed">
            <p className="text-accent text-sm font-medium">{t('composer.drop')}</p>
          </div>
        )}
        {/* block content area — or the whole mail, as it will arrive */}
        {previewing ? (
          <EmailPreview blocks={blocks} />
        ) : (
          <div
            className={`flex min-h-0 flex-1 cursor-text flex-col overflow-x-hidden overflow-y-auto ${disabled ? 'pointer-events-none opacity-50' : ''}`}
            onClick={handleAreaClick}
            ref={scrollAreaRef}
          >
            {blocks.map((block, i) => renderBlock(block, i))}
          </div>
        )}

        {/* add block bar */}
        <div className="border-border flex shrink-0 items-center border-t px-4 py-1.5">
          <AddBlockMenu onAdd={(type) => addBlock(type)} onAddFile={handleFileSelect} />
          <input
            className="hidden"
            multiple
            onChange={handleFilesAdded}
            ref={fileInputRef}
            type="file"
          />
          <button
            className="text-fg-muted hover:text-fg ml-auto text-xs underline"
            onClick={() => setPreviewing((v) => !v)}
            type="button"
          >
            {t(either(previewing, 'composer.backToEditing', 'compose.preview'))}
          </button>
        </div>
      </div>
    )
  }
)

function authoredBlocks(blocks: readonly AnyBlock[]) {
  return blocks.filter((block) => block.type !== 'quote' && block.type !== 'signature')
}

function htmlToText(html: string): string {
  if (typeof window === 'undefined' || !html) return html ?? ''
  const doc = new DOMParser().parseFromString(html, 'text/html')
  for (const br of Array.from(doc.querySelectorAll('br'))) {
    br.replaceWith('\n')
  }
  for (const block of Array.from(doc.querySelectorAll('p, div, li, h1, h2, h3, h4, h5, h6'))) {
    block.append('\n')
  }
  const text = doc.body.textContent ?? ''
  return text.replace(/\n{3,}/g, '\n\n').trim()
}

function renderTextBlockHtml(data: TextBlockData): string {
  if (data.format === 'markdown') {
    return renderMarkdownToHtml(data.content)
  }
  return data.html
}

// best-effort html → plaintext used by the legacy setComposeContent path
function restoreBlocks(markdown: string, layout?: DraftBodyLayout): AnyBlock[] {
  const text = (content: string) => createBlock('text', { content, format: 'markdown', html: '' })
  const plain = () => [text(markdown)]
  if (!layout?.length) return plain()
  let offset = 0
  const blocks: AnyBlock[] = []
  for (const entry of layout) {
    if (blocks.length) {
      if (!markdown.startsWith('\n\n', offset)) return plain()
      offset += 2
    }
    if (entry.type === 'divider') {
      if (!markdown.startsWith('\n---\n', offset)) return plain()
      blocks.push(createBlock('divider', {}))
      offset += 5
    } else {
      const end = offset + entry.utf16_length
      if (end > markdown.length) return plain()
      blocks.push(text(markdown.slice(offset, end)))
      offset = end
    }
  }
  return offset === markdown.length ? blocks : plain()
}
