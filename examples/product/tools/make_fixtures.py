#!/usr/bin/env python3
"""The fixture generator of the example product (SPEC R7.11). Python 3.9+, standard library only.

It writes the product's conformance folder (`conformance/toyexample/` and `conformance/MANIFEST.json`) from its own copy
of the made-up facts of the pack `toyexample`. No Rust code of the product is built or run: the generator runs before
any `cargo build`. The decisions of the gate corpus come from the reference gate twin `tools/protocol_gate.py` of the
kit checkout at the pinned tag. The generator finds that checkout with `cargo metadata` (which compiles nothing) or
from `--kit-root`.

    python3 tools/make_fixtures.py             write conformance/
    python3 tools/make_fixtures.py --check     compare conformance/ with a fresh run; exit 1 on a difference
    python3 tools/make_fixtures.py --kit-root PATH --out DIR
"""

import argparse
import hashlib
import json
import pathlib
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent
PACK = 'toyexample'
RADIO = 'TX-1'
FORMAT = 'ex_plan'
EXT = 'exp'
MAGIC = b'EXP1'
SIZE = 28
HEADER = 12
MODES = {0: 'FM', 1: 'AM'}
VERIFIED = {'TX1A': 'verified', 'TX1B': 'unverified'}
SCHEMA_VERSION = '1.0.0'
SEVERITY = {'value': 'error', 'unknown-model': 'warning', 'unverified-model': 'warning'}


# ---- the kit checkout at the pinned tag

def find_kit_root(explicit):
    """The kit checkout: the option, or the folder that cargo metadata reports for `rigpack-codec`."""
    if explicit:
        root = pathlib.Path(explicit).resolve()
    else:
        out = subprocess.run(['cargo', 'metadata', '--format-version', '1', '--manifest-path',
                              str(ROOT / 'Cargo.toml')], capture_output=True, encoding='utf-8')
        if out.returncode != 0:
            raise SystemExit('cargo metadata failed:\n' + out.stderr.strip())
        manifest = next(p['manifest_path'] for p in json.loads(out.stdout)['packages'] if p['name'] == 'rigpack-codec')
        root = pathlib.Path(manifest).resolve().parent
        while not (root / 'tools' / 'protocol_gate.py').is_file():
            if root.parent == root:
                raise SystemExit('no kit checkout with tools/protocol_gate.py above ' + manifest)
            root = root.parent
    if not (root / 'tools' / 'protocol_gate.py').is_file():
        raise SystemExit('%s holds no tools/protocol_gate.py' % root)
    return root


def load_twin(kit_root):
    sys.path.insert(0, str(kit_root / 'tools'))
    import protocol_gate  # the reference twin of the pinned kit tag decides the gate corpus
    return protocol_gate


# ---- the files

def text(doc):
    return (json.dumps(doc, indent=1, sort_keys=True, ensure_ascii=False) + '\n').encode('utf-8')


def plan(model, version, pin, volume, channels):
    """The bytes of a plan file: 12-byte header (the pin is four BCD digits), four channel records of (freq u16 be,
    mode u8, power u8)."""
    out = MAGIC + model.encode('ascii') + bytes([version]) + bytes.fromhex('%04d' % pin) + bytes([volume])
    for freq, mode, power in channels:
        out += freq.to_bytes(2, 'big') + bytes([mode, power])
    assert len(out) == SIZE
    return out


CHANNELS = [(14600, 0, 1), (43350, 0, 2), (12125, 1, 0), (44600, 0, 3)]
FILES = {
    'plan_a': plan('TX1A', 1, 4660, 5, CHANNELS),
    'plan_b': plan('TX1B', 1, 7, 9, [(14500, 1, 3), (0, 0, 0), (65535, 1, 2), (7000, 0, 1)]),
}
# a mutant: (base, bytes, description, findings as (code, rule, offset, region, path, message))
MUTANTS = {
    'unknown_model': ('plan_a', plan('TX9Z', 1, 4660, 5, CHANNELS), 'the model code is TX9Z',
                      [('unknown-model', 'model_unknown', 4, FORMAT, None, 'model code not listed')]),
    'volume_range': ('plan_a', plan('TX1A', 1, 4660, 12, CHANNELS), 'the volume is 12',
                     [('value', 'field_range', 11, FORMAT + '.header', None, 'volume 12')]),
    'mode_enum': ('plan_a', plan('TX1A', 1, 4660, 5, [CHANNELS[0], (43350, 5, 2)] + CHANNELS[2:]),
                  'the mode of channel 1 is 5',
                  [('value', 'field_enum', 18, FORMAT + '.channels', None, 'mode code 5')]),
}


def document(data):
    model = data[4:8].decode('ascii')
    channels = []
    for i in range(4):
        r = data[HEADER + 4 * i:HEADER + 4 * i + 4]
        mode = int(r[2])
        channels.append({'index': i, 'freq_khz': int.from_bytes(r[0:2], 'big'), 'mode': MODES.get(mode, mode),
                         'power': int(r[3])})
    return {
        'radio': RADIO, 'pack': PACK, 'layout': 'main',
        'source': {'format': FORMAT, 'file': {'size': len(data), 'sha256': hashlib.sha256(data).hexdigest()}},
        'header': {'magic': MAGIC.decode('ascii'), 'model': model, 'version': data[8], 'pin': {'redacted': True},
                   'volume': data[11]},
        'channels': channels,
    }


def finding(code, rule, offset, region, path, message, severity):
    f = {'code': code, 'message': message, 'offset': offset, 'region': region, 'rule': rule, 'severity': severity}
    if path:
        f['path'] = path
    return f


def model_findings(data):
    model = data[4:8].decode('ascii')
    if model in VERIFIED and VERIFIED[model] == 'verified':
        return []
    if model in VERIFIED:
        return [finding('unverified-model', 'model_status', 4, FORMAT, None, 'model code is not verified', 'warning')]
    return [finding('unknown-model', 'model_unknown', 4, FORMAT, None, 'model code not listed', 'warning')]


def report(case, base, data, mutation, extra=()):
    findings = [finding(c, r, o, g, p, m, SEVERITY[c]) for (c, r, o, g, p, m) in extra]
    findings = findings or model_findings(data)
    return {'schema_version': SCHEMA_VERSION, 'case': case, 'base': base, 'format': FORMAT, 'input': 'file',
            'mutation': mutation, 'findings': findings}


def file_set():
    files = {}
    for name, data in FILES.items():
        doc = document(data)
        model = data[4:8].decode('ascii')
        files['files/%s.%s' % (name, EXT)] = data
        files['files/%s.detect.json' % name] = text({
            'format': FORMAT, 'layout': 'main', 'model': model, 'model_status': VERIFIED[model], 'pack': PACK,
            'radio': RADIO, 'size': SIZE})
        files['files/%s.findings.json' % name] = text(report(name, name, data, 'none'))
        plain = {k: v for k, v in doc.items() if k != 'source'}
        plain['source'] = {'format': doc['source']['format']}
        files['files/%s.plain.json' % name] = text(plain)
        files['files/%s.lossless.json' % name] = text(doc)
        files['files/%s.secrets.json' % name] = text({'radio': RADIO, 'secrets': {'header.pin': int(data[9:11].hex())}, 'source': doc['source']})
    for name, (base, data, mutation, extra) in MUTANTS.items():
        files['check/%s.%s' % (name, EXT)] = data
        files['check/%s.findings.json' % name] = text(report(name, base, data, mutation, extra))
    return files


# ---- the gate corpus

SYNC = 0xA5
IDENT, READ, WRITE, BEEP, ERASE = 0x10, 0x11, 0x20, 0x21, 0x30
GATE_SEED = 0x7E57
IMAGE_SIZE = 28
GATE_CONFIGS = [
    {'name': 'read', 'path': 'read', 'opt_ins': [], 'target': None, 'bounds': {'image_length': IMAGE_SIZE}},
    {'name': 'read_without_bound', 'path': 'read', 'opt_ins': [], 'target': None, 'bounds': {}},
    {'name': 'write', 'path': 'write', 'opt_ins': [], 'target': None,
     'bounds': {'image_length': IMAGE_SIZE, 'transfer_length': 16}},
    {'name': 'write_opt_in', 'path': 'write', 'opt_ins': ['tx_beep'], 'target': None,
     'bounds': {'image_length': IMAGE_SIZE, 'transfer_length': 16}},
    {'name': 'write_target', 'path': 'write', 'opt_ins': [], 'target': 'TX1B',
     'bounds': {'image_length': IMAGE_SIZE, 'transfer_length': 16}},
    {'name': 'write_narrow', 'path': 'write', 'opt_ins': [], 'target': 'TX1A',
     'bounds': {'image_length': IMAGE_SIZE, 'transfer_length': 8}},
    {'name': 'write_without_bound', 'path': 'write', 'opt_ins': [], 'target': None, 'bounds': {}},
]
GATE_CLASSES = ('random', 'mutated', 'boundary', 'wrong_mode', 'broken_framing')


class Lcg:
    """A 64-bit linear congruential generator (Knuth's MMIX constants): the same numbers on every Python."""

    def __init__(self, seed):
        self.state = seed

    def next(self, n):
        self.state = (self.state * 6364136223846793005 + 1442695040888963407) % (1 << 64)
        return (self.state >> 33) % n

    def pick(self, seq):
        return seq[self.next(len(seq))]


def seal(payload):
    body = bytes([SYNC, len(payload)]) + bytes(payload)
    return body + bytes([sum(body) & 0xFF])


def message(cmd, address=0, count=0, data=b''):
    return seal(bytes([cmd, address, count]) + data)


def gate_frames():
    rng = Lcg(GATE_SEED)
    out = []
    for _ in range(12):
        out.append(('random', bytes(rng.next(256) for _ in range(1 + rng.next(12)))))
    for _ in range(12):
        out.append(('random', seal(bytes(rng.next(256) for _ in range(rng.next(8))))))
    seeds = [message(IDENT), message(READ, 0, 16), message(READ, 16, 12), message(WRITE, 12, 16, bytes(16)),
             message(BEEP, 1), message(ERASE)]
    for _ in range(30):
        f = bytearray(rng.pick(seeds))
        op, at = rng.next(3), rng.next(len(f))
        if op == 0:
            f[at] = (f[at] + 1 + rng.next(255)) & 0xFF
        elif op == 1:
            del f[at]
        else:
            f.insert(at, rng.next(256))
        out.append(('mutated', bytes(f)))
    for _ in range(30):
        payload = bytearray(rng.pick(seeds)[2:-1])
        payload[rng.next(len(payload))] = rng.next(256)
        out.append(('mutated', seal(payload)))
    out += [('mutated', f) for f in seeds]
    for a, n in ((0, 1), (0, 16), (12, 16), (13, 16), (27, 1), (28, 1), (0, 0), (0, 17), (0, 28), (255, 1)):
        out.append(('boundary', message(READ, a, n)))
    for a, n in ((12, 1), (12, 16), (13, 16), (27, 1), (28, 1), (11, 1), (12, 17), (12, 0), (20, 8), (20, 9)):
        out.append(('boundary', message(WRITE, a, n, bytes(n))))
    out += [('boundary', message(WRITE, 12, 4, bytes(3))), ('boundary', message(WRITE, 12, 4, bytes(5)))]
    out += [('boundary', message(BEEP, a)) for a in (0, 1, 2, 255)]
    out += [('boundary', message(c)) for c in (IDENT, ERASE)]
    out += [('wrong_mode', message(c)) for c in (0x00, 0x0F, 0x12, 0x22, 0x31, 0xA5, 0xFF)]
    out += [('wrong_mode', message(IDENT, 1, 0)), ('wrong_mode', message(IDENT, 0, 1)), ('wrong_mode', message(BEEP, 1, 1))]
    read = message(READ, 0, 16)
    bad_len = bytearray(read)
    bad_len[1] += 1
    broken = [read[:-1] + bytes([read[-1] ^ 1]), read + b'\x00', read[:-1], read[1:], b'', bytes([SYNC]),
              bytes([0x5A]) + read[1:], bytes(bad_len), seal(b''), seal(bytes(2)), seal(bytes(9))]
    out += [('broken_framing', f) for f in broken]
    return out


def gate_corpus(twin, proto):
    gates = [(c['name'], twin.Gate(proto, c['path'], c['opt_ins'], c['target'], c['bounds'])) for c in GATE_CONFIGS]
    cases = []
    for cls, frame in gate_frames():
        for name, gate in gates:
            cases.append({'class': cls, 'config': name, 'frame': frame.hex(), 'twin': gate.check(frame)})
    return {
        'comment': 'Differential gate corpus of the made-up toyexample protocol. Made by tools/make_fixtures.py with a '
                   'fixed seed; the decisions are those of the reference twin tools/protocol_gate.py of the kit '
                   'checkout at the pinned tag, which implements no refinement. The pack registers none, so the Rust '
                   'gate must decide exactly the same.',
        'protocol': 'packs/toyexample/spec/protocol.json',
        'seed': GATE_SEED,
        'classes': list(GATE_CLASSES),
        'configs': GATE_CONFIGS,
        'cases': cases,
    }


# ---- the whole folder

def generate(kit_root):
    twin = load_twin(kit_root)
    proto = json.loads((ROOT / 'packs' / PACK / 'spec' / 'protocol.json').read_text(encoding='utf-8'))
    files = file_set()
    files['gate/corpus.json'] = text(gate_corpus(twin, proto))
    result = {'%s/%s' % (PACK, k): v for k, v in files.items()}
    manifest = {
        'comment': 'Synthetic conformance data of the example product, generated by tools/make_fixtures.py. Every file '
                   'is made up. tools/make_fixtures.py --check regenerates it and compares.',
        'files': {k: {'sha256': hashlib.sha256(v).hexdigest(), 'size': len(v)} for k, v in sorted(result.items())},
    }
    result['MANIFEST.json'] = text(manifest)
    return result


def stored(out):
    return {p.relative_to(out).as_posix(): p.read_bytes() for p in sorted(out.rglob('*')) if p.is_file()}


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    ap.add_argument('--check', action='store_true', help='compare the stored folder with a fresh run')
    ap.add_argument('--kit-root', help='the kit checkout at the pinned tag (default: found with cargo metadata)')
    ap.add_argument('--out', default=str(ROOT / 'conformance'), help='the conformance folder to write or check')
    args = ap.parse_args(argv)
    out = pathlib.Path(args.out)
    fresh = generate(find_kit_root(args.kit_root))
    if args.check:
        have = stored(out) if out.is_dir() else {}
        bad = sorted(k for k in set(fresh) | set(have) if fresh.get(k) != have.get(k))
        old = sorted({k.split('/')[0] for k in have if '/' in k} - {k.split('/')[0] for k in fresh})
        for d in old:
            print('leftover folder %s/ is not made by this generator (renamed pack?): delete it by hand' % (out / d),
                  file=sys.stderr)
        for k in bad:
            print('differs: %s' % k, file=sys.stderr)
        if bad:
            return 1
        print('conformance/ is current (%d files)' % len(fresh))
        return 0
    for k, v in fresh.items():
        path = out / k
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(v)
    print('wrote %d files to %s' % (len(fresh), out))
    return 0


if __name__ == '__main__':
    sys.exit(main())
