// End-to-end test of a product view in the advanced shell, by keyboard only (SPEC R15, R16; ADR 0043 decisions 2 and 3): open a
// toyclone file, reach the product view through the navigation, make one edit in it, undo and redo it, and save. The saved
// file is the file that the core builds from the same edit. No pointer action.
import { expect, test } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';
import { corpusOf } from './support/corpus.js';

const toyclone = corpusOf('toyclone');
const NAME = 'image_a_basic.tcimg';

// the keyboard way to press a button: the focus goes to it, Enter activates it
async function press(page: Page, button: Locator): Promise<void> {
  await button.focus();
  await page.keyboard.press('Enter');
}

test('a product view edits through the session; undo, redo and save work by keyboard alone', async ({ page }) => {
  await page.goto('/?shell=advanced&scheme=light&product=view');
  await expect(page.locator('html')).toHaveAttribute('data-harness', 'ready');
  const bytes = toyclone.bytesOf('files', NAME);
  await page.evaluate(([n, b]) => window.rigpackHarness.queueFile(n as string, b as number[]), [NAME, Array.from(bytes)]);

  const bar = page.getByRole('toolbar', { name: 'Actions' });
  const nav = page.getByRole('navigation', { name: 'Sections' });
  const entry = nav.getByRole('button', { name: 'Product rename', exact: true });
  // the view needs a document: its entry is disabled until a file is open
  await expect(entry).toBeDisabled();
  await press(page, bar.getByRole('button', { name: 'Open', exact: true }));
  await expect(entry).toBeEnabled();

  await press(page, entry);
  await expect(entry).toHaveAttribute('aria-current', 'page');
  await expect(page.getByRole('heading', { name: 'Product rename', level: 2 })).toBeVisible();

  await press(page, page.getByRole('button', { name: 'Rename slot 1', exact: true }));
  await expect(page.getByRole('status', { name: 'Status' })).toContainText('Edited');
  await press(page, bar.getByRole('button', { name: 'Undo', exact: true }));
  await expect(page.getByRole('status', { name: 'Status' })).toContainText('Saved');
  await press(page, bar.getByRole('button', { name: 'Redo', exact: true }));
  await expect(page.getByRole('status', { name: 'Status' })).toContainText('Edited');

  await press(page, bar.getByRole('button', { name: 'Save edited file', exact: true }));
  await expect.poll(async () => (await page.evaluate(() => window.rigpackHarness.saves())).length).toBe(1);
  const [saved] = await page.evaluate(() => window.rigpackHarness.saves());
  const expected = await page.evaluate(([b, list, slot, values]) => window.rigpackHarness.buildEdit(b as number[], list as string, slot as number, values as Record<string, unknown>), [
    Array.from(bytes),
    'tc.channels',
    1,
    { name: 'Prod1' },
  ]);
  expect(saved?.text).toBeNull();
  expect(Buffer.from(saved?.bytes ?? []).equals(Buffer.from(expected))).toBe(true);
});
