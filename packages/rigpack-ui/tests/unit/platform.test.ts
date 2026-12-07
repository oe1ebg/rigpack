import { describe, expect, expectTypeOf, it } from 'vitest';
import type { OpenedFile, Platform, RigpackApi, SaveRequest } from '../../src/logic/platform.js';
import { fakeApi, fakePlatform } from './support.js';

describe('platform', () => {
  it('has no write, convert or requestUsbDevice key in RigpackApi', () => {
    expectTypeOf<'write'>().not.toExtend<keyof RigpackApi>();
    expectTypeOf<'convert'>().not.toExtend<keyof RigpackApi>();
    expectTypeOf<'requestUsbDevice'>().not.toExtend<keyof RigpackApi>();
    expectTypeOf<'read'>().toExtend<keyof RigpackApi>();
    const api = fakeApi();
    expect(Object.keys(api).sort()).toEqual(
      [
        'build', 'calls', 'channelLists', 'channelsDelete', 'channelsGet', 'channelsSet', 'check', 'detect', 'diff', 'documentFromYaml',
        'documentToYaml', 'dump', 'exportDocument', 'identify', 'info', 'radios', 'read', 'regions', 'settingsGet', 'settingsSet',
      ].sort(),
    );
  });

  it('has exactly the members of the neutral Platform', () => {
    expectTypeOf<keyof Platform>().toEqualTypeOf<'openFile' | 'saveFile' | 'requestTransport' | 'backup'>();
    expectTypeOf<keyof SaveRequest>().toEqualTypeOf<'data' | 'suggestedName'>();
    expectTypeOf<keyof OpenedFile>().toEqualTypeOf<'name' | 'bytes'>();
    expect(Object.keys(fakePlatform()).sort()).toEqual(['opens', 'openFile', 'requestTransport', 'requested', 'saveFile', 'saved', 'ways'].sort());
  });
});
