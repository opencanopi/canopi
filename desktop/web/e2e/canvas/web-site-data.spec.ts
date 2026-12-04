/**
 * Real-browser Web Site data parity suite for 2.1.3 N5e-2 (ADR 0030, 2.1-Q122):
 * opens a new Design, opens the Site data panel from the panel rail (no Desktop-only gate),
 * and verifies Safari/Firefox bfcache pagehide/pageshow with OPFS handlers attached does not throw.
 */
import { expect, test } from '../support/offline'

test.describe('Web Site data parity (2.1.3 N5e-2)', () => {
  test('2.1.3 N5e-2: Site data panel opens on Web without a Desktop gate and survives bfcache pagehide/pageshow', async ({ page }) => {
    const errors: string[] = []
    page.on('pageerror', (err) => errors.push(err.message))

    await page.goto('')
    await expect(page.locator('[data-start-screen]')).toBeVisible()

    // Create a new Design from the start screen so design-scoped panels (Site data) are enabled.
    await page.getByRole('button', { name: /new design/i }).first().click()
    await expect(page.locator('[data-start-screen]')).toBeHidden()
    const skipLocate = page.getByRole('button', { name: /skip/i }).first()
    if (await skipLocate.isVisible()) await skipLocate.click()

    // Open Site data from the panel rail (no Desktop-only gate).
    const siteDataTab = page.locator('[data-panel-rail] [data-panel="site-data"]')
    await expect(siteDataTab).toBeVisible()
    await expect(siteDataTab).toBeEnabled()
    await siteDataTab.click()

    // Verify Site data panel mounted unconditionally (no Desktop-only gate) and Data library dialog opens.
    const siteDataPanel = page.locator('aside[aria-label="Site data"]')
    await expect(siteDataPanel).toBeVisible()
    const dataLibBtn = siteDataPanel.getByRole('button', { name: /data library/i }).first()
    await expect(dataLibBtn).toBeVisible()
    await dataLibBtn.click()
    await expect(page.getByRole('dialog').first()).toBeVisible()

    // Exercise live OPFS bfcache pagehide/pageshow handlers attached in editions/web/boot.ts.
    await page.evaluate(() => {
      window.dispatchEvent(new PageTransitionEvent('pagehide', { persisted: true }))
      window.dispatchEvent(new PageTransitionEvent('pageshow', { persisted: true }))
    })

    expect(errors).toEqual([])
  })
})
