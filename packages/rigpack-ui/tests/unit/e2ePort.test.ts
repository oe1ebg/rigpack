import net from 'node:net';
import { afterEach, describe, expect, it } from 'vitest';
import { e2ePort, PORT_VARIABLE } from '../e2e/port.js';

const servers: net.Server[] = [];
afterEach(() => {
  for (const s of servers.splice(0)) s.close();
});

function hold(port: number): Promise<void> {
  return new Promise((resolve, reject) => {
    const s = net.createServer();
    servers.push(s);
    s.once('error', reject);
    s.listen(port, '127.0.0.1', () => resolve());
  });
}

describe('e2ePort', () => {
  it.each(['1024', '40123', '65535'])('returns %s from the variable', (v) => {
    expect(e2ePort({ [PORT_VARIABLE]: v })).toBe(Number(v));
  });

  it.each(['abc', '12.5', '80', '1023', '65536', '0', '-1', '', ' ', '1e4'])('refuses %j and names variable and value', (v) => {
    expect(() => e2ePort({ [PORT_VARIABLE]: v })).toThrow(PORT_VARIABLE);
    expect(() => e2ePort({ [PORT_VARIABLE]: v })).toThrow(JSON.stringify(v));
  });

  it('finds a free port that can be bound when the variable is unset', async () => {
    const port = e2ePort({});
    expect(Number.isInteger(port)).toBe(true);
    expect(port).toBeGreaterThanOrEqual(1024);
    expect(port).toBeLessThanOrEqual(65535);
    await hold(port);
  });

  it('returns a different port while the first is held', async () => {
    const first = e2ePort({});
    await hold(first);
    expect(e2ePort({})).not.toBe(first);
  });
});
