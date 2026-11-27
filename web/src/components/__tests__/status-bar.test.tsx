import { render, screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'

import { StatusBarView } from '../status-bar'

const BASE = {
  diagnostics: true,
  realtime: 'connected' as const,
  section: 'Mail',
  webVersion: '2026.07.07',
}

describe('<StatusBarView />', () => {
  it('shows mailbox connection status without implementation details outside diagnostics', () => {
    const { rerender } = render(
      <StatusBarView {...BASE} backend={{ kevy: true, status: 'ok' }} diagnostics={false} />
    )
    expect(screen.getByText('Connected')).toBeVisible()
    expect(screen.queryByText(/Kevy|Backend|Realtime/)).toBeNull()
    expect(screen.queryByTestId('web-version')).toBeNull()
    rerender(<StatusBarView {...BASE} backend={null} diagnostics={false} realtime="offline" />)
    expect(screen.getByText('Offline')).toBeVisible()
  })

  it('renders both indicators with their labels visible', () => {
    render(<StatusBarView {...BASE} backend={{ status: 'healthy', version: '2.0.0' }} />)
    expect(screen.getByText('Backend')).toBeInTheDocument()
    expect(screen.getByText('Realtime')).toBeInTheDocument()
  })

  it('shows the current section', () => {
    render(<StatusBarView {...BASE} backend={{ status: 'healthy' }} section="Admin" />)
    expect(screen.getByText('Admin')).toBeInTheDocument()
  })

  it('renders the identity when provided', () => {
    render(<StatusBarView {...BASE} backend={{ status: 'healthy' }} identity="lihao@golia.jp" />)
    expect(screen.getByText('lihao@golia.jp')).toBeInTheDocument()
  })

  it('never shows "undefined" for the api version, even before the probe answers', () => {
    render(<StatusBarView {...BASE} backend={null} />)
    expect(screen.queryByTestId('api-version')).toBeNull()
    expect(screen.getByTestId('web-version')).toHaveTextContent(BASE.webVersion)
  })

  it('renders the api version once it is present', () => {
    render(<StatusBarView {...BASE} backend={{ status: 'healthy', version: '2.0.0' }} />)
    expect(screen.getByTestId('api-version')).toHaveTextContent('2.0.0')
  })

  it('omits development version placeholders', () => {
    render(
      <StatusBarView {...BASE} backend={{ status: 'healthy', version: '0.0.0' }} webVersion="dev" />
    )
    expect(screen.queryByTestId('web-version')).toBeNull()
    expect(screen.queryByTestId('api-version')).toBeNull()
  })

  it('renders pg / kevy check pills only when the backend reports those fields', () => {
    // Fastcore's /api/health doesn't include pg / kevy — the pills should
    // not be visible when the fields are absent.
    const { queryByText, rerender } = render(
      <StatusBarView {...BASE} backend={{ status: 'healthy' }} />
    )
    expect(queryByText(/^PG/)).toBeNull()

    rerender(<StatusBarView {...BASE} backend={{ kevy: true, pg: true, status: 'healthy' }} />)
    // The pg / kevy check pills are hidden below md breakpoint (jsdom's
    // default is a narrow viewport); assert via title on the wrapper span.
    expect(screen.getByText(/PG ✓/)).toBeInTheDocument()
    expect(screen.getByText(/Kevy ✓/)).toBeInTheDocument()
  })
})
