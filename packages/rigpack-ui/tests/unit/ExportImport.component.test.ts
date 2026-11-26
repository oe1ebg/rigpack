// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, describe, expect, it } from 'vitest';
import ExportImport from '../../src/components/ExportImport.svelte';
import { openSession } from './component-support.js';
import { DOC, fakePlatform, textFile } from './support.js';

afterEach(cleanup);

describe('ExportImport', () => {
  it('exports JSON and YAML through saveFile with names from the open file stem', async () => {
    const { api, session } = openSession();
    const platform = fakePlatform();
    render(ExportImport, { props: { st: session.state, session, platform } });
    await fireEvent.click(screen.getByRole('button', { name: 'Save as JSON…' }));
    await fireEvent.click(screen.getByRole('button', { name: 'Save as YAML…' }));
    await waitFor(() => expect(platform.saved).toHaveLength(2));
    expect(JSON.parse(String(platform.saved[0]?.data))).toEqual(DOC);
    expect(platform.saved[0]?.suggestedName).toBe('made.json');
    expect(platform.saved[1]).toEqual({ data: 'made: up\n', suggestedName: 'made.yaml' });
    expect(api.calls['documentToYaml']).toHaveLength(1);
  });

  it('imports a YAML document: documentFromYaml, then build, then opens the built bytes', async () => {
    const { api, session } = openSession();
    const platform = fakePlatform({ files: [textFile('other.yaml', 'radio: x\n')] });
    render(ExportImport, { props: { st: session.state, session, platform } });
    await fireEvent.click(screen.getByRole('button', { name: /Import a JSON or YAML file/ }));
    await waitFor(() => expect(session.state.source?.name).toBe('other.bin'));
    expect(api.calls['documentFromYaml']?.[0]).toEqual(['radio: x\n']);
    expect(api.calls['build']).toHaveLength(1);
    expect(session.state.source?.bytes).toEqual(new Uint8Array([1, 2, 3]));
  });

  it('imports pasted text, and shows a refused import without losing the open document', async () => {
    const { session } = openSession({
      documentFromYaml: () => {
        throw new Error('bad document');
      },
    });
    const before = session.state.document;
    render(ExportImport, { props: { st: session.state, session, platform: fakePlatform() } });
    await fireEvent.input(screen.getByLabelText(/paste JSON or YAML/), { target: { value: 'radio: x' } });
    await fireEvent.click(screen.getByRole('button', { name: 'Import the pasted text' }));
    expect(session.state.error).toContain('bad document');
    expect(session.state.document).toBe(before);
  });

  it('builds a file and offers to save it', async () => {
    const { session } = openSession();
    const platform = fakePlatform();
    const view = render(ExportImport, { props: { st: session.state, session, platform } });
    await fireEvent.click(screen.getByRole('button', { name: 'Build' }));
    await view.rerender({ st: session.state, session, platform });
    await fireEvent.click(screen.getByRole('button', { name: /Save made.edited.bin/ }));
    await waitFor(() => expect(platform.saved).toHaveLength(1));
    expect(platform.saved[0]?.suggestedName).toBe('made.edited.bin');
  });
});
