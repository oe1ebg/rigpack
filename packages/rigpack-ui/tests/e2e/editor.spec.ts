// End-to-end test of the channel editor in Chromium (SPEC R15, R16; ADR 0045): the SVAR grid, the inspector, the delete
// confirmation, the sort and filter state, the offline rule and the save of an edited file, for both synthetic packs and in
// the second theme. The test works only through the page. No radio transport is requested.
import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';
import { corpusOf } from './support/corpus.js';
import type { RecordedSave } from './harness/main.js';

const scenarios = [
  { pack: 'toyclone', list: 'tc.channels', base: 'image_a_basic.tcimg', newName: 'Edit 1', select: (p: Page) => p.getByRole('gridcell', { name: 'Relay 7', exact: true }).click() },
  { pack: 'toypacket', list: 'tp.channels', base: 'image_d_lists.tpimg', newName: 'Ed1', select: (p: Page) => p.getByRole('row').nth(2).click() },
] as const;

const variants = [
  { name: 'light', query: 'shell=advanced&scheme=light' },
  { name: 'second-theme', query: 'shell=advanced&theme=second' },
];

const toolbar = (page: Page) => page.getByRole('toolbar', { name: 'Actions' });
const commands = (page: Page) => page.getByRole('toolbar', { name: /Entry commands/ });
const inspector = (page: Page) => page.getByRole('complementary', { name: 'Inspector' });
const count = (page: Page) => page.getByRole('status').filter({ hasText: / of \d+ entr/ });

for (const scenario of scenarios) for (const variant of variants) {
  test(`channel editor of ${scenario.pack} in ${variant.name}: duplicate, edit, delete with confirmation, undo, redo, save`, async ({ page }) => {
    const external: string[] = [];
    const problems: string[] = [];
    page.on('pageerror', (e) => problems.push(e.message));
    await page.setViewportSize({ width: 1280, height: 900 });
    await page.goto(`/?${variant.query}`);
    await expect(page.locator('html')).toHaveAttribute('data-harness', 'ready');
    const origin = new URL(page.url()).origin;
    page.on('request', (r) => {
      const url = r.url();
      if (!url.startsWith(origin) && !url.startsWith('data:') && !url.startsWith('blob:')) external.push(url);
    });

    const base = corpusOf(scenario.pack).bytesOf('files', scenario.base);
    await page.evaluate(([n, b]) => window.rigpackHarness.queueFile(n as string, b as number[]), [scenario.base, Array.from(base)]);
    await toolbar(page).getByRole('button', { name: 'Open', exact: true }).click();
    await page.getByRole('navigation', { name: 'Sections' }).getByRole('button', { name: scenario.list, exact: true }).click();

    // the SVAR grid: roles, names, the total count and the sort state
    const grid = page.getByRole('grid');
    await expect(grid).toBeVisible();
    await expect(grid).toHaveAttribute('aria-rowcount', /\d+/);
    expect(await page.locator('[class*="wx-"]').count()).toBeGreaterThan(0);
    const total = await count(page).innerText();
    const header = page.getByRole('columnheader').first();
    await header.click();
    await expect(header).toHaveAttribute('aria-sort', 'ascending');
    await header.click();
    await expect(header).toHaveAttribute('aria-sort', 'descending');
    await header.click();
    await expect(header).toHaveAttribute('aria-sort', 'none');
    await expect(toolbar(page).getByRole('button', { name: 'Undo', exact: true })).toBeDisabled();

    // a filter narrows the view and does not edit
    await page.getByLabel('Filter text').fill('zzzz-no-match');
    await expect(page.getByText('No matching entries.')).toBeVisible();
    await page.getByRole('button', { name: 'Clear search, filter and sort' }).click();
    await expect(count(page)).toHaveText(total);

    // duplicate the entry of slot 1: the copy is selected, edit its name, delete it with a confirmation
    await scenario.select(page);
    await commands(page).getByRole('button', { name: 'Duplicate', exact: true }).click();
    const name = inspector(page).getByLabel('name', { exact: true });
    await name.fill(scenario.newName);
    await name.press('Enter');
    await expect(page.getByRole('gridcell', { name: scenario.newName, exact: true })).toBeVisible();
    await commands(page).getByRole('button', { name: 'Delete', exact: true }).click();
    const dialog = page.getByRole('dialog');
    await expect(dialog).toBeVisible();
    await expect(dialog.getByRole('button', { name: 'Cancel' })).toBeFocused();
    await page.keyboard.press('Tab');
    await page.keyboard.press('Tab');
    expect(await dialog.evaluate((el) => el.contains(document.activeElement))).toBe(true);
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await expect(dialog).toHaveCount(0);
    await expect(page.getByRole('gridcell', { name: scenario.newName, exact: true })).toBeVisible();
    await commands(page).getByRole('button', { name: 'Delete', exact: true }).click();
    await page.getByRole('dialog').getByRole('button', { name: 'Delete', exact: true }).click();
    await expect(page.getByRole('gridcell', { name: scenario.newName, exact: true })).toHaveCount(0);
    expect(await page.evaluate(() => document.activeElement === document.body)).toBe(false);

    // one undo restores the deleted entry, one redo deletes it again
    await toolbar(page).getByRole('button', { name: 'Undo', exact: true }).click();
    await expect(page.getByRole('gridcell', { name: scenario.newName, exact: true })).toBeVisible();
    await toolbar(page).getByRole('button', { name: 'Redo', exact: true }).click();
    await expect(page.getByRole('gridcell', { name: scenario.newName, exact: true })).toHaveCount(0);

    // save: the file equals the file the core builds from the same edits
    await toolbar(page).getByRole('button', { name: 'Save edited file', exact: true }).click();
    await expect.poll(async () => (await page.evaluate(() => window.rigpackHarness.saves())).length).toBe(1);
    const [saved] = await page.evaluate((): RecordedSave[] => window.rigpackHarness.saves());
    const expected = await page.evaluate(
      ([b, list, name]) =>
        window.rigpackHarness.buildOps(b as number[], list as string, [
          { fn: 'duplicate', slot: 1 },
          { fn: 'set', slot: 'last', values: { name } },
          { fn: 'delete', slots: ['last'] },
        ]),
      [Array.from(base), scenario.list, scenario.newName],
    );
    expect(Buffer.from(saved?.bytes ?? []).equals(Buffer.from(expected))).toBe(true);
    expect(await page.evaluate(() => window.rigpackHarness.transportCount())).toBe(0);
    expect(external).toEqual([]);
    expect(problems).toEqual([]);
  });
}
