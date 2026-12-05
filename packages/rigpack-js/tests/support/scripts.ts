// The plain-JS helpers of scripts/ (they have no type declarations), loaded by file URL.
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

export const packageDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');

export async function loadScript<T>(name: string): Promise<T> {
  return (await import(pathToFileURL(path.join(packageDir, 'scripts', name)).href)) as T;
}
