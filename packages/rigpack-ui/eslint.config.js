import js from '@eslint/js';
import svelte from 'eslint-plugin-svelte';
import tseslint from 'typescript-eslint';

// eslint lints the TypeScript and the Svelte components (eslint-plugin-svelte); svelte-check type-checks the components.
export default tseslint.config(
  { ignores: ['dist/', 'node_modules/', 'coverage/', 'test-results/', 'playwright-report/'] },
  js.configs.recommended,
  ...tseslint.configs.recommended,
  ...svelte.configs['flat/recommended'],
  {
    files: ['**/*.svelte', '**/*.svelte.ts', '**/*.svelte.js'],
    languageOptions: {
      parserOptions: { parser: tseslint.parser },
      // the browser globals that the components use (the package has no `globals` dependency)
      globals: {
        document: 'readonly',
        HTMLElement: 'readonly',
        KeyboardEvent: 'readonly',
        ResizeObserver: 'readonly',
        MutationObserver: 'readonly',
        queueMicrotask: 'readonly',
        CSS: 'readonly',
        Event: 'readonly',
        HTMLInputElement: 'readonly',
        HTMLSelectElement: 'readonly',
        requestAnimationFrame: 'readonly',
      },
    },
  },
  {
    rules: {
      '@typescript-eslint/no-explicit-any': 'error',
      '@typescript-eslint/consistent-type-imports': 'error',
    },
  },
);
