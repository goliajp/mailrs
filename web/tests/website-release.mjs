// Exercise the shipped installation page with a fixed release catalog.
import assert from 'node:assert/strict'
import { after, before, test } from 'node:test'
import { chromium } from 'playwright'

const releases = 'https://github.com/goliajp/mailrs/releases'
const api = 'https://api.github.com/repos/goliajp/mailrs/releases/latest'
const url = new URL('../../website/dist/install.html', import.meta.url).href
const name = 'mailrs-self-host-2.30.0.tar.gz'
const asset = (name) => ({
  browser_download_url: releases + '/download/v2.30.0/' + name,
  name,
  size: 15,
  state: 'uploaded',
})
const stable = {
  assets: [asset(name), asset(name + '.sha256')],
  draft: false,
  prerelease: false,
  tag_name: 'v2.30.0',
}
let browser
before(async () => {
  browser = await chromium.launch()
})
after(async () => {
  await browser?.close()
})

for (const [label, release, expected] of [
  ['stable kit', stable, /Download Mailrs 2\.30\.0/],
  ['web release', { ...stable, tag_name: 'web-v2026.09.10-1' }, /has no self-host/],
  ['missing checksum', { ...stable, assets: [asset(name)] }, /has no self-host/],
  ['prerelease', { ...stable, prerelease: true }, /has no self-host/],
  ['API unavailable', null, /Find the archive/],
]) {
  test(label, async () => {
    const page = await browser.newPage()
    try {
      await page.route(api, (route) =>
        route.fulfill({ json: release, status: release ? 200 : 403 })
      )
      await Promise.all([page.waitForResponse(api), page.goto(url)])
      const slot = page.locator('#release-download')
      await slot.filter({ hasText: expected }).waitFor()
      const links = await slot.locator('a').evaluateAll((as) => as.map((a) => a.href))
      assert.deepEqual(
        links,
        release === stable ? stable.assets.map((a) => a.browser_download_url) : [releases]
      )
    } finally {
      await page.close()
    }
  })
}
