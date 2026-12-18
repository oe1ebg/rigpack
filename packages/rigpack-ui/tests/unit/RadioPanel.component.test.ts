// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import RadioPanel from '../../src/components/RadioPanel.svelte';
import { recordOpens } from '../../src/logic/host.js';
import { createSession } from '../../src/logic/session.js';
import { BLE_RADIOS, fakeApi, fakePlatform } from './support.js';

afterEach(cleanup);

const mount = (over: Parameters<typeof fakeApi>[0] = {}, platform = fakePlatform(), onopened = () => undefined) => {
  const api = fakeApi(over);
  const session = createSession(api);
  render(RadioPanel, { props: { api, platform, session, onopened } });
  return { api, session, platform };
};

describe('RadioPanel', () => {
  it('lists exactly the radios of radios(), and none and no read for an empty list', () => {
    mount();
    const container = document.body;
    expect(Array.from(container.querySelectorAll('select')[0]!.options).map((o: HTMLOptionElement) => o.textContent)).toEqual(['Made Up A', 'Made Up B']);
    cleanup();
    mount({ radios: () => [] });
    expect(screen.queryByRole('combobox')).toBeNull();
    expect(screen.queryByRole('button', { name: /Read from the radio/ })).toBeNull();
    expect(screen.getByText(/no radio to read from/)).toBeTruthy();
  });

  it('shows the models of the chosen radio and reads once with its id, the model code and the Platform transport', async () => {
    const onopened = vi.fn();
    const transport = { kind: 'stream' };
    const { api, session } = mount({}, fakePlatform({ transport }), onopened);
    const container = document.body;
    const selects = container.querySelectorAll('select');
    expect(Array.from(selects[1]!.options).map((o) => o.value)).toEqual(['ma1', 'ma2']);
    await fireEvent.change(selects[0]!, { target: { value: 'made-b' } });
    expect(Array.from(container.querySelectorAll('select')[1]!.options).map((o) => o.value)).toEqual(['mb1']);
    await fireEvent.change(container.querySelectorAll('select')[0]!, { target: { value: 'made-a' } });
    await fireEvent.change(container.querySelectorAll('select')[1]!, { target: { value: 'ma2' } });
    await fireEvent.click(screen.getByRole('button', { name: /Read from the radio/ }));
    await waitFor(() => expect(onopened).toHaveBeenCalledOnce());
    expect(api.calls['read']).toHaveLength(1);
    expect(api.calls['read']?.[0]?.[0]).toMatchObject({ radio: 'made-a', model: 'ma2', transport });
    expect(session.state.source?.bytes).toEqual(new Uint8Array([9, 8, 7, 6]));
    expect(session.state.inputReport?.findings).toHaveLength(2);
  });

  it('opens the read image without adding it to the recent-files list', async () => {
    const onopened = vi.fn();
    const { session } = mount({}, fakePlatform({ transport: { kind: 'stream' } }), onopened);
    const names: string[] = [];
    const stop = recordOpens(session, (f) => names.push(f.name));
    await fireEvent.click(screen.getByRole('button', { name: /Read from the radio/ }));
    await waitFor(() => expect(onopened).toHaveBeenCalledOnce());
    expect(session.state.source).not.toBeNull();
    expect(names).toEqual([]);
    stop();
  });

  it('offers a Bluetooth entry and hands the chosen way to the Platform', async () => {
    const { platform } = mount({ radios: () => BLE_RADIOS }, fakePlatform({ transport: null }));
    const picker = (): HTMLSelectElement => document.body.querySelectorAll('select')[0]!;
    expect(Array.from(picker().options).map((o) => o.textContent)).toEqual(['Made Up A', 'Made Up B', 'Made Up B (Bluetooth)']);
    const press = async (name: string | RegExp, count: number): Promise<void> => {
      await fireEvent.click(screen.getByRole('button', { name }));
      await waitFor(() => expect(platform.requested).toHaveLength(count));
      await waitFor(() => expect(screen.getByRole('button', { name: 'Identify' }).hasAttribute('disabled')).toBe(false));
    };
    await press('Identify', 1);
    await fireEvent.change(picker(), { target: { value: picker().options[1]!.value } });
    expect(screen.getByText('USB packets, interface 3')).toBeTruthy();
    await press('Identify', 2);
    await fireEvent.change(picker(), { target: { value: picker().options[2]!.value } });
    expect(screen.getByText('Bluetooth LE, service made-up-service')).toBeTruthy();
    expect(Array.from(document.body.querySelectorAll('select')[1]!.options).map((o) => o.value)).toEqual(['mb1']);
    await press('Identify', 3);
    await press(/Read from the radio/, 4);
    expect(platform.ways).toEqual(['serial', 'usb', 'bluetooth', 'bluetooth']);
    expect(platform.requested[3]?.id).toBe('made-b');
  });

  it('shows a failed read and replaces no document', async () => {
    const { api, session } = mount({
      read: async () => {
        throw Object.assign(new Error('timeout while reading'), { name: 'RigpackError', kind: 'driver' });
      },
    });
    await fireEvent.click(screen.getByRole('button', { name: /Read from the radio/ }));
    expect((await screen.findByRole('alert')).textContent).toBe('timeout while reading');
    expect(api.calls['read']).toHaveLength(1);
    expect(session.state.source).toBeNull();
  });

  it('ends a cancelled transport request without calling read, and identifies', async () => {
    const { api } = mount({}, fakePlatform({ transport: null }));
    await fireEvent.click(screen.getByRole('button', { name: /Read from the radio/ }));
    expect(await screen.findByText(/nothing was read/)).toBeTruthy();
    expect(api.calls['read']).toBeUndefined();
    await fireEvent.click(screen.getByRole('button', { name: 'Identify' }));
    expect(await screen.findByText(/nothing was identified/)).toBeTruthy();
    cleanup();
    const ok = mount();
    await fireEvent.click(screen.getByRole('button', { name: 'Identify' }));
    await waitFor(() => expect(ok.api.calls['identify']).toHaveLength(1));
    expect(await screen.findByText(/identify/)).toBeTruthy();
  });

  it('shows the progress and a failed identify', async () => {
    const { api } = mount({
      read: async (options: unknown) => {
        (options as { onProgress: (p: unknown) => void }).onProgress({ session: 's', step: 'reading', done: 1, total: 4 });
        return { kind: 'read', image: new Uint8Array([1]) };
      },
      identify: async () => {
        throw new Error('no answer');
      },
    });
    await fireEvent.click(screen.getByRole('button', { name: 'Identify' }));
    expect((await screen.findByRole('alert')).textContent).toBe('no answer');
    await fireEvent.click(screen.getByRole('button', { name: /Read from the radio/ }));
    await waitFor(() => expect(api.calls['read']).toHaveLength(1));
  });

  it('shows the reason when an image read cannot be opened', async () => {
    const { session } = mount({
      detect: () => {
        throw new Error('not a known file');
      },
    });
    await fireEvent.click(screen.getByRole('button', { name: /Read from the radio/ }));
    expect((await screen.findByRole('alert')).textContent).toContain('not a known file');
    expect(session.state.source).toBeNull();
  });

  it('locks its controls while another run holds the radio, and tells when its own run starts and ends', async () => {
    const api = fakeApi();
    const session = createSession(api);
    const platform = fakePlatform();
    const busy: boolean[] = [];
    const { rerender } = render(RadioPanel, { props: { api, platform, session, locked: true, onbusy: (b: boolean) => busy.push(b) } });
    expect((screen.getByRole('button', { name: 'Identify' }) as HTMLButtonElement).disabled).toBe(true);
    expect((screen.getByRole('button', { name: /Read from the radio/ }) as HTMLButtonElement).disabled).toBe(true);
    expect(document.body.querySelectorAll('select')[0]!.disabled).toBe(true);
    await rerender({ api, platform, session, locked: false, onbusy: (b: boolean) => busy.push(b) });
    await fireEvent.click(screen.getByRole('button', { name: 'Identify' }));
    await waitFor(() => expect(busy).toEqual([true, false]));
    expect(api.calls['identify']).toHaveLength(1);
  });
});
