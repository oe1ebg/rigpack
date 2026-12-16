import type * as Rigpack from 'rigpack-js';
import { describe, expect, expectTypeOf, it } from 'vitest';
import type { OpenedFile, Platform, RigpackApi, SaveRequest } from '../../src/logic/platform.js';
import { fakeApi, fakePlatform } from './support.js';

describe('platform', () => {
  it('has write as its one optional radio-changing key, and no restore, live get, live set, convert or requestUsbDevice key', () => {
    expectTypeOf<'write'>().toExtend<keyof RigpackApi>();
    expectTypeOf<RigpackApi['write']>().toEqualTypeOf<typeof Rigpack.write | undefined>();
    expectTypeOf<'restore'>().not.toExtend<keyof RigpackApi>();
    expectTypeOf<'liveGet'>().not.toExtend<keyof RigpackApi>();
    expectTypeOf<'liveSet'>().not.toExtend<keyof RigpackApi>();
    expectTypeOf<'convert'>().not.toExtend<keyof RigpackApi>();
    expectTypeOf<'requestUsbDevice'>().not.toExtend<keyof RigpackApi>();
    expectTypeOf<'read'>().toExtend<keyof RigpackApi>();
    const api = fakeApi();
    expect(Object.keys(api).sort()).toEqual(
      [
        'build', 'calls', 'channelLists', 'channelsAdd', 'channelsDelete', 'channelsDuplicate', 'channelsGet', 'channelsMove', 'channelsSet',
        'channelsSetMany', 'check', 'detect', 'diff', 'documentFromYaml',
        'documentToYaml', 'dump', 'exportDocument', 'identify', 'info', 'radios', 'read', 'regions', 'settingsGet', 'settingsSet',
      ].sort(),
    );
  });

  it('has exactly the members of the neutral Platform', () => {
    expectTypeOf<keyof Platform>().toEqualTypeOf<'openFile' | 'saveFile' | 'requestTransport' | 'backup' | 'requestBackup'>();
    expectTypeOf<keyof SaveRequest>().toEqualTypeOf<'data' | 'suggestedName'>();
    expectTypeOf<keyof OpenedFile>().toEqualTypeOf<'name' | 'bytes'>();
    expect(Object.keys(fakePlatform()).sort()).toEqual(['opens', 'openFile', 'requestTransport', 'requested', 'saveFile', 'saved', 'ways'].sort());
  });
});
