import { fireEvent, render, screen } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'

import { TextBlock } from '@/components/composer/blocks/text-block'

afterEach(() => vi.restoreAllMocks())

it.each([
  ['Linux x86_64', 'Ctrl+Enter', 'ctrlKey'],
  ['Win32', 'Ctrl+Enter', 'ctrlKey'],
  ['MacIntel', 'Cmd+Enter', 'metaKey'],
  ['iPad', 'Cmd+Enter', 'metaKey'],
])('shows the send shortcut for %s and accepts it', (platform, shortcut, modifier) => {
  vi.spyOn(navigator, 'platform', 'get').mockReturnValue(platform)
  const submit = vi.fn()
  render(
    <TextBlock
      data={{ content: 'Reply', format: 'markdown', html: '' }}
      onChange={() => {}}
      onSubmit={submit}
    />
  )
  expect(screen.getByText(`Markdown · ${shortcut} to send`)).toBeVisible()
  const body = screen.getByRole('textbox')
  fireEvent.keyDown(body, { key: 'Enter' })
  expect(submit).not.toHaveBeenCalled()
  fireEvent.keyDown(body, { key: 'Enter', [modifier]: true })
  expect(submit).toHaveBeenCalledOnce()
})
