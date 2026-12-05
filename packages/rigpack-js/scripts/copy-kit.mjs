// The `prepare` build's copy of what an installed package needs from the repository: the kit's JSON Schemas (spec/schema/)
// and the binding dictionary (spec/dictionary/binding_api.json), byte for byte, into kit/ of this package (git-ignored,
// listed in `files`). rigpack-gen-types resolves a product's `$ref` to a kit schema against this copy.
import { copyFile, mkdir, readdir, rm } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const repository = path.resolve(root, '..', '..');
const out = path.join(root, 'kit');

await rm(out, { recursive: true, force: true });
await mkdir(path.join(out, 'schema'), { recursive: true });
const schemaDir = path.join(repository, 'spec', 'schema');
for (const name of (await readdir(schemaDir)).filter((n) => n.endsWith('.json')).sort()) {
  await copyFile(path.join(schemaDir, name), path.join(out, 'schema', name));
}
await copyFile(path.join(repository, 'spec', 'dictionary', 'binding_api.json'), path.join(out, 'binding_api.json'));
console.log(`kit schemas and binding dictionary -> ${path.relative(root, out)}/`);
