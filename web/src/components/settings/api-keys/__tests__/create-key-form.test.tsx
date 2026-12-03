import { fireEvent, render, screen } from '@testing-library/react'
import { expect, it, vi } from 'vitest'

import { CreateKeyForm } from '../create-key-form'

it('sends the local expiration as an instant and rejects past dates', () => {
  const create = vi.fn()
  render(<CreateKeyForm busy={false} onCancel={() => {}} onCreate={create} />)
  fireEvent.change(screen.getByPlaceholderText('ci-deploy-bot'), {
    target: { value: 'automation' },
  })
  const field = screen.getByLabelText('Expiration (optional, local time)')
  const submit = screen.getByRole('button', { name: 'Create key' })
  fireEvent.change(field, { target: { value: '2000-01-01T12:00' } })
  expect(submit).toBeDisabled()
  const local = '2099-01-01T12:00'
  fireEvent.change(field, { target: { value: local } })
  fireEvent.click(submit)
  expect(create).toHaveBeenCalledWith({
    expiresAt: new Date(local).toISOString(),
    name: 'automation',
    preset: 'mail:write',
  })
})
