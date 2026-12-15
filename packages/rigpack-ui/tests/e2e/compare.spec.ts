// End-to-end test of the comparison page of the harness (SPEC R15, ADR 0043 step 4): the synthetic channel grid of a toyclone
// fixture on the kit's own widgets, on bits-ui and on melt. For each candidate it checks keyboard use of the enum column, a
// visible focus and the accessible names, and that the second theme reaches it; it records whether the second theme needed
// anything beyond --rp- tokens (as a test annotation). The test works only through the page.
import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';
import { bytesOf } from './support/corpus.js';

const BASE = 'image_a_basic.tcimg';
const candidates = [
  { title: 'Own widgets', native: true },
  { title: 'bits-ui', native: false },
  { title: 'melt', native: false },
];

async function load(page: Page, query = ''): Promise<void> {
  await page.goto(`/compare.html${query}`);
  await page.waitForFunction(() => typeof window.rigpackCompare?.load === 'function');
  await page.evaluate(([n, b]) => window.rigpackCompare.load(n as string, b as number[]), [BASE, Array.from(bytesOf('files', BASE))]);
  await expect(page.locator('html')).toHaveAttribute('data-compare', 'ready');
}

test('the page shows three labelled sections with the same rows of the loaded fixture', async ({ page }) => {
  await load(page);
  const counts: number[] = [];
  for (const { title } of candidates) {
    const section = page.getByRole('region', { name: title });
    await expect(section).toBeVisible();
    counts.push(await section.getByRole('row').count());
    await expect(section.getByRole('cell', { name: 'Home', exact: true })).toBeVisible();
  }
  expect(counts[0]).toBeGreaterThan(1);
  expect(new Set(counts).size).toBe(1);
});

for (const { title, native } of candidates) {
  test(`${title}: the enum cell changes by keyboard only, has a name and a visible focus`, async ({ page }) => {
    await load(page);
    const section = page.getByRole('region', { name: title });
    const choices = JSON.parse((await section.getAttribute('data-choices')) ?? '[]') as string[];
    expect(choices.length).toBeGreaterThan(1);
    const control = section.locator('[data-control="enum-0"]');
    await expect(control).toHaveAccessibleName(/ of \S/);
    await expect(section.getByRole('button', { name: /^Reset / }).first()).toBeVisible();

    // Tab to the control; the browser draws the focus indicator from the --rp- focus tokens
    for (let i = 0; i < 40 && !(await control.evaluate((el) => el === document.activeElement)); i++) await page.keyboard.press('Tab');
    expect(await control.evaluate((el) => el === document.activeElement)).toBe(true);
    const focus = await control.evaluate((el) => {
      const s = getComputedStyle(el);
      return s.outlineStyle !== 'none' && s.outlineWidth !== '0px';
    });
    expect(focus).toBe(true);

    const current = native ? await control.inputValue() : ((await control.innerText()).trim());
    const target = choices.find((c) => c !== current) as string;
    if (native) {
      // type-ahead on a closed native select, then leave the control to commit the choice
      await page.keyboard.type(target);
      await page.keyboard.press('Tab');
      await expect(control).toHaveValue(target);
    } else {
      await page.keyboard.press('Enter');
      const highlighted = page.locator('[role="option"][data-highlighted]');
      // start at the first option: not every candidate wraps the arrow keys from the last option to the first
      await expect(highlighted).toHaveCount(1);
      await page.keyboard.press('Home');
      for (let i = 0; i <= choices.length; i++) {
        if (((await highlighted.first().innerText().catch(() => '')) || '').trim() === target) break;
        await page.keyboard.press('ArrowDown');
      }
      await page.keyboard.press('Enter');
      await expect(control).toContainText(target);
    }
  });
}

test('the second theme reaches every candidate, and the run records whether tokens were enough', async ({ page }, testInfo) => {
  const look = async (query: string) => {
    await load(page, query);
    const out: Record<string, string> = {};
    for (const { title } of candidates) {
      const control = page.getByRole('region', { name: title }).locator('[data-control="enum-0"]');
      out[title] = await control.evaluate((el) => `${getComputedStyle(el).backgroundColor}|${getComputedStyle(el).color}|${getComputedStyle(el).fontFamily}`);
    }
    return out;
  };
  const plain = await look('');
  const second = await look('?theme=second');
  for (const { title } of candidates) {
    expect(second[title], title).not.toBe(plain[title]);
    // the second theme file holds --rp- declarations only (checked by the shape test), so a changed control needed nothing more
    testInfo.annotations.push({ type: 'second-theme', description: `${title}: changed through --rp- tokens only` });
  }
});
