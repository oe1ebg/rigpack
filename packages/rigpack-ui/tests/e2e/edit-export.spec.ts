// End-to-end test of the UI shell in Chromium (SPEC R15): open the basic image, see the findings first, edit the name of slot 1
// and the squelch setting through the page, export the lossless document and save the edited file. The expected document and
// image come from the generator's case conformance/toyclone/ui_e2e/. The test works only through the UI: it never calls the API
// from the page and never reads the App's state.
import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';
import { bytesOf, caseOf, jsonOf } from './support/corpus.js';
import type { RecordedSave } from './harness/main.js';

const CASE = 'channel_and_setting';

const view = (page: Page, name: string) => page.getByRole('navigation', { name: 'Views' }).getByRole('button', { name, exact: true });

test('open, edit a channel name and a setting, export the document and save the file', async ({ page }) => {
  const problems: string[] = [];
  page.on('pageerror', (e) => problems.push(`pageerror: ${e.message}`));

  const c = caseOf(CASE);
  const [first, second] = c.edits;
  if (first?.fn !== 'channels_set' || second?.fn !== 'settings_set') throw new Error('the case has the wrong edits');
  const newName = String(first.values['name']);
  const base = bytesOf(c.base);
  const baseName = c.base.split('/').pop() ?? c.base;
  const findings = jsonOf<{ findings?: unknown[] }>('files', baseName.replace(/\.[^.]+$/, '.findings.json'));

  await page.goto('/');
  await expect(page.getByRole('heading', { name: 'Open a codeplug file' })).toBeVisible();
  await expect(page.locator('html')).toHaveAttribute('data-harness', 'ready');

  // 1. open the file through the page
  await page.evaluate(([name, bytes]) => window.rigpackHarness.queueFile(name as string, bytes as number[]), [baseName, Array.from(base)]);
  await page.getByRole('button', { name: 'Open…', exact: true }).click();

  // 2. the findings come first and match the sidecar
  await expect(view(page, 'Findings')).toHaveAttribute('aria-current', 'page');
  await expect(page.getByRole('heading', { name: 'Findings', exact: true })).toBeVisible();
  const listed = findings.findings ?? [];
  expect(listed).toEqual([]);
  await expect(page.locator('p.verdict').first()).toContainText(baseName);

  // 3. channels: select the row of slot 1, type the new name, apply
  await view(page, 'Channels').click();
  await expect(view(page, 'Channels')).toHaveAttribute('aria-current', 'page');
  // the list is addressed by position, so the entry of slot N is the (N+1)th row; the detail heading confirms the choice
  await page.locator('.tablewrap tbody tr').nth(first.slot).click();
  await expect(page.getByRole('heading', { level: 3 })).toContainText(`entry ${first.slot}`);
  const nameInput = page.locator('label.field').filter({ has: page.locator('span.label', { hasText: /^name$/ }) }).locator('input');
  await nameInput.fill(newName);
  await page.getByRole('button', { name: 'Apply', exact: true }).click();

  // 4. settings: type the squelch value and commit it with Tab
  await view(page, 'Settings').click();
  const squelch = page.locator('#s-squelch');
  await squelch.fill(String(second.value));
  await squelch.press('Tab');

  // 5. export the lossless document as JSON
  await view(page, 'Export / import').click();
  await page.getByRole('button', { name: 'Save as JSON…', exact: true }).click();
  await expect.poll(() => page.evaluate(() => window.rigpackHarness.saves().length)).toBe(1);

  // 6. save the edited file
  await page.getByRole('button', { name: 'Save edited file…', exact: true }).click();
  await expect.poll(() => page.evaluate(() => window.rigpackHarness.saves().length)).toBe(2);

  const saves: RecordedSave[] = await page.evaluate(() => window.rigpackHarness.saves());
  expect(saves).toHaveLength(2);
  const [docSave, fileSave] = saves;
  expect(docSave?.bytes).toBeNull();
  // an edit keeps the source record of its input in the document, so the source file's hash is not compared; the saved file is
  const withoutSource = (d: Record<string, unknown>) => ({ ...d, source: { ...(d['source'] as Record<string, unknown>), file: undefined } });
  const exported = JSON.parse(docSave?.text ?? 'null') as Record<string, unknown>;
  expect(withoutSource(exported)).toEqual(withoutSource(jsonOf<Record<string, unknown>>('ui_e2e', c.outcome.document)));
  expect(fileSave?.text).toBeNull();
  expect(Buffer.from(fileSave?.bytes ?? []).equals(Buffer.from(bytesOf('ui_e2e', c.outcome.image)))).toBe(true);

  expect(await page.evaluate(() => window.rigpackHarness.transportCount())).toBe(0);
  expect(problems).toEqual([]);
});
