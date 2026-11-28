// Reopen the draft as saved in the backup.
export async function checkRestoredDraft(page, { subject, to }) {
  await page.getByText('Drafts', { exact: true }).first().click()
  await page.getByText(subject, { exact: true }).click()
  await page.getByLabel('Subject', { exact: true }).waitFor()
  await page.waitForFunction(() => {
    const editors = [...document.querySelectorAll('textarea')].filter((el) => el.offsetHeight > 0)
    return editors.length === 2 && editors[0].value === 'Delivery notes' && editors[1].value === '📬'
  })
  const recipient = await page.getByPlaceholder('recipient@example.com').inputValue()
  const openedSubject = await page.getByLabel('Subject', { exact: true }).inputValue()
  if (recipient !== to || openedSubject !== subject) {
    throw new Error('The composer reopened the draft with a different recipient or subject')
  }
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
