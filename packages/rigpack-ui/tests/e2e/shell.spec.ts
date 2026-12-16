// End-to-end tests of the advanced shell in Chromium (SPEC R15, R16; ADR 0043): the review scenarios (see a finding, open, find,
// edit, undo, save) of toyclone and toypacket in the light and dark schemes and in the second theme, a keyboard-only run, the focus and text-size
// contract, the URL parameters and the second theme. The test works only through the page: it never calls the API from the page
// and never reads the shell's state. The review screens go to the review folder inside the git-ignored Playwright output folder.
import { mkdirSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, test } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';
import { bytesOf, corpusOf } from './support/corpus.js';
import type { RecordedSave } from './harness/main.js';

const here = path.dirname(fileURLToPath(import.meta.url));
/** The review folder: inside the Playwright output folder (`test-results`), which git ignores. Nothing here is committed. */
const REVIEW = path.resolve(here, '../../test-results/review');

const LIST = 'tc.channels';
const BASE = 'image_a_basic.tcimg';
const FIND = 'Relay';
const NAME_BEFORE = 'Relay 7';
const NAME_AFTER = 'Edit 1';

const base = bytesOf('files', BASE);

/** The review scenario of each synthetic pack: the files of its corpus, the entry to find and the name to give it. */
const scenarios = [
  { pack: 'toyclone', list: LIST, base: BASE, findingFile: 'enum_out_of_range.tcimg', find: FIND, before: NAME_BEFORE, after: NAME_AFTER, slot: 1 },
  { pack: 'toypacket', list: 'tp.channels', base: 'image_a_basic.tpimg', findingFile: 'enum_out_of_range.tpimg', find: 'Rel', before: 'Rel', after: 'Ed1', slot: 1 },
] as const;

const variants = [
  { name: 'light', query: 'shell=advanced&scheme=light' },
  { name: 'dark', query: 'shell=advanced&scheme=dark' },
  { name: 'second-theme', query: 'shell=advanced&theme=second' },
];

const toolbar = (page: Page) => page.getByRole('toolbar', { name: 'Actions' });
const sections = (page: Page) => page.getByRole('navigation', { name: 'Sections' });
const inspector = (page: Page) => page.getByRole('complementary', { name: 'Inspector' });
const statusLine = (page: Page) => page.getByRole('status', { name: 'Status' });
const nameField = (page: Page) => inspector(page).getByLabel('name', { exact: true });

async function ready(page: Page, query: string): Promise<void> {
  await page.goto(`/?${query}`);
  await expect(page.locator('html')).toHaveAttribute('data-harness', 'ready');
}

const queue = (page: Page, name: string, bytes: Uint8Array) =>
  page.evaluate(([n, b]) => window.rigpackHarness.queueFile(n as string, b as number[]), [name, Array.from(bytes)]);

const saves = (page: Page): Promise<RecordedSave[]> => page.evaluate(() => window.rigpackHarness.saves());

for (const scenario of scenarios) for (const variant of variants) {
  test(`review scenario of ${scenario.pack} in ${variant.name}: finding, open, find, edit, undo, save`, async ({ page }) => {
    const corpus = corpusOf(scenario.pack);
    const image = corpus.bytesOf('files', scenario.base);
    const withFinding = corpus.bytesOf('check', scenario.findingFile);
    const expectedFindings = corpus.jsonOf<{ findings: Array<{ code: string; region: string }> }>('check', 'enum_out_of_range.findings.json').findings;
    const problems: string[] = [];
    page.on('pageerror', (e) => problems.push(`pageerror: ${e.message}`));
    mkdirSync(REVIEW, { recursive: true });
    const shot = (step: string) => page.screenshot({ path: path.join(REVIEW, `${scenario.pack}-${variant.name}-${step}.png`), fullPage: true });
    await page.setViewportSize({ width: 1280, height: 800 });
    await ready(page, variant.query);

    // before a file is open
    await expect(page.getByRole('heading', { name: 'Open a codeplug file' })).toBeVisible();
    await expect(page.getByRole('region', { name: 'Findings' })).toHaveCount(0);

    // 1. a file with findings: the findings area appears and lists each finding
    await queue(page, scenario.findingFile, withFinding);
    await toolbar(page).getByRole('button', { name: 'Open', exact: true }).click();
    const findings = page.getByRole('region', { name: 'Findings' });
    await expect(findings).toBeVisible();
    for (const f of expectedFindings) {
      await expect(findings).toContainText(f.code);
      await expect(findings).toContainText(f.region);
    }
    await expect(statusLine(page)).toContainText(`${expectedFindings.length} finding`);
    await shot('01-finding');

    // 2. open the basic image: no findings, so the area takes no space
    await queue(page, scenario.base, image);
    await toolbar(page).getByRole('button', { name: 'Open', exact: true }).click();
    await expect(statusLine(page)).toContainText('No findings');
    await expect(findings).toHaveCount(0);
    await expect(statusLine(page)).toContainText('Saved');
    await shot('02-open');

    // 3. find an entry and select it
    await sections(page).getByRole('button', { name: scenario.list, exact: true }).click();
    const find = page.getByLabel('Find', { exact: true });
    await find.fill(scenario.find);
    await expect(page.getByRole('row')).toHaveCount(2);
    await shot('03-find');
    await find.press('Enter');
    await expect(nameField(page)).toHaveValue(scenario.before);

    // 4. edit it in the inspector
    await nameField(page).fill(scenario.after);
    await nameField(page).press('Enter');
    await expect(statusLine(page)).toContainText('Edited');
    await expect(nameField(page)).toHaveValue(scenario.after);
    // the edited name no longer matches the find text: clear it to see the row again
    await find.fill('');
    await expect(page.getByRole('gridcell', { name: scenario.after, exact: true })).toBeVisible();
    await shot('04-edit');

    // 5. undo and redo
    await toolbar(page).getByRole('button', { name: 'Undo', exact: true }).click();
    await expect(page.getByRole('gridcell', { name: scenario.before, exact: true })).toBeVisible();
    await expect(nameField(page)).toHaveValue(scenario.before);
    await expect(statusLine(page)).toContainText('Saved');
    await shot('05-undo');
    await toolbar(page).getByRole('button', { name: 'Redo', exact: true }).click();
    await expect(nameField(page)).toHaveValue(scenario.after);

    // 6. save the edited file: it is the file that the session builds from the same edit
    await toolbar(page).getByRole('button', { name: 'Save edited file', exact: true }).click();
    await expect.poll(async () => (await saves(page)).length).toBe(1);
    await expect(statusLine(page)).toContainText('Saved');
    await shot('06-save');
    const [saved] = await saves(page);
    const expected = await page.evaluate(([b, list, slot, values]) => window.rigpackHarness.buildEdit(b as number[], list as string, slot as number, values as Record<string, unknown>), [
      Array.from(image),
      scenario.list,
      scenario.slot,
      { name: scenario.after },
    ]);
    expect(saved?.text).toBeNull();
    expect(Buffer.from(saved?.bytes ?? []).equals(Buffer.from(expected))).toBe(true);
    expect(await page.evaluate(() => window.rigpackHarness.transportCount())).toBe(0);
    expect(problems).toEqual([]);
  });
}

/** Press Tab until `target` has the focus; every stop must show a visible focus indicator. */
async function tabTo(page: Page, target: Locator): Promise<void> {
  for (let i = 0; i < 80; i++) {
    await page.keyboard.press('Tab');
    const focus = await page.evaluate(() => {
      const el = document.activeElement as HTMLElement | null;
      if (!el || el === document.body) return null;
      const s = getComputedStyle(el);
      // the focus tokens as computed values, resolved where the control is
      const probe = document.createElement('span');
      probe.style.outline = 'var(--rp-focus-width) solid var(--rp-focus-color)';
      (el.closest('.rp-shell') ?? document.body).append(probe);
      const t = getComputedStyle(probe);
      const tokens = [t.outlineStyle, t.outlineWidth, t.outlineColor];
      probe.remove();
      return { got: [s.outlineStyle, s.outlineWidth, s.outlineColor], tokens };
    });
    if (focus) expect(focus.got).toEqual(focus.tokens);
    if (await target.evaluate((el) => el === document.activeElement).catch(() => false)) return;
  }
  throw new Error('the Tab key never reached the control');
}

test('a keyboard-only run opens, finds, edits, undoes and saves, with a visible focus at every stop', async ({ page }) => {
  await ready(page, 'shell=advanced');
  await queue(page, BASE, base);
  await tabTo(page, toolbar(page).getByRole('button', { name: 'Open', exact: true }));
  await page.keyboard.press('Enter');
  await expect(statusLine(page)).toContainText(BASE);

  await tabTo(page, sections(page).getByRole('button', { name: LIST, exact: true }));
  await page.keyboard.press('Enter');
  await tabTo(page, page.getByLabel('Find', { exact: true }));
  await page.keyboard.type(FIND);
  await page.keyboard.press('Enter');
  await expect(nameField(page)).toHaveValue(NAME_BEFORE);

  await tabTo(page, nameField(page));
  await page.keyboard.press('ControlOrMeta+a');
  await page.keyboard.type(NAME_AFTER);
  await page.keyboard.press('Enter');
  await expect(statusLine(page)).toContainText('Edited');

  await tabTo(page, toolbar(page).getByRole('button', { name: 'Undo', exact: true }));
  await page.keyboard.press('Enter');
  await expect(nameField(page)).toHaveValue(NAME_BEFORE);

  await tabTo(page, toolbar(page).getByRole('button', { name: 'Save edited file', exact: true }));
  await page.keyboard.press('Space');
  await expect.poll(async () => (await saves(page)).length).toBe(1);
});

test('every toolbar and navigation control has a name made of text, and nothing is cut off at a text size of 200 percent', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await ready(page, 'shell=advanced');
  await queue(page, BASE, base);
  await toolbar(page).getByRole('button', { name: 'Open', exact: true }).click();
  await expect(statusLine(page)).toContainText(BASE);
  for (const group of [toolbar(page), sections(page)]) {
    for (const button of await group.getByRole('button').all()) {
      await expect(button).toHaveAccessibleName(/\S/);
      expect((await button.innerText()).trim()).not.toBe('');
    }
  }
  expect(await toolbar(page).getByRole('button', { name: /write/i }).count()).toBe(0);

  await page.evaluate(() => (document.documentElement.style.fontSize = '200%'));
  const controls = [...(await toolbar(page).getByRole('button').all()), ...(await sections(page).getByRole('button').all()), ...(await statusLine(page).locator('.item').all())];
  expect(controls.length).toBeGreaterThan(10);
  for (const control of controls) {
    const box = await control.boundingBox();
    expect(box, await control.innerText()).not.toBeNull();
    expect(box!.x).toBeGreaterThanOrEqual(0);
    expect(box!.x + box!.width).toBeLessThanOrEqual(1280);
    expect(await control.evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
  }
});

test('the URL parameters choose the shell, the scheme, the density and the second theme', async ({ page }) => {
  await ready(page, '');
  await expect(page.getByRole('navigation', { name: 'Views' })).toHaveCount(0);
  await expect(page.getByRole('heading', { name: 'Open a codeplug file' })).toBeVisible();
  await expect(toolbar(page)).toHaveCount(0);
  expect(await page.evaluate(() => typeof window.rigpackHarness.queueFile)).toBe('function');

  await ready(page, 'shell=advanced&scheme=dark&density=compact');
  await expect(page.locator('.rp-shell')).toHaveAttribute('data-rp-scheme', 'dark');
  await expect(page.locator('.rp-shell')).toHaveAttribute('data-rp-density', 'compact');
  expect(await page.evaluate(() => typeof window.rigpackHarness.saves)).toBe('function');
  const dark = await page.locator('.rp-shell').evaluate((el) => getComputedStyle(el).backgroundColor);

  await ready(page, 'shell=advanced&scheme=light');
  const light = await page.locator('.rp-shell').evaluate((el) => getComputedStyle(el).backgroundColor);
  expect(light).not.toBe(dark);
  const comfortable = await page.locator('.rp-shell').evaluate((el) => getComputedStyle(el).getPropertyValue('--rp-space-4'));
  expect(comfortable).toBe('16px');
  await ready(page, 'shell=advanced&density=compact');
  expect(await page.locator('.rp-shell').evaluate((el) => getComputedStyle(el).getPropertyValue('--rp-space-4'))).toBe('8px');
});

test('a forced scheme also colours the byte map, the status line keeps its height and a locked setting can be selected', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  const zero: string[] = [];
  for (const scheme of ['dark', 'light']) {
    await page.emulateMedia({ colorScheme: scheme === 'dark' ? 'light' : 'dark' });
    await ready(page, `shell=advanced&scheme=${scheme}`);
    zero.push(await page.locator('.rp-shell').evaluate((el) => getComputedStyle(el).getPropertyValue('--c-zero')));
  }
  expect(zero).toEqual(['#2c3038', '#eceef2']);

  await queue(page, BASE, base);
  await toolbar(page).getByRole('button', { name: 'Open', exact: true }).click();
  await expect(statusLine(page)).toContainText(BASE);
  const box = (await statusLine(page).boundingBox())!;
  expect(box.height).toBeLessThan(120);

  await ready(page, 'shell=advanced');
  const toypacket = corpusOf('toypacket');
  await queue(page, 'image_a_basic.tpimg', toypacket.bytesOf('files', 'image_a_basic.tpimg'));
  await toolbar(page).getByRole('button', { name: 'Open', exact: true }).click();
  await sections(page).getByRole('button', { name: 'Settings', exact: true }).click();
  const locked = page.locator('.setting.locked').first();
  await locked.click();
  const key = (await locked.locator('label').innerText()).trim();
  await expect(inspector(page).getByRole('heading', { name: key, exact: true })).toBeVisible();
});

test('the second theme changes colours, fonts and density through tokens only, and fills the header slot', async ({ page }) => {
  const look = (p: Page) =>
    p.evaluate(() => {
      const shell = document.querySelector('.rp-shell') as HTMLElement;
      const bar = document.querySelector('[role=toolbar]') as HTMLElement;
      return {
        background: getComputedStyle(shell).backgroundColor,
        font: getComputedStyle(bar).fontFamily,
        space: getComputedStyle(shell).getPropertyValue('--rp-space-4'),
        header: (shell.querySelector('header') as HTMLElement).innerText,
      };
    });
  await ready(page, 'shell=advanced');
  const plain = await look(page);
  expect(plain.header).toContain('rigpack');
  await ready(page, 'shell=advanced&theme=second');
  const second = await look(page);
  expect(second.background).not.toBe(plain.background);
  expect(second.font).not.toBe(plain.font);
  expect(second.space).toBe('8px');
  expect(second.header).toContain('Product header of the second theme');
});
