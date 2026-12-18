import { describe, expect, it } from 'vitest';
import { createSession } from '../../src/logic/session.js';
import type { Session } from '../../src/logic/session.js';
import { DEFAULT_LABELS, factsOf, imageOf, labelsOf, reachOf, returnTo, settingsSubset, startTask, taskProblem } from '../../src/state/tasks.js';
import type { TaskDefinition, TaskStep } from '../../src/state/tasks.js';
import { openSession } from './component-support.js';
import { fakeApi } from './support.js';

const task = (...steps: TaskStep[]): TaskDefinition => ({ id: 't', title: 'T', steps });
const facts = { lists: ['a'], settings: [{ key: 'volume', group: 'sound' }] };

describe('labels', () => {
  it('takes the product terms, except one that names a mode for beginners', () => {
    expect(labelsOf(undefined)).toEqual(DEFAULT_LABELS);
    expect(labelsOf({ editChannels: 'Edit memories', advancedView: 'Beginner off' })).toEqual({ ...DEFAULT_LABELS, editChannels: 'Edit memories' });
  });
});

describe('the check of a definition', () => {
  it('offers a definition whose names exist', () => {
    expect(
      taskProblem(
        task(
          { kind: 'choose-list', title: 'c', lists: ['a'] },
          { kind: 'edit-entries', title: 'e' },
          { kind: 'edit-settings', title: 's', keys: ['volume'] },
          { kind: 'edit-settings', title: 's', group: 'sound' },
          { kind: 'check-findings', title: 'f' },
        ),
        facts,
      ),
    ).toBeNull();
  });

  it('names what is unknown', () => {
    const bad: Array<[TaskStep, RegExp]> = [
      [{ kind: 'choose-list', title: 'c', lists: ['nope'] }, /"nope"/],
      [{ kind: 'edit-entries', title: 'e', list: 'nope' }, /"nope"/],
      [{ kind: 'edit-settings', title: 's', keys: ['nokey'] }, /"nokey"/],
      [{ kind: 'edit-settings', title: 's', group: 'nogroup' }, /"nogroup"/],
      [{ kind: 'fly', title: 'x' } as unknown as TaskStep, /"fly"/],
    ];
    for (const [step, text] of bad) expect(taskProblem(task(step), facts)).toMatch(text);
    expect(taskProblem(task(), facts)).toMatch(/no steps/);
    expect(taskProblem(task({ kind: 'edit-entries', title: 'e' }), { lists: [], settings: [] })).toMatch(/no lists/);
    expect(taskProblem(task({ kind: 'choose-list', title: 'c' }), { lists: [], settings: [] })).toMatch(/no lists/);
  });

  it('reads the facts from the session', () => {
    const { session } = openSession();
    expect(factsOf(session).lists).toEqual(['madeup.list_a']);
    expect(factsOf(session).settings.map((s) => s.key)).toContain('volume');
    expect(factsOf(createSession(fakeApi()))).toEqual({ lists: [], settings: [] });
  });
});

describe('a started task', () => {
  it('holds the document and its file, and needs a document', () => {
    const { api, session } = openSession();
    const active = startTask(api, session, task())!;
    expect(active.start).toBe(session.state.document);
    expect(active.startImage).toEqual(new Uint8Array([1, 2, 3]));
    expect(startTask(api, session, task(), true)!.startImage).toBeNull();
    expect(startTask(api, createSession(api), task())).toBeNull();
    expect(imageOf(api, createSession(api))).toBeNull();
  });

  it('builds with force when the core refuses the plain build, and has no file when that fails too', () => {
    const forced = openSession({
      build: (_doc, options) => {
        if (!(options as { force?: boolean }).force) throw new Error('errors');
        return { data: new Uint8Array([4]) };
      },
    });
    expect(imageOf(forced.api, forced.session)).toEqual(new Uint8Array([4]));
    const broken = openSession({
      build: () => {
        throw new Error('no');
      },
    });
    expect(imageOf(broken.api, broken.session)).toBeNull();
  });
});

describe('the way back through the history', () => {
  const edited = (): Session => {
    let n = 0;
    return openSession({
      settingsSet: () => ({ document: { pack: 'madeup', n: ++n }, old: n, new: n + 100, applied: true, findings: [] }),
    }).session;
  };

  it('tells how far it is without a change, then goes there, in both directions', () => {
    const session = edited();
    const start = session.state.document!;
    session.setSetting('volume', 1);
    session.setSetting('volume', 2);
    const now = session.state.document;
    expect(reachOf(session, start)).toEqual({ found: true, steps: 2 });
    expect(session.state.document).toBe(now);
    expect(returnTo(session, start)).toEqual({ found: true, steps: 2 });
    expect(session.state.document).toBe(start);
    expect(reachOf(session, now!)).toEqual({ found: true, steps: 2 });
    expect(session.state.document).toBe(start);
    expect(returnTo(session, now!)).toEqual({ found: true, steps: 2 });
  });

  it('leaves the document as it is when the history does not lead there', () => {
    const session = edited();
    session.setSetting('volume', 1);
    session.setSetting('volume', 2);
    session.undo();
    const now = session.state.document;
    const elsewhere = { pack: 'madeup' } as never;
    expect(reachOf(session, elsewhere)).toEqual({ found: false, steps: 1 });
    expect(returnTo(session, elsewhere)).toEqual({ found: false, steps: 1 });
    expect(session.state.document).toBe(now);
  });
});

describe('the settings of a step', () => {
  it('lists the keys or the group only, and edits the session itself', () => {
    const { session, api } = openSession();
    const byKey = settingsSubset(session, { kind: 'edit-settings', title: 's', keys: ['volume'] });
    const got = byKey.settings();
    expect(got.ok && got.value.settings.map((s) => s.key)).toEqual(['volume']);
    const byGroup = settingsSubset(session, { kind: 'edit-settings', title: 's', group: 'nogroup' }).settings();
    expect(byGroup.ok && byGroup.value.settings).toEqual([]);
    expect(byKey.setSetting('volume', 5)).toBe(true);
    expect(byKey.state.dirty).toBe(true);
    expect(api.calls['settingsSet']).toHaveLength(1);
    expect(settingsSubset(session, { kind: 'edit-settings', title: 's' })).toBe(session);
    const none = settingsSubset(createSession(api), { kind: 'edit-settings', title: 's', keys: [] });
    expect(none.settings().ok).toBe(false);
  });
});
