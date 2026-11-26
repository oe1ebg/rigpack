// @vitest-environment jsdom
import { cleanup, render, screen, within } from '@testing-library/svelte';
import type { CheckReport } from 'rigpack-js';
import { afterEach, describe, expect, it } from 'vitest';
import FindingsTable from '../../src/components/FindingsTable.svelte';
import { summarize } from '../../src/logic/findings.js';
import { finding } from './support.js';

afterEach(cleanup);

const report = (findings: Array<Record<string, unknown>>): CheckReport => ({ ok: findings.length === 0, findings, notes: [] }) as unknown as CheckReport;

describe('FindingsTable', () => {
  it('shows nothing for a check without findings', () => {
    render(FindingsTable, { props: { summary: summarize(report([])) } });
    expect(screen.queryByRole('table')).toBeNull();
  });

  it('lists the findings with errors first, and where and why', () => {
    const summary = summarize(report([finding({ severity: 'warning', code: 'w-made-up', message: 'made-up warning text' }), finding({ code: 'e-made-up' })]));
    render(FindingsTable, { props: { summary } });
    for (const h of ['Severity', 'Code', 'Where', 'Message']) expect(screen.getByRole('columnheader', { name: h })).toBeTruthy();
    const rows = screen.getAllByRole('row').slice(1);
    expect(rows).toHaveLength(2);
    expect(within(rows[0]!).getByText('e-made-up')).toBeTruthy();
    expect(within(rows[0]!).getByText('made_up_region · offset 0xFF')).toBeTruthy();
    expect(within(rows[1]!).getByText('made-up warning text')).toBeTruthy();
  });
});
