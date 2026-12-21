// End-to-end tests of the membership, order and reference editors in Chromium (SPEC R15, R21), both synthetic packs, by
// keyboard. The test works only through the UI.
import { expect, test } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';
import { corpusOf } from './support/corpus.js';
import type { Pack } from './support/corpus.js';

async function open(page: Page, pack: Pack, file: string, query = 'shell=advanced'): Promise<void> {
  await page.goto(`/?${query}`);
  await expect(page.locator('html')).toHaveAttribute('data-harness', 'ready');
  const bytes = Array.from(corpusOf(pack).bytesOf('files', file));
  await page.evaluate(([name, data]) => window.rigpackHarness.queueFile(name as string, data as number[]), [file, bytes]);
  await page.getByRole('button', { name: 'Open', exact: true }).first().click();
}

const section = (page: Page, name: string) => page.getByRole('navigation', { name: 'Sections' }).getByRole('button', { name, exact: true });
const firstCell = (page: Page, row: number) => page.getByRole('row').nth(row + 1).getByRole('gridcell').first();

/** Put the focus on a control and press a key, as a keyboard user does after Tab. */
async function press(page: Page, name: string | RegExp, key = 'Enter'): Promise<void> {
  const button = page.getByRole('button', { name });
  await button.focus();
  await page.keyboard.press(key);
}

/** Choose an option of a closed select by typing the start of its text, as a keyboard user does. */
async function choose(page: Page, name: string, value: string): Promise<void> {
  const select = page.getByRole('combobox', { name, exact: true });
  const text = await select.locator(`option[value="${value}"]`).innerText();
  await select.focus();
  await page.keyboard.type(text);
  await expect(select).toHaveValue(value);
}

/** Select an entry of the grid by keyboard. */
async function openEntry(page: Page, row: number): Promise<void> {
  // Tab from where the focus is to the grid, then the row keys
  const grid = page.getByRole('grid');
  for (let i = 0; i < 100 && !(await grid.evaluate((el) => el.contains(document.activeElement))); i += 1) await page.keyboard.press('Tab');
  await page.keyboard.press('Home');
  for (let i = 0; i < row; i += 1) await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('row').nth(row + 1)).toHaveAttribute('aria-selected', 'true');
}

/**
 * Tab from the top of the page until the focus leaves the last control of `scope`. Every stop must show the focus outline of
 * the tokens; the stops inside `scope` are returned by their accessible description, to check that each control is reached.
 */
async function tabThrough(page: Page, scope: Locator): Promise<number> {
  const controls = await scope.locator('button:not(:disabled), select:not(:disabled), input:not(:disabled)').count();
  await scope.locator('button:not(:disabled), select:not(:disabled), input:not(:disabled)').first().focus();
  await page.keyboard.press('Shift+Tab');
  let inside = 0;
  for (let i = 0; i < controls * 2 + 2 && inside < controls; i += 1) {
    await page.keyboard.press('Tab');
    const stop = await page.locator(':focus').evaluate((el) => {
      const probe = document.createElement('div');
      probe.style.outlineColor = 'var(--rp-focus-color)';
      probe.style.outlineStyle = 'solid';
      probe.style.outlineWidth = 'var(--rp-focus-width)';
      (el.closest('.rp-shell') ?? document.body).append(probe);
      const pick = (e: Element): string => {
        const c = getComputedStyle(e);
        return `${c.outlineStyle} ${c.outlineWidth} ${c.outlineColor}`;
      };
      const out = { name: el.getAttribute('aria-label') ?? el.tagName, seen: pick(el), wanted: pick(probe) };
      probe.remove();
      return out;
    });
    expect(`${stop.name}: ${stop.seen}`).toBe(`${stop.name}: ${stop.wanted}`);
    if (await scope.evaluate((root) => root.contains(document.activeElement))) inside += 1;
  }
  return inside === controls ? inside : -1;
}

/** The controls of `scope` that are cut off or overlap another one; the text of a button must fit into it. */
const badlyPlaced = (scope: Locator): Promise<string[]> =>
  scope.evaluate((root) => {
    const controls = [...root.querySelectorAll<HTMLElement>('button, select, input')];
    const label = (el: HTMLElement): string => el.getAttribute('aria-label') ?? el.tagName;
    const out: string[] = [];
    for (const [i, el] of controls.entries()) {
      el.scrollIntoView({ block: 'center', inline: 'nearest' });
      const a = el.getBoundingClientRect();
      if (el.tagName === 'BUTTON' && (el.scrollWidth > el.clientWidth + 1 || el.scrollHeight > el.clientHeight + 1)) out.push(`${label(el)}: text cut off`);
      for (let n = el.parentElement; n !== null && n !== document.documentElement; n = n.parentElement) {
        const b = n.getBoundingClientRect();
        if (getComputedStyle(n).overflowX !== 'visible' && (a.left < b.left - 1 || a.right > b.right + 1)) out.push(`${label(el)}: clipped by ${n.tagName}.${n.className}`);
      }
      if (a.left < -1 || a.right > document.documentElement.scrollWidth + 1) out.push(`${label(el)}: outside the page`);
      for (const other of controls.slice(i + 1)) {
        const c = el.getBoundingClientRect();
        const b = other.getBoundingClientRect();
        if (Math.min(c.right, b.right) - Math.max(c.left, b.left) > 1 && Math.min(c.bottom, b.bottom) - Math.max(c.top, b.top) > 1) out.push(`${label(el)} overlaps ${label(other)}`);
      }
    }
    return out;
  });

async function save(page: Page): Promise<number> {
  await page.getByRole('button', { name: 'Save edited file', exact: true }).click();
  await expect.poll(() => page.evaluate(() => window.rigpackHarness.saves().length)).toBe(1);
  return page.evaluate(() => window.rigpackHarness.saves()[0]?.bytes?.length ?? 0);
}

/** The Delete command of the entry toolbar (the dialog has a button of the same name). */
async function askDelete(page: Page): Promise<void> {
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await page.getByRole('toolbar', { name: /^Entry commands/ }).getByRole('button', { name: 'Delete', exact: true }).focus();
  await page.keyboard.press('Enter');
}

test('toypacket: membership, order, a reference, the delete preview and save, without a mouse', async ({ page }) => {
  await open(page, 'toypacket', 'image_d_teams.tpimg');
  await section(page, 'tp.teams').press('Enter');
  await openEntry(page, 0);

  // remove a member: the focus goes to the next one
  await press(page, /^Remove 1: Ma1, place 2, from members$/);
  await expect(page.getByRole('button', { name: /^Remove 3: Ma3, place 2, from members$/ })).toBeFocused();

  // add one by keyboard
  await choose(page, 'Add to members', '2');
  await press(page, 'Add to members');
  await expect(page.getByRole('button', { name: /^Remove 2: Ma2, place 2, from members$/ })).toBeVisible();

  // pick a reference
  await choose(page, 'lead', '3');

  // the delete preview
  await section(page, 'tp.marks').press('Enter');
  await openEntry(page, 0);
  await askDelete(page);
  await expect(page.getByRole('dialog')).toContainText('removed from the collection');
  await page.getByRole('dialog').getByRole('button', { name: 'Cancel' }).press('Enter');

  // a refused delete leads to the field
  await openEntry(page, 3);
  await askDelete(page);
  await press(page, /^Edit tp\.teams position 0, field lead$/);
  await expect(page.getByRole('combobox', { name: 'lead', exact: true })).toBeFocused();
  expect(await save(page)).toBeGreaterThan(0);
});

test('toypacket: the delete of the home list shows the companion that its cleared reference changes, before it is confirmed', async ({ page }) => {
  await open(page, 'toypacket', 'image_d_lists.tpimg');
  await section(page, 'tp.lists').press('Enter');
  // the lists are sorted by name: the second one (Beta) has the id 2, which the index names as its home list
  await openEntry(page, 1);
  await askDelete(page);
  const dialog = page.getByRole('dialog');
  await expect(dialog).toContainText('A cleared reference also changes these fields of its record');
  await expect(dialog).toContainText('home: 3 → 255');
  await expect(dialog).toContainText('home_list is cleared');
  await dialog.getByRole('button', { name: 'Cancel' }).press('Enter');
  await expect(dialog).toHaveCount(0);
});

test('toypacket: a member moves by keyboard, keeps the focus and is announced', async ({ page }) => {
  await open(page, 'toypacket', 'image_d_lists.tpimg');
  await section(page, 'tp.lists').click();
  await firstCell(page, 0).click();
  await press(page, /^Move down .*, place 1 in members$/);
  await expect(page.getByRole('button', { name: /^Move (down|up) .*, place 2 in members$/ }).and(page.locator(':focus'))).toHaveCount(1);
  await expect(page.getByRole('status').filter({ hasText: /moved to place 2 of/ })).toBeVisible();
});

test('toyclone: the scan list, its order, a delete preview and save, at 200 percent text in the second theme', async ({ page }) => {
  await open(page, 'toyclone', 'image_a_basic.tcimg', 'shell=advanced&theme=second');
  await page.addStyleTag({ content: ':root { font-size: 200% !important; }' });
  await section(page, 'Settings').click();
  await press(page, /^Move down .*, place 1 in scan_list$/i);
  const setting = page.getByRole('group', { name: 'scan_list' });
  expect(await badlyPlaced(setting)).toEqual([]);
  expect(await tabThrough(page, setting)).toBeGreaterThan(0);
  // remove a member, then see what the delete of a channel does to the list
  await press(page, /^Remove .*, place 1, from scan_list$/i);
  await section(page, 'tc.channels').click();
  await firstCell(page, 1).click();
  await askDelete(page);
  await expect(page.getByRole('dialog')).toContainText(/scan_list|keeps? (its|their) target|No other value changes/);
  await page.getByRole('dialog').getByRole('button', { name: 'Cancel' }).click();
  expect(await save(page)).toBeGreaterThan(0);
});

test('toypacket: every Tab stop of the editors shows the focus outline and no control is cut off or overlaps, at 200 percent text in the second theme', async ({ page }) => {
  await open(page, 'toypacket', 'image_d_teams.tpimg', 'shell=advanced&theme=second');
  await page.addStyleTag({ content: ':root { font-size: 200% !important; }' });
  await section(page, 'tp.teams').press('Enter');
  await openEntry(page, 0);
  const inspector = page.getByRole('complementary', { name: 'Inspector' });
  expect(await badlyPlaced(inspector)).toEqual([]);
  expect(await tabThrough(page, inspector)).toBeGreaterThan(0);
  // the controls of an editor name the field, those of a member also name the member
  const members = inspector.getByRole('group', { name: 'members' });
  for (const control of await members.locator('button, select, input').all()) await expect(control).toHaveAccessibleName(/members/);
  for (const control of await members.getByRole('listitem').getByRole('button').all()) await expect(control).toHaveAccessibleName(/Ma\d/);
});

test('toypacket: a channel with an empty name shows its marked substitute and its address in the picker, the grid cell and the member list', async ({ page }) => {
  await open(page, 'toypacket', 'image_d_lists.tpimg');
  // the first list by name names the channel at address 2 as its priority (stored 3) and as a member
  await section(page, 'tp.channels').click();
  await firstCell(page, 2).click();
  const name = page.getByRole('complementary', { name: 'Inspector' }).getByLabel('name', { exact: true });
  await name.fill('');
  await name.press('Enter');

  await section(page, 'tp.lists').click();
  await firstCell(page, 0).click();
  const substitute = '433.500 MHz (substitute)';
  // the picker: the select shows the stored target with its address (2; the stored number 3 has the base 1), and the hint repeats it
  const priority = page.getByRole('combobox', { name: 'priority', exact: true });
  await expect(priority.locator('option:checked')).toContainText(`2: ${substitute}`);
  await expect(page.getByText(`Current: 2: ${substitute}`)).toBeVisible();
  // the member list, and the accessible name of its controls
  await expect(page.getByRole('button', { name: `Remove 2: ${substitute}, place 2, from members` })).toBeVisible();
  // the grid cell takes the stored number in place of the address
  await expect(page.getByRole('gridcell', { name: new RegExp(`3: ${substitute.replace(/[().]/g, '\\$&')}`) }).first()).toBeVisible();
});
