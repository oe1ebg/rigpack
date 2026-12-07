// End-to-end test of the Bluetooth entry in Chromium (SPEC R15; ADR 0038): the user gesture, the service filter of the
// request and the refusal of a device without the declared service. The injected `navigator.bluetooth` is a fake whose
// device offers no service; Playwright has no Web Bluetooth device emulation.
import { expect, test } from '@playwright/test';

interface BluetoothLog {
  requests: unknown[];
  writes: number;
}

test('the Bluetooth entry asks for the declared service and reports a device without it', async ({ page }) => {
  await page.addInitScript(() => {
    const log = { requests: [] as unknown[], writes: 0 };
    const write = () => {
      log.writes += 1;
      return Promise.resolve();
    };
    // never handed out: no service means no characteristic, so nothing can be written
    const characteristic = { writeValueWithResponse: write, writeValueWithoutResponse: write };
    const device = {
      gatt: {
        connect: () =>
          Promise.resolve({
            getPrimaryService: () => Promise.reject(new DOMException('no such service', 'NotFoundError')),
            characteristic,
          }),
        disconnect: () => undefined,
      },
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
    };
    Object.defineProperty(navigator, 'bluetooth', {
      configurable: true,
      value: {
        requestDevice: (options: unknown) => {
          log.requests.push(options);
          return Promise.resolve(device);
        },
      },
    });
    (window as unknown as { bluetoothLog: BluetoothLog }).bluetoothLog = log;
  });

  await page.goto('/');
  await expect(page.locator('html')).toHaveAttribute('data-harness', 'ready');
  await page.getByRole('button', { name: 'Read from a radio…' }).click();

  // the radio picker is the first selection of the panel
  const picker = page.locator('main select').first();
  const label = await picker.locator('option', { hasText: '(Bluetooth)' }).textContent();
  await picker.selectOption({ label: label ?? '' });
  const line = page.getByText(/^Bluetooth LE, service /);
  await expect(line).toBeVisible();
  const service = ((await line.textContent()) ?? '').replace('Bluetooth LE, service ', '').trim().toLowerCase();

  await page.getByRole('button', { name: 'Identify' }).click();
  await expect(page.getByRole('alert')).toContainText(service);

  const log = await page.evaluate(() => (window as unknown as { bluetoothLog: BluetoothLog }).bluetoothLog);
  expect(log.requests).toEqual([{ filters: [{ services: [service] }] }]);
  expect(log.writes).toBe(0);
});
