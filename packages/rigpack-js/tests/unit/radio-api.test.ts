import { mkdirSync, readdirSync } from 'node:fs';
import path from 'node:path';
import { afterEach, describe, expect, it, vi } from 'vitest';
import '../support/init.js';
import * as pkg from '../../src/index.js';
import { RigpackError } from '../../src/errors.js';
import { radioApi } from '../../src/radio/api.js';
import type { BackupOption, RadioModule } from '../../src/radio/api.js';
import type { DirectoryHandleLike } from '../../src/radio/backup.js';
import type { RadioInfo } from '../../src/radio/transport.js';
import { RecordingTransport, ScriptedSession, errorEnd, okEnd, packetLink, streamLink, tempDir } from '../support/radio.js';

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('the package module (the real core)', () => {
  const radios = pkg.radios();
  const stream = radios.find((r) => r.link.kind === 'stream') as RadioInfo;
  const packet = radios.find((r) => r.link.kind === 'packet') as RadioInfo;

  it('lists the three radios of the test product with the links of their protocols', () => {
    expect(radios.map((r) => r.id)).toEqual(['toyclone', 'toypacket', 'toypacketble']);
    expect(stream.link).toMatchObject({ kind: 'stream', serial: { rate: expect.any(Number) as number } });
    expect(packet.link).toMatchObject({ kind: 'packet', usb: { match: { vendorId: expect.any(Number) as number } } });
    expect(packet.link).toMatchObject({
      ble: {
        service: expect.any(String) as string,
        writeCharacteristic: expect.any(String) as string,
        replyCharacteristic: expect.any(String) as string,
        writeKind: expect.stringMatching(/^with(out)?Response$/) as string,
        replyKind: expect.stringMatching(/^(notify|indicate)$/) as string,
        minMtu: expect.any(Number) as number,
      },
    });
    expect(stream.link).not.toHaveProperty('ble');
  });

  it('lists the Bluetooth-only radio with the ble link of its pack and no usb', async () => {
    const only = radios.find((r) => r.id === 'toypacketble') as RadioInfo;
    expect(only.link).toEqual({ kind: 'packet', ble: packet.link.kind === 'packet' ? packet.link.ble : undefined });
    expect(only.models).toEqual(packet.models);
    const usb = { requestDevice: vi.fn() };
    vi.stubGlobal('navigator', { usb });
    await expect(pkg.requestUsbDevice(only.id)).rejects.toMatchObject({ kind: 'request' });
    expect(usb.requestDevice).not.toHaveBeenCalled();
  });

  it('describes each radio with the name of its pack and its models, in spec order', () => {
    for (const r of radios) {
      expect(r.name.length).toBeGreaterThan(0);
      expect(r.models.length).toBeGreaterThan(1);
      for (const m of r.models) {
        expect(m.code.length).toBeGreaterThan(0);
        expect(m.name.length).toBeGreaterThan(0);
      }
      expect(new Set(r.models.map((m) => m.code)).size).toBe(r.models.length);
    }
    expect(stream.name).not.toBe(packet.name);
  });

  it('refuses an unknown radio, an unknown model and a transport of the wrong kind before anything is opened', async () => {
    const t = new RecordingTransport('stream');
    await expect(pkg.identify({ radio: 'no-such-radio', transport: t })).rejects.toMatchObject({ kind: 'request' });
    await expect(pkg.read({ radio: 'no-such-radio', model: 'x', transport: t })).rejects.toMatchObject({ kind: 'request' });
    await expect(pkg.read({ radio: stream.id, model: 'no-such-model', transport: t })).rejects.toMatchObject({ kind: 'request', message: expect.stringContaining('no-such-model') as string });
    await expect(pkg.identify({ radio: packet.id, transport: t })).rejects.toMatchObject({ kind: 'request' });
    await expect(pkg.identify({ radio: stream.id, transport: new RecordingTransport('packet') })).rejects.toMatchObject({ kind: 'request' });
    await expect(pkg.identify({ radio: 5 as unknown as string, transport: t })).rejects.toMatchObject({ kind: 'request' });
    await expect(pkg.identify({ radio: stream.id, transport: {} as never })).rejects.toMatchObject({ kind: 'request' });
    expect(t.calls).toEqual([]);
  });

  it('accepts the read mode prepared-announced, and lists the five names for another text', async () => {
    const t = new RecordingTransport('stream');
    const read = (mode: string) => pkg.read({ radio: stream.id, model: 'TC1A', transport: t, backup: { dir: '' }, mode: mode as 'plan' });
    // past the mode check: the next refusal is the missing backup folder
    await expect(read('prepared-announced')).rejects.toMatchObject({ kind: 'driver', code: 'backup-dir-missing' });
    await expect(read('prepared-ish')).rejects.toMatchObject({
      kind: 'request',
      message: expect.stringContaining('plan, radio-started, grown, prepared, prepared-announced') as string,
    });
    expect(t.calls).toEqual([]);
  });

  const handle = (name: string): DirectoryHandleLike => ({
    kind: 'directory',
    name,
    queryPermission: () => Promise.resolve('prompt'),
    getFileHandle: () => Promise.reject(new Error('no')),
    removeEntry: () => Promise.resolve(),
  });

  const refused: [string, BackupOption][] = [
    ['an OPFS handle (no permission, inside the private file system)', { handle: handle('opfs') }],
    ['an IndexedDB option', { indexedDb: {} }],
    ['a cache option', { cache: {} }],
    ['a download option', { download: true }],
    ['an unresolvable default folder', { platform: 'linux', env: {} }],
    ['an empty folder name', { dir: '' }],
  ];
  for (const [name, backup] of refused) {
    it(`ends with backup-dir-missing and zero opens for ${name}`, async () => {
      const t = new RecordingTransport('stream');
      const e = await pkg.read({ radio: stream.id, model: 'TC1A', transport: t, backup }).catch((x: unknown) => x);
      expect(e).toBeInstanceOf(RigpackError);
      expect(e).toMatchObject({ kind: 'driver', code: 'backup-dir-missing' });
      expect(t.calls).toEqual([]);
      expect(t.closed).toBe(1);
    });
  }
});

describe('the backup folder of a read, over a module double', () => {
  const link = (kind: 'stream' | 'packet') => ({ id: 'radio-a', link: kind === 'stream' ? streamLink : packetLink });
  function module(asked: unknown[][], end = okEnd({ kind: 'read', bytes: 2 }, new Uint8Array([1, 2]))): RadioModule {
    return {
      radios: () => ({ product: 'unit', radios: [link('stream')] }),
      identify: () => new ScriptedSession([okEnd({ kind: 'identify' })]),
      write: () => new ScriptedSession([okEnd({ kind: 'dry-run' })]),
      read: (...args) => {
        asked.push(args);
        return new ScriptedSession([end]);
      },
      defaultBackupDir: (platform, home, xdg, appData) => {
        asked.push(['default', platform, home, xdg, appData]);
        if (home === undefined && appData === undefined) throw new Error('unresolvable');
        return path.join(home ?? appData ?? '', 'unit', 'backups');
      },
    };
  }

  it('uses the named folder, or else the default folder from the platform and only the three variables', async () => {
    const asked: unknown[][] = [];
    const api = radioApi(module(asked));
    const t = new RecordingTransport('stream');
    const named = path.join(tempDir(), 'named');
    const r = await api.read({ radio: 'radio-a', model: 'm', transport: t, backup: { dir: named } });
    expect(r).toMatchObject({ kind: 'read', bytes: 2, image: new Uint8Array([1, 2]) });
    expect(asked).toEqual([['radio-a', 'm', named]]);
    asked.length = 0;
    const home = path.join(tempDir(), 'home-a');
    mkdirSync(home);
    await api.read({ radio: 'radio-a', model: 'm', transport: t, backup: { platform: 'linux', env: { HOME: home, XDG_DATA_HOME: undefined } } });
    expect(asked[0]).toEqual(['default', 'linux', home, undefined, undefined]);
    expect(asked[1]).toEqual(['radio-a', 'm', path.join(home, 'unit', 'backups')]);
    asked.length = 0;
    await api.read({ radio: 'radio-a', model: 'm', transport: t, backup: { platform: 'linux', env: {} } });
    expect(asked[1]).toEqual(['radio-a', 'm', undefined]);
  });

  it('passes the read mode to the module as a fourth argument, and nothing when there is none', async () => {
    const asked: unknown[][] = [];
    const api = radioApi(module(asked));
    const t = new RecordingTransport('stream');
    const dir = path.join(tempDir(), 'mode');
    await api.read({ radio: 'radio-a', model: 'm', transport: t, backup: { dir }, mode: 'radio-started' });
    expect(asked).toEqual([['radio-a', 'm', dir, 'radio-started']]);
  });

  it('reads the real platform and environment when none is injected', async () => {
    const asked: unknown[][] = [];
    await radioApi(module(asked)).read({ radio: 'radio-a', model: 'm', transport: new RecordingTransport('stream') });
    expect(asked[0]?.[0]).toBe('default');
    expect(asked[0]?.[1]).toBe(process.platform);
  });

  it('passes progress to the callback and returns an empty image when the core gives none', async () => {
    const asked: unknown[][] = [];
    const m = module(asked, okEnd({ kind: 'read' }));
    const seen: unknown[] = [];
    m.read = () =>
      new ScriptedSession([{ kind: 'progress', session: 's', step: 'x', done: 1, total: 2 }, okEnd({ kind: 'read' })]);
    const r = await radioApi(m).read({
      radio: 'radio-a',
      model: 'm',
      transport: new RecordingTransport('stream'),
      backup: { dir: tempDir() },
      onProgress: (p) => seen.push(p),
    });
    expect(r.image).toEqual(new Uint8Array(0));
    expect(seen).toEqual([{ session: 's', step: 'x', done: 1, total: 2 }]);
  });

  it('identifies, throws a driver end as RigpackError, and writes nothing', async () => {
    const asked: unknown[][] = [];
    const api = radioApi(module(asked));
    const t = new RecordingTransport('stream');
    expect(await api.identify({ radio: 'radio-a', transport: t })).toEqual({ kind: 'identify' });
    const bad = radioApi({ ...module(asked), identify: () => new ScriptedSession([errorEnd('model-mismatch')]) });
    await expect(bad.identify({ radio: 'radio-a', transport: new RecordingTransport('stream') })).rejects.toMatchObject({ kind: 'driver', code: 'model-mismatch' });
    const dir = tempDir();
    await api.identify({ radio: 'radio-a', transport: t });
    expect(readdirSync(dir)).toEqual([]);
  });

  it('is refused with zero opens in a browser that names no granted folder', async () => {
    const m = module([]);
    // (the core ends a read that has no folder with backup-dir-missing; this double does the same)
    m.read = (_radio, _model, dir) => new ScriptedSession([dir === undefined ? errorEnd('backup-dir-missing') : okEnd()]);
    const api = radioApi(m, { node: false });
    const t = new RecordingTransport('stream');
    for (const backup of [undefined, { dir: tempDir() }]) {
      const e = await api.read({ radio: 'radio-a', model: 'm', transport: t, ...(backup ? { backup } : {}) }).catch((x: unknown) => x);
      expect(e).toMatchObject({ code: 'backup-dir-missing' });
    }
    expect(t.calls).toEqual([]);
  });

  it('asks the radio\'s USB match for the device filters', async () => {
    const m: RadioModule = { ...module([]), radios: () => ({ radios: [link('packet')] }) };
    vi.stubGlobal('navigator', { usb: { requestDevice: (o: unknown) => Promise.resolve(o) } });
    expect(await radioApi(m).requestUsbDevice('radio-a')).toEqual({ filters: [{ vendorId: 4660, productId: 22136 }] });
    await expect(radioApi(m).requestUsbDevice('nope')).rejects.toMatchObject({ kind: 'request' });
  });
});

describe('the events of an end object', () => {
  it('are handed on as the core gave them, empty or not', async () => {
    for (const events of [[], [{ session: 'identify', id: 'noted', at_ms: 5, hex: '01ab' }]]) {
      const session = new ScriptedSession([okEnd({ kind: 'identify', events })]);
      const api = radioApi({ radios: () => ({ radios: [{ id: 'r', link: streamLink }] }), identify: () => session } as unknown as RadioModule);
      const result = await api.identify({ radio: 'r', transport: new RecordingTransport() });
      expect(result.events).toEqual(events);
    }
  });
});
