import { cleanup, render } from '@testing-library/react'
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest'

import { HtmlFrame } from '../html-frame'

vi.mock('@/wire/endpoints/mail', () => ({ wirePrefetchThreadImages: vi.fn() }))

beforeAll(() => {
  // jsdom has none; the frame only measures with it
  vi.stubGlobal(
    'ResizeObserver',
    class {
      disconnect() {}
      observe() {}
      unobserve() {}
    }
  )
})

afterEach(cleanup)

function shadowHtml(container: HTMLElement): string {
  return container.querySelector('div')?.shadowRoot?.innerHTML ?? ''
}

// A cid: address left in the page is fetched by the browser and refused by
// the page's img-src policy; every one of them is a CSP report.
describe('cid: references no attachment resolves', () => {
  it('leaves none in a frame given no attachments', () => {
    const { container } = render(
      <HtmlFrame
        html={
          '<p>quoted</p><img alt="logo" src="cid:logo@x">' +
          '<table background="cid:bg@x"><tr><td>a</td></tr></table>' +
          '<img srcset="cid:a@x 1x, cid:b@x 2x">'
        }
      />
    )
    const html = shadowHtml(container)
    expect(html).toContain('quoted')
    expect(html).toContain('alt="logo"')
    expect(html).not.toMatch(/cid:/i)
  })

  it('leaves none when the attachment list has no such content-id', () => {
    const { container } = render(
      <HtmlFrame
        attachments={[
          { content_id: 'logo@x', content_type: 'image/png', filename: 'logo.png', size: 40 },
        ]}
        html='<img src="cid:logo@x"><img src="cid:missing@x">'
        uid={9}
      />
    )
    const images = [...(container.querySelector('div')?.shadowRoot?.querySelectorAll('img') ?? [])]
    expect(images.map((img) => img.getAttribute('src'))).toEqual([
      '/api/mail/messages/9/attachments/0',
      null,
    ])
  })

  it('leaves none in inline styles or style blocks', () => {
    const { container } = render(
      <HtmlFrame
        html={
          '<div><style>.hero { background: url( "cid:hero@x" ) no-repeat; }</style></div>' +
          '<div style="background-image:url(cid:bg@x);color:red">x</div>'
        }
      />
    )
    const html = shadowHtml(container)
    expect(html).toContain('color:red')
    expect(html).toContain('no-repeat')
    expect(html).not.toMatch(/cid:/i)
  })

  it('keeps addresses that only mention cid: elsewhere', () => {
    const { container } = render(
      <HtmlFrame html='<p>see cid:part@x in the source</p><img src="/api/mail/image/abc">' />
    )
    const html = shadowHtml(container)
    expect(html).toContain('see cid:part@x in the source')
    expect(html).toContain('src="/api/mail/image/abc"')
  })
})
