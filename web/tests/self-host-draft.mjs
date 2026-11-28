// Reopen the same draft that the native-format request updated before backup.
export async function checkRestoredDraft(page) {
  await page.getByText('Drafts', { exact: true }).first().click()
  await page.getByText('Updated delivery notes', { exact: true }).click()
  await page.getByLabel('Subject', { exact: true }).waitFor()
  await page.waitForFunction(() => {
    const editors = [...document.querySelectorAll('textarea')].filter((el) => el.offsetHeight > 0)
    return editors.length === 2 && editors[0].value === 'Delivery notes' && editors[1].value === '📬'
  })
  const link = page.getByRole('link', { name: 'notes.bin', exact: true })
  await link.waitFor()
  const bytes = await link.evaluate(async (el) => {
    const response = await fetch(el.href)
    if (!response.ok) throw new Error(`Attachment download returned HTTP ${response.status}`)
    return [...new Uint8Array(await response.arrayBuffer())]
  })
  if (bytes.length !== 256 || bytes.some((byte, index) => byte !== index)) {
    throw new Error('The attachment opened from the composer has unexpected bytes')
  }
}
