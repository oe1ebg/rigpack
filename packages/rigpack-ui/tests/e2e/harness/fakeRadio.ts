// The opt-in fake radio of the harness page (SPEC R15, R16): the radio functions of the browser form of rigpack-js over the test
// module's fake radios (the git-ignored `wasm-pkg-test` of `pnpm -r build`), an in-memory granted folder for the backup and a
// transport that replays the recorded sessions of one conformance scenario. Loaded only by `?radio=fake`; the default page never
// reaches this file. This is test code only: no real radio, no port, no file system.
import { TransportFailure } from 'rigpack-js';
import type { BackupOption, Control, FailureReason, MappedRequest, RadioInfo, RadioLink, Transport, WriteOptions } from 'rigpack-js';
import { radioApi } from '../../../../rigpack-js/dist/radio/api.js';
import type { RadioModule } from '../../../../rigpack-js/dist/radio/api.js';
import type { DirectoryHandleLike } from '../../../../rigpack-js/dist/radio/backup.js';
import { takeFrame } from '../../../../rigpack-js/dist/radio/frame.js';
import type { SendFrame } from '../../../../rigpack-js/dist/radio/frame.js';
import init, * as testModule from '../../../../rigpack-js/wasm-pkg-test/rigpack_wasm.js';

await init();

type Reply = { ok: boolean; reason?: FailureReason; message?: string; bytes?: Uint8Array };
type Sent = { path: string };

function check(r: Reply, operation: string): Reply {
  if (!r.ok) throw new TransportFailure(r.reason ?? 'io', r.message ?? 'failed', operation);
  return r;
}

/** What the test sees of the fake radio and the folder. */
export interface RadioLog {
  opens: number;
  /** The path (read or write) of each frame sent, in order. */
  sent: string[];
  /** The files in the granted folder when the first write-path frame was sent; `null` when none was sent. */
  filesAtFirstWrite: string[] | null;
  folderFiles: string[];
  /** Each call of the write function: whether it was live, the digest it carried, and the digest of its result. */
  writes: Array<{ live: boolean; expectedPlan: string | null; planDigest: string | null }>;
}

class FakeTransport implements Transport {
  #receive = 64;
  filesAtFirstWrite: string[] | null = null;
  constructor(
    readonly kind: 'stream' | 'packet',
    readonly fake: testModule.FakeRadio,
    private readonly files: () => string[],
  ) {}
  open(_link: RadioLink, receive: number | null): Promise<void> {
    if (receive !== null) this.#receive = receive;
    check(this.fake.open() as Reply, 'open');
    return Promise.resolve();
  }
  send(frame: SendFrame): Promise<void> {
    check(this.fake.send(takeFrame(frame)) as Reply, 'write');
    if (this.filesAtFirstWrite === null && (this.fake.sent() as Sent[]).at(-1)?.path === 'write') this.filesAtFirstWrite = this.files();
    return Promise.resolve();
  }
  receive(deadline: number): Promise<Uint8Array> {
    const r = check(this.fake.recv(deadline, this.kind === 'packet' ? this.#receive : undefined) as Reply, 'read');
    return Promise.resolve(r.bytes ?? new Uint8Array(0));
  }
  now(): number {
    return this.fake.now();
  }
  apply(control: Control): Promise<void> {
    check((control.kind === 'reset' ? this.fake.reset() : this.fake.apply(control)) as Reply, 'control');
    return Promise.resolve();
  }
  vendorRequests(): MappedRequest[] {
    return [];
  }
  vendor(): Promise<Uint8Array> {
    return Promise.reject(new TransportFailure('unsupported', 'no vendor requests on a fake', 'vendor'));
  }
  close(): Promise<void> {
    return Promise.resolve();
  }
}

/** A folder the user "granted", held in memory. */
function memoryFolder(files: Map<string, Uint8Array>): DirectoryHandleLike {
  return {
    kind: 'directory',
    name: 'granted-folder',
    queryPermission: () => Promise.resolve('granted'),
    getFileHandle: (name, options) => {
      if (!files.has(name) && options?.create !== true) return Promise.reject(new DOMException('no such file', 'NotFoundError'));
      return Promise.resolve({
        getFile: () => Promise.resolve({ arrayBuffer: () => Promise.resolve((files.get(name) ?? new Uint8Array(0)).slice().buffer) }),
        createWritable: () => {
          let data = new Uint8Array(0);
          return Promise.resolve({
            // method shorthand, as the folder handle of the browser has it
            write(chunk: Uint8Array) {
              data = chunk.slice();
              return Promise.resolve();
            },
            close() {
              files.set(name, data);
              return Promise.resolve();
            },
          });
        },
      });
    },
    removeEntry: (name) => {
      files.delete(name);
      return Promise.resolve();
    },
  };
}

export interface FakeRadioHarness {
  radios: ReturnType<typeof radioApi>['radios'];
  identify: ReturnType<typeof radioApi>['identify'];
  read: ReturnType<typeof radioApi>['read'];
  writeImage: (options: WriteOptions) => ReturnType<ReturnType<typeof radioApi>['write']>;
  requestTransport: (radio: RadioInfo) => Promise<Transport | null>;
  requestBackup: () => Promise<BackupOption | null>;
  /** Arm the fake radio with the recorded sessions of a scenario; the next transport request hands it out. */
  arm(kind: 'stream' | 'packet', sessions: unknown[]): void;
  log(): RadioLog;
}

export function createFakeRadio(): FakeRadioHarness {
  const radio = radioApi(testModule as unknown as RadioModule);
  const files = new Map<string, Uint8Array>();
  const names = (): string[] => [...files.keys()].sort();
  const writes: RadioLog['writes'] = [];
  let transport: FakeTransport | null = null;
  let armed: FakeTransport | null = null;
  return {
    radios: radio.radios,
    identify: radio.identify,
    read: radio.read,
    writeImage: async (options) => {
      const entry = { live: options.live === true, expectedPlan: options.expectedPlan ?? null, planDigest: null as string | null };
      writes.push(entry);
      const result = await radio['write'](options);
      entry.planDigest = (result as unknown as { plan_digest?: string }).plan_digest ?? null;
      return result;
    },
    requestTransport: () => {
      transport = armed;
      armed = null;
      return Promise.resolve(transport);
    },
    requestBackup: () => Promise.resolve({ handle: memoryFolder(files) }),
    arm: (kind, sessions) => {
      armed = new FakeTransport(kind, kind === 'stream' ? testModule.FakeRadio.stream(sessions) : testModule.FakeRadio.packet(sessions), names);
    },
    log: () => ({
      opens: transport?.fake.opens() ?? 0,
      sent: ((transport?.fake.sent() ?? []) as Sent[]).map((s) => s.path),
      filesAtFirstWrite: transport?.filesAtFirstWrite ?? null,
      folderFiles: names(),
      writes: [...writes],
    }),
  };
}
