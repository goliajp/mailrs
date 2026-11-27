import assert from 'node:assert/strict'
import { test } from 'node:test'
import { chromium } from 'playwright'

const home = new URL('../../website/dist/index.html', import.meta.url).href

test('sample inbox links survive reload, back and forward', async () => {
  const browser = await chromium.launch()
  try {
    const page = await browser.newPage({ viewport: { width: 390, height: 844 } })
    const selected = async id => {
      await page.locator(`[data-message="${id}"][aria-current="true"]`).waitFor()
      assert.deepEqual(await page.locator('.reader article:visible').evaluateAll(nodes => nodes.map(node => node.id)), [id])
    }
    await page.goto(home)
    await selected('proof')
    await page.locator('[data-message="delivery"]').focus()
    await page.keyboard.press('Enter')
    await selected('delivery')
    assert.equal(page.url(), home + '#delivery')
    await page.reload()
    await selected('delivery')
    await page.locator('[data-message="gallery"]').click()
    await selected('gallery')
    await page.goBack()
    await selected('delivery')
    await page.goForward()
    await selected('gallery')
  } finally {
    await browser.close()
  }
})
