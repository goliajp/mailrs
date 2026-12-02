import eslintJs from '@eslint/js'
import eslintConfigPrettier from 'eslint-config-prettier'
import eslintPluginJsxA11y from 'eslint-plugin-jsx-a11y'
import { configs as pftConfigs } from 'eslint-plugin-perfectionist'
import eslintPluginReact from 'eslint-plugin-react'
import eslintPluginReactHooks from 'eslint-plugin-react-hooks'
import eslintPluginReactRefresh from 'eslint-plugin-react-refresh'
import unusedImports from 'eslint-plugin-unused-imports'
import globals from 'globals'
import eslintTs from 'typescript-eslint'

const listResponseRule = {
  selector: 'CallExpression[callee.name="fetchJson"] > TSTypeParameterInstantiation > TSArrayType',
  message:
    'Do not use fetchJson<T[]>. Use fetchList<T>() from @/lib/api — the backend wraps list responses as {items: T[]} and a bare-array type crashes on .map at runtime.',
}

export default eslintTs.config(
  { ignores: ['dist', 'src/lib/types.openapi.ts'] },

  // base
  eslintJs.configs.recommended,
  ...eslintTs.configs.recommended,
  pftConfigs['recommended-natural'],
  {
    languageOptions: {
      globals: { ...globals.browser, ...globals.es2021 },
      parserOptions: {
        ecmaFeatures: { jsx: true },
        ecmaVersion: 12,
        sourceType: 'module',
      },
    },
    plugins: { 'unused-imports': unusedImports },
    rules: {
      semi: [2, 'never'],
      'no-const-assign': 2,
      'no-console': 0,
      'no-param-reassign': 0,
      'no-shadow': 0,
      'no-unused-expressions': 0,
      'no-unused-vars': 'off',
      'consistent-return': 0,
      indent: 0,
      'comma-dangle': 0,
      'max-len': 0,
      camelcase: 0,
      '@typescript-eslint/no-explicit-any': 0,
      '@typescript-eslint/no-unused-expressions': 0,
      '@typescript-eslint/no-unused-vars': 'off',
      // Every admin list endpoint returns `{items:[...]}`; typing it as
      // a bare array via `fetchJson<T[]>` is a lie and blows up at
      // runtime. Use `fetchList<T>` from `@/lib/api` — it handles both
      // the enveloped and bare shapes and returns `T[]`.
      'no-restricted-syntax': ['error', listResponseRule],
      // Every request goes through `http()` in @/lib/http: a write must carry
      // the session's CSRF token, and a call that forgets it fails only in
      // production, where the check is on.
      'no-restricted-globals': ['error', { message: 'Use http() from @/lib/http.', name: 'fetch' }],
      'unused-imports/no-unused-imports': 'error',
      'unused-imports/no-unused-vars': [
        'error',
        {
          args: 'after-used',
          argsIgnorePattern: '^_',
          vars: 'all',
          varsIgnorePattern: '^_',
        },
      ],
      'perfectionist/sort-imports': [
        'error',
        {
          groups: [
            'side-effect',
            'style',
            'type',
            ['builtin', 'external'],
            ['internal', 'tsconfig-path'],
            ['parent', 'sibling', 'index'],
            'unknown',
          ],
          internalPattern: ['^@/.+'],
          order: 'asc',
          type: 'natural',
        },
      ],
      'perfectionist/sort-interfaces': [
        'error',
        {
          groups: ['member', 'method', 'unknown'],
          order: 'asc',
          partitionByComment: true,
          partitionByNewLine: true,
          type: 'natural',
        },
      ],
      'perfectionist/sort-objects': [
        'error',
        {
          groups: ['property', 'method', 'unknown'],
          order: 'asc',
          partitionByComment: true,
          partitionByNewLine: true,
          type: 'natural',
        },
      ],
    },
  },

  // the one module allowed to call fetch, and tests that stub it
  {
    files: ['src/lib/http.ts', 'src/**/__tests__/**', 'src/test-setup.ts', 'tests/**'],
    rules: { 'no-restricted-globals': 'off' },
  },

  // react
  {
    settings: {
      react: { version: 'detect' },
    },
  },
  {
    plugins: { 'jsx-a11y': eslintPluginJsxA11y },
    rules: {
      'jsx-a11y/anchor-is-valid': 0,
      'jsx-a11y/click-events-have-key-events': 0,
      'jsx-a11y/no-static-element-interactions': 0,
    },
  },
  {
    plugins: { react: eslintPluginReact },
    rules: {
      'react/function-component-definition': 0,
      'react/jsx-curly-brace-presence': 2,
      'react/jsx-curly-newline': 0,
      'react/jsx-filename-extension': 0,
      'react/jsx-one-expression-per-line': 0,
      'react/jsx-props-no-spreading': 0,
      'react/no-array-index-key': 0,
      'react/no-unstable-nested-components': 0,
      'react/prop-types': 0,
      'react/react-in-jsx-scope': 0,
    },
  },
  {
    plugins: { 'react-hooks': eslintPluginReactHooks },
    rules: {
      'react-hooks/exhaustive-deps': 'error',
      'react-hooks/rules-of-hooks': 'error',
    },
  },
  {
    plugins: { 'react-refresh': eslintPluginReactRefresh },
    rules: {
      'react-refresh/only-export-components': ['error', { allowConstantExport: true }],
    },
  },

  // v2.1 §10.5 (2026-07-08) — wire boundary enforcement. `lib/api.ts`
  // is the legacy raw-fetch shim; direct imports of its `postJson` /
  // `fetchJson` / `fetchList` / `putJson` / `deleteJson` from anywhere
  // outside `wire/` re-open the "raw JSON in, no schema, silent shape
  // drift" hole the wire boundary exists to close. New callers must
  // add or reuse a `wire/endpoints/<domain>.ts` adapter.
  {
    files: ['src/**/*.{ts,tsx}'],
    ignores: ['src/wire/**', 'src/lib/api.ts', 'src/lib/__tests__/**'],
    rules: {
      'no-restricted-imports': [
        'error',
        {
          paths: [
            {
              importNames: ['postJson', 'putJson', 'deleteJson', 'fetchJson', 'fetchList'],
              message:
                'v2.1 wire boundary: use `wire/endpoints/<domain>` adapters instead of raw `lib/api.ts` helpers. Every network call must Zod-validate the response.',
              name: '@/lib/api',
            },
          ],
        },
      ],
    },
  },

  // zod is configured once, in `lib/zod.ts`, before any schema exists;
  // a schema built from the package directly can run before that
  {
    files: ['src/**/*.{ts,tsx}'],
    ignores: ['src/lib/zod.ts'],
    rules: {
      '@typescript-eslint/no-restricted-imports': [
        'error',
        {
          paths: [
            {
              allowTypeImports: true,
              message: "import { z } from '@/lib/zod', which configures zod first",
              name: 'zod',
            },
          ],
        },
      ],
    },
  },

  {
    files: ['src/pages/**/*.tsx'],
    ignores: ['**/__tests__/**', '**/*.test.tsx'],
    rules: {
      'no-restricted-syntax': [
        'error',
        listResponseRule,
        {
          selector: 'JSXAttribute[name.name="style"]',
          message: 'Keep presentation in the shared component.',
        },
        {
          selector:
            'JSXOpeningElement[name.name=/^(a|Link|NavLink)$/] > JSXAttribute[name.name="className"]',
          message: 'Use a shared link component.',
        },
        {
          selector:
            'JSXOpeningElement[name.name=/(Button|Field|Input|Select|Panel|Card|Link)$/] > JSXAttribute[name.name="className"] > Literal[value=/(bg-|rounded|border-|shadow|hover:|focus:)/]',
          message:
            'Select a control variant. Keep colours, borders and interaction states in the component.',
        },
        {
          selector: 'JSXOpeningElement[name.name=/^(button|input|select|textarea|table)$/]',
          message:
            'Use a shared control from components/ui, GDS or the feature component that owns this interaction.',
        },
      ],
    },
  },

  {
    files: ['src/components/**/*.tsx', 'src/layouts/**/*.tsx'],
    ignores: ['src/components/ui/**', '**/__tests__/**', '**/*.test.tsx'],
    rules: {
      'no-restricted-syntax': [
        'error',
        listResponseRule,
        {
          selector:
            'JSXOpeningElement[name.name=/^(a|Link|NavLink|button|input|select|textarea)$/]',
          message: 'Use a shared control so focus, selection and hit areas stay consistent.',
        },
        {
          selector:
            'JSXOpeningElement[name.name=/^(ActionButton|ActionLink|TextLink|AppNavLink|TextField|TextAreaField|SelectField)$/] > JSXAttribute[name.name="className"] > Literal[value=/(bg-|rounded|shadow-|hover:|focus-visible:)/]',
          message: 'Choose a shared variant for the appearance and interaction state.',
        },
      ],
    },
  },

  // prettier must be last
  eslintConfigPrettier
)
