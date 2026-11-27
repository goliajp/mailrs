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

const web = { ...stable, tag_name: 'web-v2026.09.10-1' }
const preview = { ...stable, prerelease: true }
const incomplete = { ...stable, assets: [asset(name)] }
const older = JSON.parse(JSON.stringify(stable).replaceAll('2.30.0', '2.29.0'))
const download = /Download Mailrs 2\.30\.0/
for (const [label, latest, pages, expected] of [
  ['stable kit', stable, [], download],
  ['web release ahead of server', web, [[web, preview, stable]], download],
  ['server on second page', web, [Array(20).fill(web), [stable]], download],
  ['no stable server', preview, [[preview, web]], /No stable server/],
  ['missing checksum', incomplete, [], /has no self-host/],
  ['incomplete server ahead of older kit', web, [[incomplete, older]], /has no self-host/],
  [
    'untrusted archive link',
    {
      ...stable,
      assets: [
        { ...asset(name), browser_download_url: 'https://example.org/archive' },
        asset(name + '.sha256'),
      ],
    },
    [],
    /has no self-host/,
  ],
  ['empty release catalog', 404, [[]], /No stable server/],
  ['API unavailable', null, [], /Find the archive/],
  ['catalog unavailable after web release', web, [null], /Find the archive/],
]) {
  test(label, async () => {
    const page = await browser.newPage()
    try {
      const pending = [...pages]
      await page.route('https://api.github.com/**', (route) => {
        let result = latest
        if (route.request().url() !== api) {
          assert.equal(
            route.request().url(),
            api.replace('/latest', '') + '?per_page=20&page=' + (pages.length - pending.length + 1)
          )
          result = pending.shift()
        }
        if (result === 404) return route.fulfill({ json: {}, status: 404 })
        return route.fulfill({ json: result ?? {}, status: result ? 200 : 403 })
      })
      await page.goto(url, { waitUntil: 'networkidle' })
      const slot = page.locator('#release-download')
      await slot.filter({ hasText: expected }).waitFor()
      assert.equal(pending.length, 0)
      const links = await slot.locator('a').evaluateAll((as) => as.map((a) => a.href))
      assert.deepEqual(
        links,
        expected === download ? stable.assets.map((a) => a.browser_download_url) : [releases]
      )
    } finally {
      await page.close()
    }
  })
}
