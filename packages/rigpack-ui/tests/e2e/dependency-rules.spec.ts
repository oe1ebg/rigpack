// End-to-end test of the field dependency rules in Chromium (SPEC R15): open the basic toypacket image, see the volume disabled,
// change the language (the condition), see the volume enabled and the side effect shown, set the volume, export the document
// and save the file. The expected document and image come from the generator's case conformance/toypacket/ui_e2e/. The test
// works only through the page: it never calls the API from the page and never reads the App's state.
import { expect, test } from '@playwright/test';
import type { Page } from '@playwright/test';
import { corpusOf } from './support/corpus.js';
import type { RecordedSave } from './harness/main.js';

const { bytesOf, jsonOf, caseOf } = corpusOf('toypacket');
const CASE = 'dependency_rules';

const view = (page: Page, name: string) => page.getByRole('navigation', { name: 'Views' }).getByRole('button', { name, exact: true });

test('the volume is locked by the language, unlocks with a side effect, and the edits export as expected', async ({ page }) => {
  const problems: string[] = [];
  page.on('pageerror', (e) => problems.push(`pageerror: ${e.message}`));

  const c = caseOf(CASE);
  const [first, second] = c.edits;
  if (first?.fn !== 'settings_set' || second?.fn !== 'settings_set' || c.dependencies === undefined) throw new Error('the case has the wrong edits');
  const rules = c.dependencies;
  const baseName = c.base.split('/').pop() ?? c.base;

  await page.goto('/');
  await expect(page.locator('html')).toHaveAttribute('data-harness', 'ready');
  await page.evaluate(([name, bytes]) => window.rigpackHarness.queueFile(name as string, bytes as number[]), [baseName, Array.from(bytesOf(c.base))]);
  await page.getByRole('button', { name: 'Open…', exact: true }).click();
  await view(page, 'Settings').click();

  // before the condition changes: the dependent settings are disabled and say why
  for (const key of rules.disabled_before) {
    await expect(page.locator(`#s-${key}`)).toBeDisabled();
    await expect(page.locator(`[data-reason="${key}"]`)).toContainText('language');
  }

  // change the condition setting: the dependent setting unlocks and the side effect is shown
  const language = page.locator(`#s-${String(first.setting)}`);
  await language.selectOption(String(first.value));
  for (const e of rules.effects_shown) {
    await expect(page.getByRole('status', { name: 'Side effects' })).toContainText(`${e.action} ${e.target}`);
    await expect(page.getByRole('status', { name: 'Side effects' })).toContainText(`caused by ${e.cause}`);
  }
  for (const key of rules.disabled_after) await expect(page.locator(`#s-${key}`)).toBeDisabled();
  for (const key of rules.disabled_before.filter((k) => !rules.disabled_after.includes(k))) await expect(page.locator(`#s-${key}`)).toBeEnabled();

  // edit the dependent setting
  const dependent = page.locator(`#s-${second.setting}`);
  await dependent.fill(String(second.value));
  await dependent.press('Tab');

  await view(page, 'Export / import').click();
  await page.getByRole('button', { name: 'Save as JSON…', exact: true }).click();
  await expect.poll(() => page.evaluate(() => window.rigpackHarness.saves().length)).toBe(1);
  await page.getByRole('button', { name: 'Save edited file…', exact: true }).click();
  await expect.poll(() => page.evaluate(() => window.rigpackHarness.saves().length)).toBe(2);

  const saves: RecordedSave[] = await page.evaluate(() => window.rigpackHarness.saves());
  const [docSave, fileSave] = saves;
  // an edit keeps the source record of its input in the document, so the source file's hash is not compared; the saved file is
  const withoutSource = (d: Record<string, unknown>) => ({ ...d, source: { ...(d['source'] as Record<string, unknown>), file: undefined } });
  const exported = JSON.parse(docSave?.text ?? 'null') as Record<string, unknown>;
  expect(withoutSource(exported)).toEqual(withoutSource(jsonOf<Record<string, unknown>>('ui_e2e', c.outcome.document)));
  expect(Buffer.from(fileSave?.bytes ?? []).equals(Buffer.from(bytesOf('ui_e2e', c.outcome.image)))).toBe(true);
  expect(problems).toEqual([]);
});
