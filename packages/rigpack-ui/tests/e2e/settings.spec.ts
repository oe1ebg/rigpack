// End-to-end tests of the grouped settings, the Findings section and the setting links of the advanced shell in Chromium (SPEC R15,
// R16; ADR 0043). The test works only through the page.
import { expect, test } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';
import { bytesOf, caseOf, corpusOf, jsonOf } from './support/corpus.js';
import type { RecordedSave } from './harness/main.js';

const sections = (page: Page) => page.getByRole('navigation', { name: 'Sections' });
const toolbar = (page: Page) => page.getByRole('toolbar', { name: 'Actions' });
const inspector = (page: Page) => page.getByRole('complementary', { name: 'Inspector' });

async function openFile(page: Page, name: string, bytes: Uint8Array): Promise<void> {
  await page.goto('/?shell=advanced');
  await expect(page.locator('html')).toHaveAttribute('data-harness', 'ready');
  await page.evaluate(([n, b]) => window.rigpackHarness.queueFile(n as string, b as number[]), [name, Array.from(bytes)]);
  await toolbar(page).getByRole('button', { name: 'Open', exact: true }).click();
  await expect(sections(page).getByRole('button', { name: 'Overview' })).toBeEnabled();
}

test('open, edit a channel name and a setting, export the document and save the file', async ({ page }) => {
  const problems: string[] = [];
  page.on('pageerror', (e) => problems.push(`pageerror: ${e.message}`));
  const c = caseOf('channel_and_setting');
  const [first, second] = c.edits;
  if (first?.fn !== 'channels_set' || second?.fn !== 'settings_set') throw new Error('the case has the wrong edits');
  const baseName = c.base.split('/').pop() ?? c.base;
  await openFile(page, baseName, bytesOf(c.base));

  await sections(page).getByRole('button', { name: 'Findings' }).click();
  await expect(page.getByRole('heading', { name: 'Findings', exact: true })).toBeVisible();
  await expect(page.locator('p.verdict').first()).toContainText(baseName);

  await sections(page).getByRole('button', { name: 'tc.channels' }).click();
  await page.getByRole('main').getByRole('row').nth(first.slot + 1).click();
  const name = inspector(page).getByLabel('name', { exact: true });
  await name.fill(String(first.values['name']));
  await name.press('Tab');

  await sections(page).getByRole('button', { name: 'Settings' }).click();
  const squelch = page.getByRole('main').getByLabel('Squelch level');
  await squelch.fill(String(second.value));
  await squelch.press('Tab');

  await toolbar(page).getByRole('button', { name: 'Save as JSON' }).click();
  await expect.poll(() => page.evaluate(() => window.rigpackHarness.saves().length)).toBe(1);
  await toolbar(page).getByRole('button', { name: 'Save edited file' }).click();
  await expect.poll(() => page.evaluate(() => window.rigpackHarness.saves().length)).toBe(2);

  const [docSave, fileSave]: RecordedSave[] = await page.evaluate(() => window.rigpackHarness.saves());
  // an edit keeps the source record of its input in the document, so the source file's hash is not compared
  const withoutSource = (d: Record<string, unknown>) => ({ ...d, source: { ...(d['source'] as Record<string, unknown>), file: undefined } });
  const exported = JSON.parse(docSave?.text ?? 'null') as Record<string, unknown>;
  expect(withoutSource(exported)).toEqual(withoutSource(jsonOf<Record<string, unknown>>('ui_e2e', c.outcome.document)));
  expect(Buffer.from(fileSave?.bytes ?? []).equals(Buffer.from(bytesOf('ui_e2e', c.outcome.image)))).toBe(true);
  expect(await page.evaluate(() => window.rigpackHarness.transportCount())).toBe(0);
  expect(problems).toEqual([]);
});

/** The focused element shows the focus tokens of the theme. */
async function expectFocusTokens(page: Page): Promise<void> {
  const focus = await page.evaluate(() => {
    const el = document.activeElement as HTMLElement;
    const probe = document.createElement('span');
    probe.style.outline = 'var(--rp-focus-width) solid var(--rp-focus-color)';
    (el.closest('.rp-shell') ?? document.body).append(probe);
    const t = getComputedStyle(probe);
    const tokens = [t.outlineStyle, t.outlineWidth, t.outlineColor];
    probe.remove();
    const s = getComputedStyle(el);
    return { got: [s.outlineStyle, s.outlineWidth, s.outlineColor], tokens };
  });
  expect(focus.got).toEqual(focus.tokens);
}

/** Press Tab until `target` has the focus. */
async function tabTo(page: Page, target: Locator, key = 'Tab'): Promise<void> {
  for (let i = 0; i < 80; i++) {
    await page.keyboard.press(key);
    if (await target.evaluate((el) => el === document.activeElement)) return expectFocusTokens(page);
  }
  throw new Error('the control was not reached by the keyboard');
}

test('search a setting, change it and undo by keyboard alone, with the focus visible', async ({ page }) => {
  await openFile(page, 'image_a_basic.tcimg', bytesOf('files', 'image_a_basic.tcimg'));
  const settings = sections(page).getByRole('button', { name: 'Settings' });
  await tabTo(page, settings);
  await page.keyboard.press('Enter');
  await tabTo(page, page.getByLabel('Search settings'));
  await page.keyboard.type('squelch');
  await expect(page.getByRole('status', { name: 'Settings shown' })).toHaveText('1 of 6 settings shown');
  const squelch = page.getByRole('main').getByLabel('Squelch level');
  const before = await squelch.inputValue();
  await tabTo(page, squelch);
  await page.keyboard.press('ControlOrMeta+A');
  await page.keyboard.type('5');
  await page.keyboard.press('Tab');
  await expect(squelch).toHaveValue('5');
  const undo = toolbar(page).getByRole('button', { name: 'Undo' });
  await tabTo(page, undo, 'Shift+Tab');
  await page.keyboard.press('Enter');
  await expect(squelch).toHaveValue(before);
});

test('at a text size of 200 percent nothing of the settings form, the help and the shared states is cut off', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openFile(page, 'image_a_basic.tcimg', bytesOf('files', 'image_a_basic.tcimg'));
  await sections(page).getByRole('button', { name: 'Settings' }).click();
  await page.getByRole('main').getByLabel('Squelch level').focus();
  await page.evaluate(() => (document.documentElement.style.fontSize = '200%'));
  const check = async (selector: string): Promise<void> => {
    const texts = page.locator(selector);
    expect(await texts.count()).toBeGreaterThan(0);
    for (const el of await texts.all()) {
      // the element and its widths, so that a failure names what is cut off
      const cut = await el.evaluate((e) =>
        e.scrollWidth <= e.clientWidth + 1 || getComputedStyle(e).display === 'inline' ? '' : `${e.outerHTML.slice(0, 160)} ${e.scrollWidth}>${e.clientWidth}`,
      );
      expect(cut).toBe('');
    }
  };
  await check('.settings-group legend, .setting label, .setting .hint, .setting input, .setting select');
  await check('.inspector p, .inspector h3');
  await page.getByLabel('Search settings').fill('no such setting');
  await check('.rp-state p, .rp-state button');
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
});

test('the link of a setting finding of toypacket puts the focus on the setting', async ({ page }) => {
  const corpus = corpusOf('toypacket');
  await openFile(page, 'range_out_of_bounds.tpimg', corpus.bytesOf('check', 'range_out_of_bounds.tpimg'));
  await page.getByRole('region', { name: 'Findings' }).getByRole('button', { name: /settings\.volume/ }).click();
  await expect(page.getByRole('main').getByRole('group', { name: 'Details of Volume' })).toBeFocused();
  await expect(inspector(page).getByRole('heading', { name: 'Volume' })).toBeVisible();
});

test('a wide view scrolls inside the workspace and does not widen the page', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openFile(page, 'image_a_basic.tcimg', bytesOf('files', 'image_a_basic.tcimg'));
  for (const density of ['comfortable', 'compact']) {
    await page.evaluate((d) => document.querySelector('.rp-shell')!.setAttribute('data-rp-density', d), density);
    for (const view of ['Findings', 'Overview', 'Bytes', 'Diff', 'Export / import', 'Read']) {
      await sections(page).getByRole('button', { name: view }).click();
      await expect(sections(page).getByRole('button', { name: view })).toHaveAttribute('aria-current', 'page');
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
      const main = (await page.getByRole('main').boundingBox())!;
      expect(main.x + main.width).toBeLessThanOrEqual((await inspector(page).boundingBox())!.x + 1);
    }
  }
});
