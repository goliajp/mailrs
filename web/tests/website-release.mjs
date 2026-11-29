// Exercise the shipped installation page with a fixed release catalog.
import assert from 'node:assert/strict'
import { execFileSync, spawnSync } from 'node:child_process'
import { copyFileSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { after, before, test } from 'node:test'
import { fileURLToPath } from 'node:url'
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
const websiteName = 'mailrs-website-2.30.0.tar.gz'
const websiteAssets = [asset(websiteName), asset(websiteName + '.sha256')]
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

function verifyUnpackInstructions(instructions) {
  const directory = mkdtempSync(join(tmpdir(), 'mailrs-kit-'))
  const archive = join(directory, name)
  const extracted = join(directory, 'mailrs-self-host-2.30.0')
  const unpack = () => spawnSync('sh', ['-c', instructions + ' && test -f configure.py'], { cwd: directory })
  try {
    const pack = fileURLToPath(new URL('../../scripts/package-self-host.py', import.meta.url))
    execFileSync('python3', [pack, '2.30.0', directory])
    assert.equal(unpack().status, 0)
    rmSync(extracted, { recursive: true })
    const original = readFileSync(archive)
    writeFileSync(archive, 'changed during download', { flag: 'a' })
    assert.notEqual(unpack().status, 0)
    assert.equal(existsSync(extracted), false)
    writeFileSync(archive, original)
    copyFileSync(archive, join(directory, 'other.tar.gz'))
    const checksum = archive + '.sha256'
    writeFileSync(checksum, readFileSync(checksum, 'utf8').replace(name, 'other.tar.gz'))
    assert.notEqual(unpack().status, 0)
    assert.equal(existsSync(extracted), false)
  } finally {
    rmSync(directory, { recursive: true, force: true })
  }
}

const web = { ...stable, tag_name: 'web-v2026.09.10-1' }
const preview = { ...stable, prerelease: true }
const incomplete = { ...stable, assets: [asset(name)] }
const older = JSON.parse(JSON.stringify(stable).replaceAll('2.30.0', '2.29.0'))
const missingChecksum = /checksum for Mailrs 2\.30\.0 is unavailable/
const missingArchive = /installation archive for Mailrs 2\.30\.0 is unavailable/
const download = /Download Mailrs 2\.30\.0/
for (const [label, latest, pages, expected] of [
  ['stable kit', stable, [], download],
  ['website and server assets share a release', { ...stable, assets: [...websiteAssets, ...stable.assets] }, [], download],
  ['only the website was uploaded', { ...stable, assets: websiteAssets }, [], missingArchive],
  ['web release ahead of server', web, [[web, preview, stable]], download],
  ['server on second page', web, [Array(20).fill(web), [stable]], download],
  ['unmarked candidate ahead of stable', { ...stable, tag_name: 'v3.0.0-rc.3' },
    [[{ ...stable, tag_name: 'v3.0.0-rc.3' }, stable]], download],
  ['draft ahead of stable', { ...stable, draft: true }, [[{ ...stable, draft: true }, stable]], download],
  ['no stable server', preview, [[preview, web]], /No stable server/],
  ['missing checksum', incomplete, [], missingChecksum],
  ['incomplete server ahead of older kit', web, [[incomplete, older]], missingChecksum],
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
    missingArchive,
  ],
  ['checksum upload still in progress', {
    ...stable, assets: [asset(name), { ...asset(name + '.sha256'), state: 'starter', size: 0 }],
  }, [], missingChecksum],
  ['only the checksum was uploaded', { ...stable, assets: [asset(name + '.sha256')] }, [], missingArchive],
  ['empty release catalog', 404, [[]], /No stable server/],
  ['API unavailable', null, [], /Couldn’t check/],
  ['catalog unavailable after web release', web, [null], /Couldn’t check/],
]) {
  test(label, async () => {
    const page = await browser.newPage({ viewport: { width: 390, height: 844 } })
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
      const position = await slot.boundingBox()
      assert.ok(position && position.y + position.height <= 844, 'kit availability is visible before scrolling')
      const delivery = page.locator('#release-delivery-guide a')
      const recovery = page.locator('#release-recovery-guide a')
      const upgrade = page.locator('#release-upgrade-guide a')
      if (expected === download) {
        assert.equal(await delivery.getAttribute('href'),
          'https://github.com/goliajp/mailrs/blob/v2.30.0/deploy/self-host/README.md#create-and-check-a-mailbox')
        assert.equal(await recovery.getAttribute('href'),
          'https://github.com/goliajp/mailrs/blob/v2.30.0/deploy/self-host/README.md#backup-and-recovery')
        assert.equal(await upgrade.getAttribute('href'),
          'https://github.com/goliajp/mailrs/blob/v2.30.0/deploy/self-host/README.md#upgrade-and-roll-back')
      } else {
        assert.equal(await delivery.count(), 0)
        assert.match(await page.locator('#cutover').textContent(), /deploy\/self-host\/README\.md/)
        assert.equal(await recovery.count(), 0)
        assert.match(await page.locator('#recovery').textContent(), /deploy\/self-host\/README\.md/)
        assert.equal(await upgrade.count(), 0)
        assert.match(await page.locator('#upgrade').textContent(), /deploy\/self-host\/README\.md/)
      }
      const serverDownload = page.locator('#server-download')
      assert.equal(await serverDownload.isVisible(), expected === download)
      if (label === 'stable kit') {
        await serverDownload.locator('summary').click()
        const commands = await page.locator('#release-fetch').innerText()
        // Intercept curl at the shell boundary and compare exactly what the
        // operator would fetch with the two published download links.
        const run = stub => spawnSync('sh', ['-c', stub + '\n' + commands], { encoding: 'utf8' })
        const downloaded = run('curl() { test "$1" = -fLO && printf "%s\\n" "$2"; }')
        assert.equal(downloaded.status, 0)
        assert.deepEqual(downloaded.stdout.trim().split('\n'), stable.assets.map(a => a.browser_download_url))
        const failed = run('curl() { echo "$2"; return 22; }')
        assert.equal(failed.status, 22)
        assert.equal(failed.stdout.trim(), stable.assets[0].browser_download_url)
      }
      const previousKit = page.locator('summary', { hasText: 'Use a kit you already downloaded' })
      const unavailable = expected === missingChecksum || expected === missingArchive || expected.source === 'No stable server'
      assert.equal(await previousKit.count(), unavailable ? 1 : 0)
      if (unavailable) {
        assert.equal(await page.locator('#release-unpack').isVisible(), false)
        await previousKit.focus()
        await page.keyboard.press('Enter')
      }
      assert.equal(await page.locator('#release-unpack').isVisible(), true)
      const instructions = await page.locator('#release-unpack').textContent()
      if (expected === download) {
        const kitLinks = await slot.locator('a').evaluateAll(links => links.map(link => link.getBoundingClientRect().height))
        assert.ok(kitLinks.every(height => height >= 44), 'each kit action has its own touch target')
        assert.match(instructions, /^kit=mailrs-self-host-2\.30\.0\n/)
        assert.doesNotMatch(instructions, /\*/)
      } else {
        assert.doesNotMatch(instructions, /^kit=/)
      }
      if (label === 'stable kit' || label === 'API unavailable') {
        verifyUnpackInstructions(instructions)
        await page.evaluate(() => {
          Object.defineProperty(navigator, 'clipboard', { value: {
            writeText: () => Promise.reject(new Error('Clipboard unavailable')),
          } })
        })
        const copy = page.locator('.shell-example').filter({ has: page.locator('#release-unpack') })
          .getByRole('button', { name: 'Copy', exact: true })
        await copy.focus()
        await page.keyboard.press('Enter')
        await page.getByRole('button', { name: 'Selected · copy manually' }).waitFor()
        assert.equal(await page.evaluate(() => window.getSelection().toString()), instructions)
      }
      assert.equal(pending.length, 0)
      const links = await slot.locator('a').evaluateAll((as) => as.map((a) => a.href))
      if (expected === download) {
        assert.deepEqual(links, [...stable.assets.map(asset => asset.browser_download_url),
          'https://github.com/goliajp/mailrs/blob/v2.30.0/deploy/self-host/README.md'])
      } else if (expected === missingChecksum || expected === missingArchive) {
        assert.deepEqual(links, [releases + '/tag/v2.30.0', 'https://mail.golia.ai/'])
      } else if (expected.source === 'No stable server') {
        assert.deepEqual(links, [releases, 'https://mail.golia.ai/'])
      } else {
        assert.deepEqual(links, [releases])
      }
    } finally {
      await page.close()
    }
  })
}

test('retrying the release lookup keeps the installation guide open', async () => {
  const page = await browser.newPage({ viewport: { width: 390, height: 844 } })
  try {
    let requests = 0
    await page.route(api, route => {
      requests++
      return requests < 3 ? route.fulfill({ status: 503, body: '' }) : route.fulfill({ json: stable })
    })
    await page.goto(url)
    const slot = page.locator('#release-download')
    const retry = slot.getByRole('button', { name: 'Try again' })
    await retry.waitFor({ timeout: 2500 })
    await slot.getByText('Files to find under Assets', { exact: true }).click()
    assert.deepEqual(await slot.locator('li code').allTextContents(), [
      'mailrs-self-host-VERSION.tar.gz', 'mailrs-self-host-VERSION.tar.gz.sha256',
    ])
    await retry.focus()
    await page.keyboard.press('Enter')
    await page.waitForFunction(() => document.activeElement?.textContent === 'Try again')
    assert.ok(await slot.locator('li code').first().isVisible(), 'an unsuccessful retry collapsed the open manual instructions')
    await page.keyboard.press('Enter')
    const archive = slot.getByRole('link', { name: download })
    await archive.waitFor()
    assert.equal(await archive.getAttribute('href'), stable.assets[0].browser_download_url)
    assert.ok(await archive.evaluate(a => a === document.activeElement))
    assert.equal(requests, 3)
    assert.equal(await page.locator('#server-download').isVisible(), true)
  } finally {
    await page.close()
  }
})

test('a stalled release catalog leaves the releases link reachable', async () => {
  const page = await browser.newPage()
  try {
    await page.clock.install()
    const intercepted = page.waitForRequest(api)
    await page.route(api, () => {})
    await page.goto(url, { waitUntil: 'domcontentloaded' })
    await intercepted
    await page.clock.fastForward(10_001)
    const catalog = page.locator('#release-download').getByRole('link', { name: 'Browse releases' })
    await catalog.waitFor({ timeout: 2500 })
    assert.equal(await catalog.getAttribute('href'), releases)
  } finally {
    await page.close()
  }
})


test('manual downloads distinguish production releases with JavaScript disabled', async () => {
  const page = await browser.newPage({ javaScriptEnabled: false, viewport: { width: 390, height: 844 } })
  try {
    await page.goto(url)
    const instructions = page.locator('#release-download')
    const filenames = instructions.locator('li code')
    assert.deepEqual(await filenames.allTextContents(), [
      'mailrs-self-host-VERSION.tar.gz',
      'mailrs-self-host-VERSION.tar.gz.sha256',
    ])
    for (const width of [375, 390]) {
      await page.setViewportSize({ width, height: 844 })
      const [archive, checksum] = await filenames.evaluateAll(nodes => nodes.map(node => {
        const range = document.createRange()
        range.selectNodeContents(node)
        return Array.from(range.getClientRects(), rect => ({
          top: rect.top, bottom: rect.bottom, left: rect.left, right: rect.right,
        }))
      }))
      assert.equal(archive.length, 1)
      assert.equal(checksum.length, 1)
      assert.ok(archive[0].bottom <= checksum[0].top)
      assert.ok([archive[0], checksum[0]].every(rect => rect.left >= 0 && rect.right <= width))
    }
    assert.match(await instructions.innerText(), /stable server version/)
    assert.match(await instructions.innerText(), /Pre-release.*testing/)
    assert.equal(await instructions.getByRole('link').getAttribute('href'), releases)
  } finally {
    await page.close()
  }
})

test('recovery commands stop before startup when preflight, creation or restore fails', async () => {
  const page = await browser.newPage()
  try {
    await page.route(api, route => route.abort())
    await page.goto(url + '#recovery')
    const summary = page.getByText('Start a recovered copy from the saved images', { exact: true })
    await summary.focus()
    await page.keyboard.press('Enter')
    const commands = summary.locator('..').locator('pre code').filter({ hasText: 'volume-backup.py preflight' })
    assert.equal(await commands.isVisible(), true)
    const script = await commands.textContent()
    const stages = ['preflight', 'create', 'restore', 'up']
    for (const fail of [...stages, 'none']) {
      const result = spawnSync('sh', ['-c', [
        'step() { echo "$1"; [ "$1" != "$fail" ] || return 3; }',
        'python3() { step "$2"; }',
        'docker() { step "$2"; }',
        script,
      ].join('\n')], { encoding: 'utf8', env: { ...process.env, fail, backup: '/example/backup' } })
      const count = fail === 'none' ? stages.length : stages.indexOf(fail) + 1
      assert.deepEqual(result.stdout.trim().split('\n'), stages.slice(0, count))
      assert.equal(result.status, fail === 'none' ? 0 : 3)
    }
  } finally {
    await page.close()
  }
})
