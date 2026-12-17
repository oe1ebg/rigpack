// End-to-end test of the channel editor by keyboard in Chromium (SPEC R15, R16; ADR 0045), for both synthetic packs: the row
// keys of the grid with their ARIA states on a list with more entries than the grid renders, and a bulk set, a duplicate and a
// move that use the keyboard only once the file is open.
import { expect, test } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';
import { corpusOf } from './support/corpus.js';
import type { RecordedSave } from './harness/main.js';

const scenarios = [
  { pack: 'toyclone', list: 'tc.channels', base: 'image_a_basic.tcimg', longBase: 'image_a_basic.tcimg', newName: 'Both', slot: 1, moveTo: 12 },
  { pack: 'toypacket', list: 'tp.channels', base: 'image_d_lists.tpimg', longBase: 'image_c_narrow.tpimg', newName: 'Bo', slot: 1, moveTo: 2 },
] as const;
type Scenario = (typeof scenarios)[number];

const commands = (page: Page) => page.getByRole('toolbar', { name: /Entry commands/ });
const inspector = (page: Page) => page.getByRole('complementary', { name: 'Inspector' });
const grid = (page: Page) => page.getByRole('grid');

async function open(page: Page, scenario: Scenario, height: number): Promise<Uint8Array> {
  await page.setViewportSize({ width: 1280, height });
  await page.goto('/?shell=advanced&scheme=light');
  await expect(page.locator('html')).toHaveAttribute('data-harness', 'ready');
  const base = corpusOf(scenario.pack).bytesOf('files', scenario.base);
  await page.evaluate(([n, b]) => window.rigpackHarness.queueFile(n as string, b as number[]), [scenario.base, Array.from(base)]);
  await page.getByRole('toolbar', { name: 'Actions' }).getByRole('button', { name: 'Open', exact: true }).click();
  await page.getByRole('navigation', { name: 'Sections' }).getByRole('button', { name: scenario.list, exact: true }).click();
  await expect(grid(page)).toBeVisible();
  return base;
}

const totalOf = async (page: Page): Promise<number> => Number(/of (\d+) entr/.exec(await page.getByRole('status').filter({ hasText: / of \d+ entr/ }).innerText())?.[1] ?? -1);

// the aria-rowindex of every rendered row that says it is selected
const selected = (page: Page): Promise<number[]> =>
  grid(page)
    .locator('[role="row"][aria-selected="true"]')
    .evaluateAll((rows) => rows.map((r) => Number(r.getAttribute('aria-rowindex'))).sort((a, b) => a - b));
// every rendered data row says whether it is selected
const unmarked = (page: Page): Promise<number> =>
  grid(page)
    .locator('[role="row"][data-id]')
    .evaluateAll((rows) => rows.filter((r) => !['true', 'false'].includes(r.getAttribute('aria-selected') ?? '')).length);
const holdsFocus = (page: Page): Promise<boolean> => grid(page).evaluate((el) => el.contains(document.activeElement));

async function press(page: Page, key: string, expected: number[]): Promise<void> {
  await page.keyboard.press(key);
  await expect.poll(() => selected(page)).toEqual(expected);
  await expect.poll(() => holdsFocus(page)).toBe(true);
  expect(await unmarked(page)).toBe(0);
}

for (const scenario of scenarios) {
  test(`REQ-11: ${scenario.pack}: the row keys, aria-selected, the row count and the row index on a long list`, async ({ page }) => {
    await open(page, { ...scenario, base: scenario.longBase } as Scenario, 420);
    const first = await totalOf(page);
    await grid(page).locator('[role="row"][data-id] [role="gridcell"]').first().click();
    const duplicate = commands(page).getByRole('button', { name: 'Duplicate', exact: true });
    for (let i = 1; i <= 20; i += 1) {
      await duplicate.click();
      await expect.poll(() => totalOf(page)).toBe(first + i);
    }
    const total = first + 20;
    await expect(grid(page)).toHaveAttribute('aria-rowcount', String(total + 1));
    await expect(grid(page).getByRole('row').first()).toHaveAttribute('aria-rowindex', '1');
    // fewer rows are rendered than the list has
    expect(await grid(page).locator('[role="row"][data-id]').count()).toBeLessThan(total);

    await grid(page).locator('[role="row"][data-id] [role="gridcell"]').first().click();
    await press(page, 'End', [total + 1]);
    await expect(inspector(page).getByRole('heading', { level: 3 })).toContainText(`entry ${total - 1}`);
    await expect(grid(page)).toHaveAttribute('aria-rowcount', String(total + 1));
    await press(page, 'Home', [2]);
    await expect(inspector(page).getByRole('heading', { level: 3 })).toContainText('entry 0');
    await press(page, 'ArrowDown', [3]);
    await press(page, 'ArrowUp', [2]);
    await press(page, 'Shift+ArrowUp', [2]);
    await press(page, 'Shift+ArrowDown', [2, 3]);
    await press(page, 'Shift+ArrowDown', [2, 3, 4]);
    await press(page, 'Shift+ArrowUp', [2, 3]);
    await press(page, 'Shift+ArrowUp', [2]);

    // the keys follow the order of a sorted view
    const by = page.getByRole('combobox', { name: 'Sort by', exact: true });
    const label = (await grid(page).getByRole('columnheader').first().innerText()).trim();
    await by.selectOption({ label });
    await page.getByRole('combobox', { name: 'Sort direction', exact: true }).selectOption('desc');
    await grid(page).locator('[role="row"][data-id] [role="gridcell"]').first().click();
    await expect.poll(() => selected(page)).toHaveLength(1);
    const [at] = await selected(page);
    await press(page, 'ArrowDown', [(at ?? 0) + 1]);
    await press(page, 'Home', [2]);
    await press(page, 'End', [total + 1]);
    await press(page, 'Shift+ArrowDown', [total + 1]);

    // a filter, an undo and an add or delete keep the count and the marks right
    await page.getByRole('button', { name: 'Clear search, filter and sort' }).click();
    await page.getByLabel('Filter text').fill('zzzz-no-match');
    await expect(page.getByText('No matching entries.')).toBeVisible();
    await page.getByRole('button', { name: 'Clear search, filter and sort' }).click();
    await expect(grid(page)).toHaveAttribute('aria-rowcount', String(total + 1));
    await page.getByRole('toolbar', { name: 'Actions' }).getByRole('button', { name: 'Undo', exact: true }).click();
    await expect(grid(page)).toHaveAttribute('aria-rowcount', String(total));
    await expect.poll(() => selected(page)).toEqual([]);
    expect(await unmarked(page)).toBe(0);
    // the third row: in both packs no reference that refuses a delete names it
    await grid(page).locator('[role="row"][data-id]').nth(2).locator('[role="gridcell"]').first().click();
    await commands(page).getByRole('button', { name: 'Delete', exact: true }).click();
    await page.getByRole('dialog').getByRole('button', { name: 'Delete', exact: true }).click();
    await expect(page.getByRole('dialog')).toHaveCount(0);
    await expect(grid(page)).toHaveAttribute('aria-rowcount', String(total - 1));
  });
}

// --- the keyboard only, once the file is open --------------------------------------------------------------------------------
async function tabTo(page: Page, target: Locator): Promise<void> {
  for (let i = 0; i < 300; i += 1) {
    if (await target.evaluate((el) => el === document.activeElement || el.contains(document.activeElement))) return;
    await page.keyboard.press('Tab');
  }
  throw new Error('Tab does not reach the target');
}

async function saved(page: Page): Promise<Buffer> {
  await tabTo(page, page.getByRole('toolbar', { name: 'Actions' }).getByRole('button', { name: 'Save edited file', exact: true }));
  await page.keyboard.press('Enter');
  await expect.poll(async () => (await page.evaluate(() => window.rigpackHarness.saves())).length).toBe(1);
  const [file] = await page.evaluate((): RecordedSave[] => window.rigpackHarness.saves());
  return Buffer.from(file?.bytes ?? []);
}

type Op = Parameters<Window['rigpackHarness']['buildOps']>[2][number];
const built = async (page: Page, base: Uint8Array, list: string, ops: Op[]): Promise<Buffer> =>
  Buffer.from(await page.evaluate(([b, l, o]) => window.rigpackHarness.buildOps(b as number[], l as string, o as Op[]), [Array.from(base), list, ops] as const));

for (const scenario of scenarios) {
  test(`REQ-13: ${scenario.pack}: by keyboard, select two entries and set their name`, async ({ page }) => {
    const base = await open(page, scenario, 900);
    await tabTo(page, grid(page));
    await press(page, 'Home', [2]);
    await press(page, 'Shift+ArrowDown', [2, 3]);
    const name = inspector(page).getByLabel('name', { exact: true });
    await tabTo(page, name);
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type(scenario.newName);
    await page.keyboard.press('Enter');
    await expect(page.getByRole('gridcell', { name: scenario.newName, exact: true })).toHaveCount(2);
    await expect(name).toBeFocused();
    await expect(name).toHaveValue(scenario.newName);
    const expected = await built(page, base, scenario.list, [
      { fn: 'set', slot: 0, values: { name: scenario.newName } },
      { fn: 'set', slot: 1, values: { name: scenario.newName } },
    ]);
    expect((await saved(page)).equals(expected)).toBe(true);
  });

  test(`REQ-13: ${scenario.pack}: by keyboard, duplicate an entry`, async ({ page }) => {
    const base = await open(page, scenario, 900);
    const before = await totalOf(page);
    await tabTo(page, grid(page));
    await press(page, 'Home', [2]);
    await press(page, 'ArrowDown', [3]);
    await tabTo(page, commands(page).getByRole('button', { name: 'Duplicate', exact: true }));
    await page.keyboard.press('Enter');
    await expect.poll(() => totalOf(page)).toBe(before + 1);
    const expected = await built(page, base, scenario.list, [{ fn: 'duplicate', slot: scenario.slot }]);
    expect((await saved(page)).equals(expected)).toBe(true);
  });

  test(`REQ-13: ${scenario.pack}: by keyboard, move an entry to a given place`, async ({ page }) => {
    const base = await open(page, scenario, 900);
    await tabTo(page, grid(page));
    await press(page, 'Home', [2]);
    await tabTo(page, commands(page).getByLabel('Place (optional)'));
    await page.keyboard.type(String(scenario.moveTo));
    await tabTo(page, commands(page).getByRole('button', { name: 'Move to place', exact: true }));
    await page.keyboard.press('Enter');
    await expect(page.getByRole('toolbar', { name: 'Actions' }).getByRole('button', { name: 'Undo', exact: true })).toBeEnabled();
    const expected = await built(page, base, scenario.list, [{ fn: 'move', slot: 0, to: scenario.moveTo }]);
    expect((await saved(page)).equals(expected)).toBe(true);
  });
}

for (const scenario of scenarios) {
  test(`REQ-8: ${scenario.pack}: Escape closes the delete confirmation and changes nothing`, async ({ page }) => {
    await open(page, scenario, 900);
    const before = await totalOf(page);
    // the last entry: nothing refers to it, so the core allows the delete
    await grid(page).locator('[role="row"][data-id]').last().getByRole('gridcell').first().click();
    await commands(page).getByRole('button', { name: 'Delete', exact: true }).click();
    await expect(page.getByRole('dialog').getByRole('button', { name: 'Cancel' })).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(page.getByRole('dialog')).toHaveCount(0);
    expect(await totalOf(page)).toBe(before);
    await expect(page.getByRole('toolbar', { name: 'Actions' }).getByRole('button', { name: 'Undo', exact: true })).toBeDisabled();
  });
}
