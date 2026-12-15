// End-to-end tests of the write panel in Chromium (SPEC R15, R16; ADR 0044): the advanced shell over the browser form of the API,
// the test module's fake radios and an in-memory granted folder, through the harness page's opt-in `radio=fake` mode. The test
// works only through the page and the harness hook. No real radio is involved.
import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';
import { scenarioOf } from './support/corpus.js';
import type { RadioLog } from './harness/fakeRadio.ts';

const toolbar = (page: Page) => page.getByRole('toolbar', { name: 'Actions' });
const sections = (page: Page) => page.getByRole('navigation', { name: 'Sections' });

async function ready(page: Page, query: string): Promise<void> {
  await page.goto(`/?${query}`);
  await expect(page.locator('html')).toHaveAttribute('data-harness', 'ready');
}

/** Open the image of the scenario, arm the fake radio with its sessions and open the Write section with the toyclone entry. */
async function prepare(page: Page): Promise<void> {
  const { sessions, image } = scenarioOf('toyclone', 'success');
  await ready(page, 'shell=advanced&radio=fake');
  await page.evaluate(([n, b]) => window.rigpackHarness.queueFile(n as string, b as number[]), ['made.tcimg', Array.from(image)]);
  await page.evaluate((list) => window.rigpackHarness.armRadio('stream', list), sessions);
  await toolbar(page).getByRole('button', { name: 'Open', exact: true }).click();
  await sections(page).getByRole('button', { name: 'Write', exact: true }).click();
  const label = await page.locator('main select option', { hasText: 'toyclone' }).first().textContent();
  await page.getByRole('combobox', { name: 'Radio', exact: true }).selectOption({ label: label ?? '' });
  await page.getByRole('button', { name: /Choose the backup folder/ }).click();
  await expect(page.locator('[data-field="folder"]')).toContainText('granted-folder');
}

const radioLog = (page: Page): Promise<RadioLog> => page.evaluate(() => window.rigpackHarness.radioLog() as RadioLog);

test('the page of the existing App shows no write control', async ({ page }) => {
  await ready(page, 'radio=fake');
  await expect(page.getByRole('button', { name: /write/i })).toHaveCount(0);
  await expect(page.getByText(/\blive\b/i)).toHaveCount(0);
  await ready(page, '');
  await expect(page.getByRole('button', { name: /write/i })).toHaveCount(0);
});

test('the Write entry exists only in the advanced shell with the fake radio mode', async ({ page }) => {
  await ready(page, 'shell=advanced');
  await expect(sections(page).getByRole('button', { name: 'Write', exact: true })).toHaveCount(0);
});

test('a dry run, the typed model name and the live run write the image: same digest, backup stored first', async ({ page }) => {
  await prepare(page);
  await page.getByRole('button', { name: 'Dry run', exact: true }).click();
  const plan = page.getByRole('region', { name: 'Plan' });
  await expect(plan).toBeVisible();
  // a dry run sends nothing and stores nothing
  let log = await radioLog(page);
  expect(log.opens).toBe(0);
  expect(log.sent).toEqual([]);
  expect(log.folderFiles).toEqual([]);
  const live = page.getByRole('button', { name: 'Write to the radio', exact: true });
  await expect(live).toBeDisabled();
  const model = (await plan.locator('[data-field="model"]').textContent()) ?? '';
  const typed = page.getByLabel(/Type the model name/);
  await typed.fill(`${model}x`);
  await expect(live).toBeDisabled();
  await typed.fill(model);
  await expect(live).toBeEnabled();
  await live.click();
  await expect(page.getByRole('region', { name: 'Result' })).toContainText('Write and read-back matched');
  await expect(page.getByRole('status', { name: 'Status' })).toContainText('Write done');
  log = await radioLog(page);
  expect(log.writes).toHaveLength(2);
  expect(log.writes[0]).toMatchObject({ live: false, expectedPlan: null });
  expect(log.writes[1]?.live).toBe(true);
  expect(log.writes[0]?.planDigest).toMatch(/^[0-9a-f]{64}$/);
  expect(log.writes[1]?.expectedPlan).toBe(log.writes[0]?.planDigest);
  expect(log.sent).toContain('write');
  expect(log.filesAtFirstWrite?.length ?? 0).toBeGreaterThan(0);
});

test('a change of the document after the dry run drops the plan and the confirmation: the fake radio sees nothing', async ({ page }) => {
  await prepare(page);
  await page.getByRole('button', { name: 'Dry run', exact: true }).click();
  await expect(page.getByRole('region', { name: 'Plan' })).toBeVisible();
  const model = (await page.locator('[data-field="model"]').textContent()) ?? '';
  await page.getByLabel(/Type the model name/).fill(model);
  // edit the first entry of the first list
  await sections(page).getByRole('button', { name: 'tc.channels', exact: true }).click();
  await page.getByRole('row').nth(1).click();
  const name = page.getByRole('complementary', { name: 'Inspector' }).getByLabel('name', { exact: true });
  await name.fill('Edited 1');
  await name.press('Enter');
  await expect(page.getByRole('status', { name: 'Status' })).toContainText('Edited');
  await sections(page).getByRole('button', { name: 'Write', exact: true }).click();
  await expect(page.getByRole('region', { name: 'Plan' })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Write to the radio', exact: true })).toHaveCount(0);
  await expect(page.getByLabel(/Type the model name/)).toHaveCount(0);
  const log = await radioLog(page);
  expect(log.writes).toHaveLength(1);
  expect(log.opens).toBe(0);
  expect(log.sent).toEqual([]);
  expect(log.folderFiles).toEqual([]);
});
