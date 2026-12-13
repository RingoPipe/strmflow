import js from '@eslint/js';
import globals from 'globals';
import reactHooks from 'eslint-plugin-react-hooks';
import reactRefresh from 'eslint-plugin-react-refresh';
import tseslint from 'typescript-eslint';
import eslintConfigPrettier from 'eslint-config-prettier';

const FORBIDDEN_DARK_TOKEN_CHECKS = [
  {
    regex: /\bdark:(?:[a-z-]+:)*bg-zinc-900(?:\/\d+)?\b/g,
    message: (token) =>
      `Avoid hardcoded "${token}". Use semantic surface tokens (bg-surface-sidebar, bg-surface-card, bg-surface-subtle, bg-surface-elevated, or surface-card / surface-elevated) instead.`,
  },
  {
    regex: /\bdark:(?:[a-z-]+:)*text-zinc-400(?:\/\d+)?\b/g,
    message: (token) =>
      `Avoid hardcoded "${token}". Use the semantic ink token "text-ink-muted" instead.`,
  },
  {
    regex: /\bdark:(?:[a-z-]+:)*bg-\[#[0-9a-fA-F]{3,8}\](?:\/\d+)?/g,
    message: (token) =>
      `Avoid raw hex dark background "${token}". Use semantic surface tokens (bg-surface-canvas, bg-surface-sidebar, bg-surface-card, bg-surface-subtle, bg-surface-elevated) instead.`,
  },
];

const strmflowTokensPlugin = {
  rules: {
    'no-hardcoded-dark-tokens': {
      meta: {
        type: 'problem',
        docs: {
          description:
            'Disallow hardcoded dark:bg-zinc-900, dark:text-zinc-400, and raw hex dark:bg-[#...] classes in favor of semantic surface and ink tokens',
        },
        schema: [],
      },
      create(context) {
        function checkText(node, text) {
          for (const check of FORBIDDEN_DARK_TOKEN_CHECKS) {
            check.regex.lastIndex = 0;
            let match;
            while ((match = check.regex.exec(text)) !== null) {
              context.report({
                node,
                message: check.message(match[0]),
              });
            }
          }
        }

        return {
          Literal(node) {
            if (typeof node.value === 'string') {
              checkText(node, node.value);
            }
          },
          TemplateElement(node) {
            if (typeof node.value?.raw === 'string') {
              checkText(node, node.value.raw);
            }
          },
        };
      },
    },
  },
};

export default tseslint.config(
  { ignores: ['dist', 'node_modules', 'coverage'] },
  {
    extends: [js.configs.recommended, ...tseslint.configs.recommended],
    files: ['src/**/*.{ts,tsx}'],
    languageOptions: {
      ecmaVersion: 2020,
      globals: globals.browser,
    },
    plugins: {
      'react-hooks': reactHooks,
      'react-refresh': reactRefresh,
      'strmflow-tokens': strmflowTokensPlugin,
    },
    rules: {
      ...reactHooks.configs.recommended.rules,
      'react-hooks/exhaustive-deps': 'error',
      'strmflow-tokens/no-hardcoded-dark-tokens': 'error',
      '@typescript-eslint/no-unused-vars': [
        'error',
        {
          argsIgnorePattern: '^_',
          varsIgnorePattern: '^_',
          caughtErrorsIgnorePattern: '^_',
        },
      ],
      'react-refresh/only-export-components': [
        'warn',
        { allowConstantExport: true },
      ],
    },
  },
  eslintConfigPrettier,
);
