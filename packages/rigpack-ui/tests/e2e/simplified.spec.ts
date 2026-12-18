// End-to-end tests of the simplified shell in Chromium (SPEC R15, R16; ADR 0043): a guided task over each synthetic pack, a
// switch of shells during an edit, a keyboard-only run and the second theme through the tokens. Only through the page.
import { expect, test } from '@playwright/test';
import type { Locator, Page } from '@playwright/test';
import { corpusOf } from './support/corpus.js';
import type { RecordedSave } from './harness/main.js';

const toyclone = corpusOf('toyclone');
const toypacket = corpusOf('toypacket');
const TASK = 'Rename a channel and set the squelch';
const uiCase = toyclone.caseOf('channel_and_setting');

const toolbar = (page: Page) => page.getByRole('toolbar', { name: 'Actions' });
const inspector = (page: Page) => page.getByRole('complementary', { name: 'Inspector' });
const nameField = (page: Page) => inspector(page).getByLabel('name', { exact: true });
const step = (page: Page, text: RegExp) => expect(page.getByRole('heading', { name: text })).toBeVisible();
const saves = (page: Page): Promise<RecordedSave[]> => page.evaluate(() => window.rigpackHarness.saves());

async function ready(page: Page, query = 'shell=simplified'): Promise<void> {
  await page.goto(`/?${query}`);
  await expect(page.locator('html')).toHaveAttribute('data-harness', 'ready');
}

async function open(page: Page, name: string, bytes: Uint8Array): Promise<void> {
  await page.evaluate(([n, b]) => window.rigpackHarness.queueFile(n as string, b as number[]), [name, Array.from(bytes)]);
  await page.getByRole('button', { name: 'Open a file…' }).click();
  await expect(page.getByRole('heading', { name: 'File', exact: true })).toBeVisible();
}

async function rename(page: Page, before: string, after: string): Promise<void> {
  await page.getByRole('gridcell', { name: before, exact: true }).first().click();
  await nameField(page).fill(after);
  await nameField(page).press('Enter');
}

test('the edit flow of a task saves the expected image', async ({ page }) => {
  await ready(page);
  await open(page, 'image_a_basic.tcimg', toyclone.bytesOf(...uiCase.base.split('/')));
  await page.getByRole('button', { name: TASK }).click();
  await step(page, /step 1 of 3, Channel name/);
  await rename(page, 'Relay 7', 'Edit 1');
  await page.getByRole('button', { name: 'Next' }).click();
  const squelch = page.getByRole('textbox', { name: 'squelch' });
  await squelch.fill('7');
  await squelch.press('Enter');
  await page.getByRole('button', { name: 'Next' }).click();
  await expect(page.getByRole('heading', { name: 'Changes since the task started' })).toBeVisible();
  await page.getByRole('button', { name: 'Finish' }).click();
  await toolbar(page).getByRole('button', { name: 'Save edited file' }).click();
  await expect.poll(async () => (await saves(page)).length).toBe(1);
  expect((await saves(page))[0]!.bytes).toEqual(Array.from(toyclone.bytesOf('ui_e2e', uiCase.outcome.image)));
});

test('a switch of shells during an edit keeps the document, the edited mark, the history and the selection', async ({ page }) => {
  await ready(page);
  await open(page, 'image_a_basic.tpimg', toypacket.bytesOf('files', 'image_a_basic.tpimg'));
  await page.getByRole('button', { name: 'Set the volume' }).click();
  await rename(page, 'Rel', 'Ed1');
  await page.getByRole('button', { name: 'Advanced view' }).click();
  await expect(nameField(page)).toHaveValue('Ed1');
  await expect(page.getByRole('status', { name: 'Status' })).toContainText('Edited');
  await toolbar(page).getByRole('button', { name: 'Undo' }).click();
  await expect(nameField(page)).toHaveValue('Rel');
  await page.getByRole('button', { name: 'Simplified view' }).click();
  await step(page, /step 1 of 3, Channels/);
  await toolbar(page).getByRole('button', { name: 'Redo' }).click();
  await expect(nameField(page)).toHaveValue('Ed1');
});

/** Press Tab until `target` has the focus. */
async function tabTo(page: Page, target: Locator): Promise<void> {
  for (let i = 0; i < 120; i += 1) {
    if (await target.evaluate((el) => el === document.activeElement)) return;
    await page.keyboard.press('Tab');
  }
  throw new Error('the Tab key never reached the control');
}

test('a keyboard-only run of a task opens, edits a setting, finishes and saves', async ({ page }) => {
  await ready(page);
  await page.evaluate((b) => window.rigpackHarness.queueFile('image_a_basic.tcimg', b), Array.from(toyclone.bytesOf('files', 'image_a_basic.tcimg')));
  const press = async (target: Locator): Promise<void> => {
    await tabTo(page, target);
    await page.keyboard.press('Enter');
  };
  await press(page.getByRole('button', { name: 'Open a file…' }));
  await press(page.getByRole('button', { name: TASK }));
  await step(page, /step 1 of 3/);
  await press(page.getByRole('button', { name: 'Next' }));
  await step(page, /step 2 of 3/);
  await tabTo(page, page.getByRole('textbox', { name: 'squelch' }));
  await page.keyboard.press('ControlOrMeta+a');
  await page.keyboard.type('7');
  await page.keyboard.press('Enter');
  await press(page.getByRole('button', { name: 'Next' }));
  await press(page.getByRole('button', { name: 'Finish' }));
  await press(toolbar(page).getByRole('button', { name: 'Save edited file' }));
  await expect.poll(async () => (await saves(page)).length).toBe(1);
});

test('the second theme changes the simplified shell through the tokens only', async ({ page }) => {
  const background = () => page.locator('.rp-shell').evaluate((el) => getComputedStyle(el).backgroundColor);
  await ready(page);
  const first = await background();
  await ready(page, 'shell=simplified&theme=second');
  expect(await background()).not.toBe(first);
  await expect(page.locator('[data-product-header]')).toBeVisible();
});
