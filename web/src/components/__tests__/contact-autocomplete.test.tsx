import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { useState } from 'react'
import { afterEach, expect, it, vi } from 'vitest'

import { ContactAutocomplete } from '@/components/contact-autocomplete'
import { parseAddressList } from '@/lib/send-mail'
import { fetchContactSuggestions } from '@/wire/endpoints/contacts'

vi.mock('@/wire/endpoints/contacts', () => ({ fetchContactSuggestions: vi.fn() }))
afterEach(cleanup)

function Field() {
  const [value, setValue] = useState('')
  return <ContactAutocomplete onChange={setValue} value={value} />
}

it('keeps each selected contact as one recipient in the outgoing list', async () => {
  const contact = 'Patel, Mira <mira@example.test>'
  vi.mocked(fetchContactSuggestions).mockResolvedValue([contact])
  render(
    <QueryClientProvider client={new QueryClient()}>
      <Field />
    </QueryClientProvider>
  )
  const field = screen.getByRole<HTMLInputElement>('combobox')
  const first = String.raw`"Avery \"AJ\", Lee; office" <lee@example.test>`
  fireEvent.change(field, { target: { value: first + '; "Patel, Mi' } })
  await screen.findByRole('option', { name: contact })
  expect(fetchContactSuggestions).toHaveBeenCalledWith('Patel, Mi', 5, expect.any(AbortSignal))
  fireEvent.keyDown(field, { key: 'ArrowDown' })
  fireEvent.keyDown(field, { key: 'Enter' })
  expect(field.value).toBe(first + '; "Patel, Mira" <mira@example.test>, ')
  expect(parseAddressList(field.value)).toEqual([first, '"Patel, Mira" <mira@example.test>'])
})

it('drops the previous result as soon as typing changes and keeps a late result closed after blur', async () => {
  const later = Promise.withResolvers<string[]>()
  vi.mocked(fetchContactSuggestions).mockImplementation((term) =>
    term === 'Lee' ? Promise.resolve(['Lee <lee@example.test>']) : later.promise
  )
  render(
    <QueryClientProvider client={new QueryClient()}>
      <Field />
    </QueryClientProvider>
  )
  const field = screen.getByRole<HTMLInputElement>('combobox')
  fireEvent.change(field, { target: { value: 'Lee' } })
  const lee = await screen.findByRole('option', { name: /Lee/ })
  fireEvent.keyDown(field, { key: 'ArrowDown' })
  expect(field.getAttribute('aria-activedescendant')).toBe(lee.id)
  fireEvent.change(field, { target: { value: 'Mira' } })
  expect(field.getAttribute('aria-expanded')).toBe('false')
  expect(field.hasAttribute('aria-activedescendant')).toBe(false)
  fireEvent.keyDown(field, { key: 'Enter' })
  expect(field.value).toBe('Mira')
  await vi.waitFor(() =>
    expect(fetchContactSuggestions).toHaveBeenCalledWith('Mira', 5, expect.any(AbortSignal))
  )
  fireEvent.blur(field)
  await act(async () => later.resolve(['Mira <mira@example.test>']))
  expect(screen.queryByRole('listbox')).toBeNull()
  fireEvent.focus(field)
  const mira = await screen.findByRole('option', { name: /Mira/ })
  fireEvent.keyDown(field, { key: 'ArrowUp' })
  fireEvent.keyDown(field, { isComposing: true, key: 'Enter' })
  expect(field.value).toBe('Mira')
  fireEvent.keyDown(field, { key: 'Escape' })
  expect(field.getAttribute('aria-expanded')).toBe('false')
  fireEvent.keyDown(field, { key: 'ArrowDown' })
  fireEvent.click(await screen.findByRole('option', { name: mira.textContent ?? '' }))
  expect(field.value).toBe('Mira <mira@example.test>, ')
})
