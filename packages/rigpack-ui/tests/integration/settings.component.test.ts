// @vitest-environment jsdom
// Integration tier: a setting edit of each synthetic pack through the advanced shell over the real rigpack-js, compared with the
// expected file of its conformance case.
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import path from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import AdvancedShell from '../../src/shells/AdvancedShell.svelte';
import { createSession } from '../../src/logic/session.js';
import { api, baseOf, editCase, expectedOf, hex, memoryPlatform, readBytes } from './support.js';
import type { ApiEditCase, Pack } from './support.js';

afterEach(cleanup);

type SettingCall = Extract<ApiEditCase['call'], { fn: 'settings_set' }>;

const CASES: ReadonlyArray<{ pack: Pack; name: string; label: string }> = [
  { pack: 'toyclone', name: 'setting_range', label: 'Squelch level' },
  { pack: 'toypacket', name: 'dep_setting_effect', label: 'language' },
];

async function open(name: string, bytes: Uint8Array) {
  const platform = memoryPlatform({ files: [{ name, bytes }] });
  const session = createSession(api);
  render(AdvancedShell, { props: { api, platform, session } });
  await fireEvent.click(within(screen.getByRole('toolbar', { name: 'Actions' })).getByRole('button', { name: 'Open' }));
  await waitFor(() => expect(session.state.source).not.toBeNull());
  return { platform, session };
}

const go = (name: string) => fireEvent.click(within(screen.getByRole('navigation', { name: 'Sections' })).getByRole('button', { name }));

describe.each(CASES)('$pack: a setting through the advanced shell', ({ pack, name, label }) => {
  it('edits it in the grouped form, saves the expected file and shows no secret value', async () => {
    const c = editCase(pack, name);
    const call = c.call as SettingCall;
    const { platform, session } = await open(path.basename(c.base), baseOf(c));
    await go('Settings');
    const control = screen.getByLabelText(label);
    await fireEvent.change(control, { target: { value: String(call.value) } });
    expect(session.state.error).toBeNull();
    const secret = document.querySelector('#s-lock_code, #s-pin');
    expect(secret?.textContent).toBe('redacted');
    expect(document.querySelector('input#s-lock_code, input#s-pin')).toBeNull();
    await fireEvent.click(within(screen.getByRole('toolbar', { name: 'Actions' })).getByRole('button', { name: 'Save edited file' }));
    await waitFor(() => expect(platform.saved).toHaveLength(1));
    expect(hex(platform.saved[0]!.data as Uint8Array)).toBe(hex(expectedOf(c)));
  });
});

describe('the display unit and the setting link over the real core', () => {
  it('shows and takes step_hz of toyclone in kHz', async () => {
    const { session } = await open('image_a_basic.tcimg', readBytes('toyclone', 'files', 'image_a_basic.tcimg'));
    await go('Settings');
    const step = screen.getByLabelText('step_hz') as HTMLInputElement;
    expect(step.value).toBe('7.500');
    await fireEvent.change(step, { target: { value: '12.5' } });
    expect(session.state.error).toBeNull();
    await waitFor(() => expect(step.value).toBe('12.500'));
    const got = session.settings();
    expect(got.ok && got.value.settings.find((s) => s.key === 'step_hz')?.value).toBe(12500);
  });

  it('opens the locked volume setting of toypacket from its finding and focuses its row', async () => {
    await open('range_out_of_bounds.tpimg', readBytes('toypacket', 'check', 'range_out_of_bounds.tpimg'));
    await fireEvent.click(within(screen.getByRole('region', { name: 'Findings' })).getByRole('button', { name: /settings\.volume/ }));
    await waitFor(() => expect(document.activeElement?.getAttribute('aria-label')).toBe('Details of Volume'));
    expect(screen.getByRole('complementary', { name: 'Inspector' }).querySelector('h3')?.textContent).toBe('Volume');
  });
});
