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

// ---- add, reorder, delete, undo, redo, save; and the save of a file with an error finding ---------------------------------
const addScenarios = [
  { pack: 'toyclone', list: 'tc.channels', base: 'image_a_basic.tcimg', form: false, values: {}, moveTo: 12, name: 'Edit 1' },
  {
    pack: 'toypacket',
    list: 'tp.channels',
    base: 'image_d_lists.tpimg',
    form: true,
    values: { dwell_ms: 400, freq_khz: 433125, mode: 'NFM', name: 'New', power: 2 },
    moveTo: 1,
    name: 'Ed1',
  },
] as const;

const totalOf = async (page: Page): Promise<number> => {
  const text = await count(page).innerText();
  return Number(/of (\d+) entr/.exec(text)?.[1] ?? -1);
};

for (const scenario of addScenarios) for (const variant of variants) {
  test(`REQ-13: ${scenario.pack} in ${variant.name}: add, edit, reorder, undo, redo, delete, save; no transport`, async ({ page }) => {
    const external: string[] = [];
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
    const before = await totalOf(page);

    // add: toyclone adds at once, toypacket asks for the values it has no default for
    await commands(page).getByRole('button', { name: 'Add', exact: true }).click();
    if (scenario.form) {
      const form = page.getByRole('dialog');
      await expect(form).toBeVisible();
      await form.getByRole('button', { name: 'Cancel' }).click();
      await expect(form).toHaveCount(0);
      expect(await totalOf(page)).toBe(before);
      await commands(page).getByRole('button', { name: 'Add', exact: true }).click();
      await form.getByLabel(/^Frequency/).fill('433.125');
      await form.getByLabel(/^name/).fill('New');
      await form.getByLabel(/^mode/).selectOption('NFM');
      await form.getByLabel(/^power/).fill('2');
      await form.getByLabel(/^Dwell time/).fill('0.4');
      await form.getByRole('button', { name: 'Add entry' }).click();
      await expect(form).toHaveCount(0);
    }
    await expect(count(page)).toContainText(`${before + 1} of ${before + 1}`);

    // the new entry is selected: edit its name, then move it
    const name = inspector(page).getByLabel('name', { exact: true });
    await name.fill(scenario.name);
    await name.press('Enter');
    await expect(page.getByRole('gridcell', { name: scenario.name, exact: true })).toBeVisible();
    await commands(page).getByLabel('Place (optional)').fill(String(scenario.moveTo));
    await commands(page).getByRole('button', { name: 'Move to place', exact: true }).click();
    await expect(page.getByRole('gridcell', { name: scenario.name, exact: true })).toBeVisible();

    // one undo takes the move back, one redo does it again
    await toolbar(page).getByRole('button', { name: 'Undo', exact: true }).click();
    await toolbar(page).getByRole('button', { name: 'Redo', exact: true }).click();

    // the saved file equals the file the core builds from the same edits
    await toolbar(page).getByRole('button', { name: 'Save edited file', exact: true }).click();
    await expect.poll(async () => (await page.evaluate(() => window.rigpackHarness.saves())).length).toBe(1);
    const [saved] = await page.evaluate((): RecordedSave[] => window.rigpackHarness.saves());
    const expected = await page.evaluate(
      ([b, list, values, to, newName]) =>
        window.rigpackHarness.buildOps(b as number[], list as string, [
          { fn: 'add', values: values as Record<string, unknown> },
          { fn: 'set', slot: 'last', values: { name: newName } },
          { fn: 'move', slot: 'last', to: to as number },
        ]),
      [Array.from(base), scenario.list, scenario.values, scenario.moveTo, scenario.name],
    );
    expect(Buffer.from(saved?.bytes ?? []).equals(Buffer.from(expected))).toBe(true);

    // the undo of a move clears the selection: select the entry again by its name, then delete it with its confirmation
    await expect(commands(page).getByRole('button', { name: 'Delete', exact: true })).toBeDisabled();
    await page.getByRole('gridcell', { name: scenario.name, exact: true }).click();
    await commands(page).getByRole('button', { name: 'Delete', exact: true }).click();
    await page.getByRole('dialog').getByRole('button', { name: 'Delete', exact: true }).click();
    await expect(count(page)).toContainText(`${before} of ${before}`);
    await expect(page.getByRole('gridcell', { name: scenario.name, exact: true })).toHaveCount(0);
    expect(await page.evaluate(() => window.rigpackHarness.transportCount())).toBe(0);
    expect(external).toEqual([]);
  });
}

for (const scenario of [
  { pack: 'toyclone', list: 'tc.channels', file: 'enum_out_of_range.tcimg', find: 'Relay' },
  { pack: 'toypacket', list: 'tp.channels', file: 'enum_out_of_range.tpimg', find: 'Rel' },
] as const) {
  test(`REQ-10: ${scenario.pack}: a file with an error finding is saved by the explicit second step`, async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 900 });
    await page.goto('/?shell=advanced&scheme=light');
    await expect(page.locator('html')).toHaveAttribute('data-harness', 'ready');
    const bytes = corpusOf(scenario.pack).bytesOf('check', scenario.file);
    await page.evaluate(([n, b]) => window.rigpackHarness.queueFile(n as string, b as number[]), [scenario.file, Array.from(bytes)]);
    await toolbar(page).getByRole('button', { name: 'Open', exact: true }).click();
    await page.getByRole('navigation', { name: 'Sections' }).getByRole('button', { name: scenario.list, exact: true }).click();
    await page.getByLabel('Find', { exact: true }).fill(scenario.find);
    await page.getByLabel('Find', { exact: true }).press('Enter');
    const name = inspector(page).getByLabel('name', { exact: true });
    await name.fill('Ed1');
    await name.press('Enter');

    // a file without the error needs no second step; this one does
    await expect(page.getByRole('button', { name: 'Save with errors' })).toHaveCount(0);
    await toolbar(page).getByRole('button', { name: 'Save edited file', exact: true }).click();
    await expect(page.getByRole('button', { name: 'Save with errors' })).toBeVisible();
    expect(await page.evaluate(() => window.rigpackHarness.saves().length)).toBe(0);
    await page.getByRole('button', { name: 'Save with errors' }).click();
    await expect.poll(async () => (await page.evaluate(() => window.rigpackHarness.saves())).length).toBe(1);
    await expect(page.getByRole('button', { name: 'Save with errors' })).toHaveCount(0);
    const [saved] = await page.evaluate((): RecordedSave[] => window.rigpackHarness.saves());
    const expected = await page.evaluate(([b, list, values]) => window.rigpackHarness.buildEdit(b as number[], list as string, 1, values as Record<string, unknown>), [
      Array.from(bytes),
      scenario.list,
      { name: 'Ed1' },
    ]);
    expect(Buffer.from(saved?.bytes ?? []).equals(Buffer.from(expected))).toBe(true);
  });
}

// ---- keyboard sort, one Tab stop and a text size of 200 percent over the editor ------------------------------------------
for (const scenario of scenarios) {
  test(`REQ-11: ${scenario.pack}: the sort controls and the column header show one sort state; the headers are no Tab stops`, async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 900 });
    await page.goto('/?shell=advanced&scheme=light');
    await expect(page.locator('html')).toHaveAttribute('data-harness', 'ready');
    const base = corpusOf(scenario.pack).bytesOf('files', scenario.base);
    await page.evaluate(([n, b]) => window.rigpackHarness.queueFile(n as string, b as number[]), [scenario.base, Array.from(base)]);
    await toolbar(page).getByRole('button', { name: 'Open', exact: true }).click();
    await page.getByRole('navigation', { name: 'Sections' }).getByRole('button', { name: scenario.list, exact: true }).click();

    // no column header is a Tab stop
    const tabbable = await page.getByRole('columnheader').evaluateAll((els) =>
      els.filter((el) => el.tabIndex >= 0 || el.querySelector('[tabindex]:not([tabindex="-1"])') !== null).length,
    );
    expect(tabbable).toBe(0);

    // the select, by keyboard: ascending, descending, back to the stored order
    const header = page.getByRole('columnheader').first();
    const label = (await header.innerText()).trim();
    const by = page.getByRole('combobox', { name: 'Sort by', exact: true });
    const direction = page.getByRole('combobox', { name: 'Sort direction', exact: true });
    await by.focus();
    await by.selectOption({ label });
    await expect(header).toHaveAttribute('aria-sort', 'ascending');
    await direction.focus();
    await direction.selectOption('desc');
    await expect(header).toHaveAttribute('aria-sort', 'descending');
    await by.selectOption('');
    await expect(header).toHaveAttribute('aria-sort', 'none');

    // a click on the header shows in the controls
    await header.click();
    await expect(header).toHaveAttribute('aria-sort', 'ascending');
    await expect(by.locator('option:checked')).toHaveText(label);
    await expect(direction).toHaveValue('asc');
    await header.click();
    await expect(direction).toHaveValue('desc');
    await header.click();
    await expect(header).toHaveAttribute('aria-sort', 'none');
    await expect(by).toHaveValue('');
  });

  test(`REQ-11: ${scenario.pack} at a text size of 200 percent nothing of the editor is cut off`, async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 900 });
    await page.goto('/?shell=advanced&scheme=light');
    await expect(page.locator('html')).toHaveAttribute('data-harness', 'ready');
    const base = corpusOf(scenario.pack).bytesOf('files', scenario.base);
    await page.evaluate(([n, b]) => window.rigpackHarness.queueFile(n as string, b as number[]), [scenario.base, Array.from(base)]);
    await toolbar(page).getByRole('button', { name: 'Open', exact: true }).click();
    await page.getByRole('navigation', { name: 'Sections' }).getByRole('button', { name: scenario.list, exact: true }).click();
    await page.evaluate(() => (document.documentElement.style.fontSize = '200%'));
    await scenario.select(page);
    const cut = async (): Promise<string[]> =>
      page.evaluate(() =>
        [...document.querySelectorAll<HTMLElement>('.rp-shell button, .rp-shell label, .rp-shell select, .rp-shell input:not([type="hidden"])')]
          .filter((el) => el.getBoundingClientRect().width > 0 && el.scrollWidth > el.clientWidth + 1 && el.closest('[role="grid"]') === null)
          .map((el) => `${el.tagName} ${(el.textContent ?? '').trim().slice(0, 40)}`),
      );
    expect(await cut()).toEqual([]);

    // the delete confirmation and, on toypacket, the new-entry form
    await commands(page).getByRole('button', { name: 'Delete', exact: true }).click();
    await expect(page.getByRole('dialog')).toBeVisible();
    expect(await cut()).toEqual([]);
    await page.getByRole('dialog').getByRole('button', { name: 'Cancel' }).click();
    await expect(page.getByRole('dialog')).toHaveCount(0);
    if (scenario.pack === 'toypacket') {
      await commands(page).getByRole('button', { name: 'Add', exact: true }).click();
      await expect(page.getByRole('dialog')).toBeVisible();
      expect(await cut()).toEqual([]);
    }
  });
}
