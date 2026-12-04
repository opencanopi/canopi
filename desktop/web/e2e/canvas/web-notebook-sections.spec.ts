/**
 * Real-browser Web Design Notebook sections suite for 2.1.3 N5e-1 (ADR 0030, 2.1-M563):
 * creates a Notebook section through the real UI, reloads the page, reopens the Notebook,
 * and verifies the section persists across reload in Chromium, WebKit, and Firefox.
 */
import { expect, test } from '../support/offline'

test.describe('Web Design Notebook sections (2.1.3 N5e-1)', () => {
  test('2.1.3 N5e-1: creating a Notebook section through the UI persists across reload', async ({ page }) => {
    await page.goto('')
    await expect(page.locator('[data-start-screen]')).toBeVisible()

    // Open Design Notebook from the panel rail.
    const notebookTab = page.locator('[data-panel-rail] [data-panel="design-notebook"]')
    await expect(notebookTab).toBeVisible()
    await notebookTab.click()

    // Create a new section through the real Notebook UI.
    const newSectionBtn = page.getByRole('button', { name: /new section/i }).first()
    await expect(newSectionBtn).toBeVisible()
    await newSectionBtn.click()

    const nameInput = page.getByRole('textbox', { name: /section name/i }).first()
    await expect(nameInput).toBeVisible()
    await nameInput.fill('North Orchard')
    await nameInput.press('Enter')

    const sectionRow = page.locator('[data-notebook-section-row]').filter({ hasText: 'North Orchard' })
    await expect(sectionRow).toBeVisible()

    // Reload the page, reopen Design Notebook, and verify the section persisted.
    await page.reload()
    const reloadedTab = page.locator('[data-panel-rail] [data-panel="design-notebook"]')
    await expect(reloadedTab).toBeVisible()
    await reloadedTab.click()
    await expect(page.locator('[data-notebook-section-row]').filter({ hasText: 'North Orchard' })).toBeVisible()
  })
})
