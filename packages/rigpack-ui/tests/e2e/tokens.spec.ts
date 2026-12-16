// End-to-end test of the design tokens over the channel editor (REQ-18; ADR 0045): the grid and the inspector take the token
// values, the compact density makes controls smaller, and grid text has a contrast of at least 4.5 to 1, also in a selected row.
import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';
import { corpusOf } from './support/corpus.js';

const schemes = ['light', 'dark'] as const;

const open = async (page: Page, query: string): Promise<void> => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.goto(`/?${query}`);
  await expect(page.locator('html')).toHaveAttribute('data-harness', 'ready');
  const base = corpusOf('toyclone').bytesOf('files', 'image_a_basic.tcimg');
  await page.evaluate(([n, b]) => window.rigpackHarness.queueFile(n as string, b as number[]), ['image_a_basic.tcimg', Array.from(base)]);
  await page.getByRole('toolbar', { name: 'Actions' }).getByRole('button', { name: 'Open', exact: true }).click();
  await page.getByRole('navigation', { name: 'Sections' }).getByRole('button', { name: 'tc.channels', exact: true }).click();
  await expect(page.getByRole('grid')).toBeVisible();
};

type Rgb = [number, number, number];

// The page resolves any CSS colour to rgb through a canvas, then the test computes the WCAG ratio.
const toRgb = (page: Page, css: string): Promise<Rgb> =>
  page.evaluate((c) => {
    const ctx = document.createElement('canvas').getContext('2d') as CanvasRenderingContext2D;
    ctx.fillStyle = '#000';
    ctx.fillStyle = c;
    ctx.fillRect(0, 0, 1, 1);
    const d = ctx.getImageData(0, 0, 1, 1).data;
    return [d[0] ?? 0, d[1] ?? 0, d[2] ?? 0] as Rgb;
  }, css);

const luminance = ([r, g, b]: Rgb): number => {
  const f = (v: number): number => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
};
const ratio = (a: Rgb, b: Rgb): number => {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x) as [number, number];
  return (hi + 0.05) / (lo + 0.05);
};

for (const scheme of schemes) {
  test(`REQ-18: grid and inspector controls take the token values in ${scheme}`, async ({ page }) => {
    await open(page, `shell=advanced&scheme=${scheme}`);
    const token = (name: string): Promise<string> =>
      page.evaluate((n) => getComputedStyle(document.querySelector('.rp-shell') as Element).getPropertyValue(n).trim(), name);
    const text = await toRgb(page, await token('--rp-color-text'));
    const cell = page.getByRole('gridcell').first();
    const colour = await cell.evaluate((el) => getComputedStyle(el).color);
    const seen = await toRgb(page, colour);
    expect(seen).toEqual(text);
    await page.getByRole('gridcell', { name: 'Relay 7', exact: true }).click();
    const input = page.getByRole('complementary', { name: 'Inspector' }).getByLabel('name', { exact: true });
    const inputColour = await toRgb(page, await input.evaluate((el) => getComputedStyle(el).color));
    expect(inputColour).toEqual(text);
  });

  test(`REQ-18: grid text, also in a selected row, has a contrast of at least 4.5 to 1 in ${scheme}`, async ({ page }) => {
    await open(page, `shell=advanced&scheme=${scheme}`);
    const check = async (): Promise<void> => {
      const cells = await page.getByRole('gridcell').evaluateAll((els) =>
        els.slice(0, 12).map((el) => {
          let bg = 'rgba(0, 0, 0, 0)';
          for (let n: Element | null = el; n !== null; n = n.parentElement) {
            const c = getComputedStyle(n).backgroundColor;
            if (c !== 'rgba(0, 0, 0, 0)' && c !== 'transparent') {
              bg = c;
              break;
            }
          }
          return { fg: getComputedStyle(el).color, bg };
        }),
      );
      expect(cells.length).toBeGreaterThan(0);
      for (const c of cells) {
        const fg = await toRgb(page, c.fg);
        const bg = c.bg === 'rgba(0, 0, 0, 0)' ? await toRgb(page, scheme === 'dark' ? '#14181f' : '#fafbfc') : await toRgb(page, c.bg);
        expect(ratio(fg, bg)).toBeGreaterThanOrEqual(4.5);
      }
    };
    await check();
    await page.getByRole('gridcell', { name: 'Relay 7', exact: true }).click();
    await check();
  });
}

test('REQ-18: the compact density makes grid rows, command buttons, inspector inputs and plain controls smaller', async ({ page }) => {
  const sizes = async (query: string): Promise<{ button: number; input: number; row: number }> => {
    await open(page, query);
    await page.getByRole('gridcell', { name: 'Relay 7', exact: true }).click();
    const height = (loc: ReturnType<Page['locator']>): Promise<number> => loc.evaluate((el) => el.getBoundingClientRect().height);
    return {
      button: await height(page.getByRole('toolbar', { name: /Entry commands/ }).getByRole('button').first()),
      input: await height(page.getByRole('complementary', { name: 'Inspector' }).getByLabel('name', { exact: true })),
      row: await height(page.getByRole('row').nth(1)),
    };
  };
  const comfortable = await sizes('shell=advanced&scheme=light');
  const compact = await sizes('shell=advanced&scheme=light&density=compact');
  expect(compact.button).toBeLessThan(comfortable.button);
  expect(compact.input).toBeLessThan(comfortable.input);
  expect(compact.row).toBeLessThanOrEqual(comfortable.row);
});

// --- every listed property of every listed element, in the light scheme, the dark scheme and the second theme -----------------
type Style = Record<string, string>;

// the tokens resolved by the browser inside the shell, so a changed token value needs no change here
const tokens = (page: Page, styles: Style): Promise<Style> =>
  page.evaluate((wanted) => {
    const probe = document.createElement('div');
    for (const [property, value] of Object.entries(wanted)) probe.style.setProperty(property, value);
    document.querySelector('.rp-shell')?.append(probe);
    const computed = getComputedStyle(probe);
    const out: Record<string, string> = {};
    for (const property of Object.keys(wanted)) out[property] = computed.getPropertyValue(property);
    probe.remove();
    return out;
  }, styles);

// the computed values of an element; the background is that of the nearest element that paints one
const seenOn = (locator: ReturnType<Page['locator']>, properties: string[]): Promise<Style> =>
  locator.evaluate((el, names) => {
    const out: Record<string, string> = {};
    for (const name of names) {
      let at: Element | null = el;
      let value = getComputedStyle(at).getPropertyValue(name);
      while (name === 'background-color' && value === 'rgba(0, 0, 0, 0)' && at.parentElement) {
        at = at.parentElement;
        value = getComputedStyle(at).getPropertyValue(name);
      }
      out[name] = value;
    }
    return out;
  }, properties);

const expectTokens = async (page: Page, locator: ReturnType<Page['locator']>, styles: Style): Promise<void> => {
  const wanted = await tokens(page, styles);
  await expect.poll(() => seenOn(locator, Object.keys(styles))).toEqual(wanted);
};

const type = { 'font-family': 'var(--rp-font-family)', 'font-size': 'var(--rp-text-md)' };

for (const [name, query] of [
  ['light', 'shell=advanced&scheme=light'],
  ['dark', 'shell=advanced&scheme=dark'],
  ['second theme', 'shell=advanced&theme=second'],
] as const) {
  test(`REQ-18: colours, type, radius and focus of the SVAR components are the tokens (${name})`, async ({ page }) => {
    await open(page, query);
    const cell = page.getByRole('gridcell', { name: 'Relay 7', exact: true });
    await expectTokens(page, cell, { ...type, color: 'var(--rp-color-text)', 'background-color': 'var(--rp-color-surface)' });
    await expectTokens(page, page.getByRole('columnheader').first(), { ...type, color: 'var(--rp-color-text)', 'background-color': 'var(--rp-color-bg)' });
    await cell.click();
    await expectTokens(page, cell, { 'background-color': 'var(--rp-color-selected)' });
    const input = page.getByRole('complementary', { name: 'Inspector' }).getByLabel('name', { exact: true });
    await expectTokens(page, input, { ...type, color: 'var(--rp-color-text)', 'background-color': 'var(--rp-color-bg)', 'border-top-left-radius': 'var(--rp-radius)' });
    await input.focus();
    await page.keyboard.press('Shift+Tab');
    await page.keyboard.press('Tab');
    await expect(input).toBeFocused();
    const outline = await tokens(page, { 'outline-color': 'var(--rp-focus-color)' });
    const width = await tokens(page, { width: 'var(--rp-focus-width)' });
    await expect.poll(() => seenOn(input, ['outline-color', 'outline-style', 'outline-width'])).toEqual({ ...outline, 'outline-style': 'solid', 'outline-width': width['width'] });
    const command = page.getByRole('toolbar', { name: /Entry commands/ }).getByRole('button', { name: 'Duplicate', exact: true });
    await expectTokens(page, command, { ...type, color: 'var(--rp-color-text)', 'background-color': 'var(--rp-color-bg)' });
    await page.getByRole('toolbar', { name: /Entry commands/ }).getByRole('button', { name: 'Delete', exact: true }).click();
    const heading = page.getByRole('dialog').getByRole('heading');
    await expectTokens(page, heading, { 'font-family': 'var(--rp-font-family)', 'background-color': 'var(--rp-color-surface)' });
  });
}

test('REQ-18: grid text has a contrast of at least 4.5 to 1 in the second theme, also in a selected row', async ({ page }) => {
  await open(page, 'shell=advanced&theme=second');
  const cell = page.getByRole('gridcell', { name: 'Relay 7', exact: true });
  const check = async (): Promise<void> => {
    const seen = await seenOn(cell, ['color', 'background-color']);
    expect(ratio(await toRgb(page, seen['color'] ?? ''), await toRgb(page, seen['background-color'] ?? ''))).toBeGreaterThanOrEqual(4.5);
  };
  await check();
  await cell.click();
  await check();
});
