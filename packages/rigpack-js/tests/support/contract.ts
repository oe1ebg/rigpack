// The API contract (spec/dictionary/binding_api.json) read for the tests. This is the only file the unit tier reads below
// spec/; no unit test reads anything below conformance/.
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export interface ContractArg {
  name: string;
  type: string;
  optional?: boolean;
}

export interface ContractFunction {
  status: 'available' | 'planned';
  shells?: string[];
  args: ContractArg[];
}

export interface Contract {
  error_kinds: { name: string }[];
  functions: Record<string, ContractFunction>;
  machines: { members: { name: string }[] };
}

const file = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../../../spec/dictionary/binding_api.json');

export const contract: Contract = JSON.parse(readFileSync(file, 'utf-8')) as Contract;

export const camel = (s: string): string => s.replace(/_([a-z0-9])/g, (_, c: string) => c.toUpperCase());

/** The JavaScript name of a function of the contract (`export` is `exportDocument`). */
export const jsName = (name: string): string => (name === 'export' ? 'exportDocument' : camel(name));

export function functionsWith(status: 'available' | 'planned'): string[] {
  return Object.entries(contract.functions)
    .filter(([, f]) => f.status === status)
    .map(([n]) => jsName(n));
}

/** The available functions that a shell exports: those with that shell in `shells`, or with no `shells` key. */
export function availableFor(shell: string): string[] {
  return Object.entries(contract.functions)
    .filter(([, f]) => f.status === 'available' && (f.shells === undefined || f.shells.includes(shell)))
    .map(([n]) => jsName(n));
}
