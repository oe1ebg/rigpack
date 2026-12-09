import { execFileSync } from 'node:child_process';

// Port choice of the UI end-to-end tier (SPEC R15): the variable RIGPACK_UI_E2E_PORT when set, else a free local port found
// at call time. Synchronous, because the Playwright config needs the port while it loads.
export const PORT_VARIABLE = 'RIGPACK_UI_E2E_PORT';

const FIND_FREE = `const s=require('node:net').createServer();s.listen(0,'127.0.0.1',()=>{console.log(s.address().port);s.close();});`;

function freePort(): number {
  const out = execFileSync(process.execPath, ['-e', FIND_FREE], { encoding: 'utf8', timeout: 30_000 });
  const port = Number(out.trim());
  if (!Number.isInteger(port) || port < 1024 || port > 65535) {
    throw new Error(`no free local port found (got ${JSON.stringify(out)})`);
  }
  return port;
}

export function e2ePort(env: Record<string, string | undefined> = process.env): number {
  const raw = env[PORT_VARIABLE];
  if (raw === undefined) return freePort();
  const port = /^\d+$/.test(raw) ? Number(raw) : Number.NaN;
  if (!Number.isInteger(port) || port < 1024 || port > 65535) {
    throw new Error(`${PORT_VARIABLE} must be an integer from 1024 to 65535, got ${JSON.stringify(raw)}`);
  }
  return port;
}
