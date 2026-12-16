// The design tokens and the style blocks of the shell components (SPEC R15, ADR 0043): every custom property has the kit prefix,
// the six groups exist, scheme and density work by attribute, and a component style block holds no literal colour or font.
import { readFileSync, readdirSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const packageDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const tokens = readFileSync(path.join(packageDir, 'src', 'design', 'tokens.css'), 'utf-8');
const definitions = [...tokens.matchAll(/(--[\w-]+)\s*:/g)].map((m) => m[1] as string);

describe('tokens.css', () => {
  it('defines only --rp- properties, at least one in each of the six groups', () => {
    expect(definitions.length).toBeGreaterThan(20);
    for (const name of definitions) expect(name.startsWith('--rp-')).toBe(true);
    for (const group of ['color', 'text', 'font', 'space', 'radius', 'focus']) {
      expect(definitions.some((n) => n.startsWith(`--rp-${group}`)), group).toBe(true);
    }
  });

  it('has a light default, a dark set by attribute or by the system setting, and a compact density', () => {
    expect(tokens).toMatch(/:root,\s*\[data-rp-scheme='light'\]\s*\{/);
    expect(tokens).toMatch(/@media \(prefers-color-scheme: dark\)\s*\{\s*:root:not\(\[data-rp-scheme\]\)/);
    expect(tokens).toMatch(/\[data-rp-scheme='dark'\]\s*\{/);
    const compact = tokens.slice(tokens.indexOf("[data-rp-density='compact']"));
    const px = (text: string, name: string) => Number(new RegExp(`${name}:\\s*(\\d+)px`).exec(text)?.[1]);
    expect(px(compact, '--rp-space-4')).toBeLessThan(px(tokens, '--rp-space-4'));
    expect(px(compact, '--rp-space-1')).toBeLessThan(px(tokens, '--rp-space-1'));
  });
});

describe('the style blocks of the shell components', () => {
  const dir = path.join(packageDir, 'src', 'shells');
  const styles = readdirSync(dir)
    .filter((f) => f.endsWith('.svelte'))
    .map((f) => ({ f, css: [...readFileSync(path.join(dir, f), 'utf-8').matchAll(/<style[^>]*>([\s\S]*?)<\/style>/g)].map((m) => m[1] as string).join('\n') }));

  it('exist, and hold no literal colour and no literal font family', () => {
    expect(styles.some((s) => s.css !== '')).toBe(true);
    const named = /:\s*[^;{}]*\b(?:white|black|red|green|blue|gr[ae]y|silver|orange|yellow|purple|pink|brown|navy|teal)\b/i;
    for (const { f, css } of styles) {
      expect(css, f).not.toMatch(/#[0-9a-f]{3,8}\b/i);
      expect(css, f).not.toMatch(/\b(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch)\(/i);
      expect(css, f).not.toMatch(named);
      for (const m of css.matchAll(/font-family:\s*([^;]+);/g)) expect(m[1], f).toMatch(/^(?:var\(--rp-|inherit)/);
    }
  });
});

describe('the second theme of the harness', () => {
  const css = readFileSync(path.join(packageDir, 'tests', 'e2e', 'harness', 'second-theme.css'), 'utf-8').replace(/\/\*[\s\S]*?\*\//g, '');

  it('holds only declarations of --rp- custom properties, and no selector names a kit class', () => {
    const open = css.indexOf('{');
    const close = css.lastIndexOf('}');
    const selectors = css.slice(0, open);
    expect(selectors).not.toMatch(/\.[A-Za-z_-]/);
    const declarations = css
      .slice(open + 1, close)
      .split(';')
      .map((d) => d.trim())
      .filter(Boolean);
    expect(declarations.length).toBeGreaterThan(10);
    for (const d of declarations) expect(d, d).toMatch(/^--rp-[\w-]+\s*:/);
    expect(css).not.toMatch(/@font-face|url\(/);
  });

  it('is not part of the package source tree: only the token sheet and the map of the SVAR variables are', () => {
    const names = readdirSync(path.join(packageDir, 'src', 'design'));
    expect(names).toEqual(['svar.css', 'tokens.css']);
  });
});
