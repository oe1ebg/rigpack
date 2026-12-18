// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, expect, it } from 'vitest';
import ShellSwitch from '../../src/shells/ShellSwitch.svelte';

afterEach(cleanup);

it('is a button with its text that switches, unless it is disabled', async () => {
  let switched = 0;
  const view = render(ShellSwitch, { props: { label: 'Advanced view', onswitch: () => (switched += 1) } });
  await fireEvent.click(screen.getByRole('button', { name: 'Advanced view' }));
  expect(switched).toBe(1);
  await view.rerender({ disabled: true });
  expect((screen.getByRole('button') as HTMLButtonElement).disabled).toBe(true);
});
