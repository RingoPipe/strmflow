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
      `Avoid hardcoded "${token}". Use semantic surface tokens (bg-surface-canvas, bg-surface-sidebar, bg-surface-card, bg-surface-subtle, bg-surface-elevated, or surface-card / surface-elevated) instead.`,
  },
  {
    regex: /\bdark:(?:(?:[a-z-]+|data-\[[^\]]+\]):)*bg-[a-z]+-950(?:\/\d+)?\b/g,
    message: (token) =>
      `Avoid hardcoded dark 950 surface "${token}". Use semantic surface tokens (bg-surface-danger, bg-surface-warning, bg-surface-success, bg-surface-info, bg-surface-scrim, or bg-surface-*) instead.`,
  },
  {
    regex: /\bdark:(?:[a-z-]+:)*text-zinc-50\b/g,
    message: (token) =>
      `Avoid blinding near-white "${token}". Use the semantic ink token "text-ink-primary" instead.`,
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
  {
    regex:
      /\bdark:(?:(?:[a-z-]+|data-\[[^\]]+\]|group-hover(?:\/[a-z-]+)?):)*border-zinc-\d+(?:\/\d+)?\b/g,
    message: (token) =>
      `Avoid hardcoded "${token}". Use semantic border tokens (border-border-default, border-border-subtle, border-border-strong, or border-control-border) instead.`,
  },
  {
    regex:
      /\bdark:(?:(?:[a-z-]+|data-\[[^\]]+\]|group-hover(?:\/[a-z-]+)?):)*divide-zinc-\d+(?:\/\d+)?\b/g,
    message: (token) =>
      `Avoid hardcoded "${token}". Use the semantic divider token "divide-border-subtle" (or ".sf-tbody" on data tables) instead.`,
  },
  {
    regex:
      /\bdark:(?:(?:[a-z-]+|data-\[[^\]]+\]|group-hover(?:\/[a-z-]+)?):)*bg-zinc-800(?:\/\d+)?\b/g,
    message: (token) =>
      `Avoid hardcoded "${token}". Use semantic surface tokens (bg-surface-subtle, bg-surface-elevated, bg-surface-tooltip, or hover:bg-surface-subtle / dark:hover:bg-white/[0.08]) instead.`,
  },
  {
    regex: /(?<![a-zA-Z0-9:-])(?:[a-z-]+:)*bg-black\/\d+\b/g,
    message: (token) =>
      `Avoid hardcoded scrim "${token}". Use semantic "bg-surface-scrim/45 dark:bg-surface-scrim/65" (or "bg-surface-scrim/*") instead.`,
  },
  {
    regex:
      /(?<![a-zA-Z0-9:-])(?:[a-z-]+:)*shadow-(?:red|emerald|amber|blue|rose|green|indigo|sky|violet)-\d+(?:\/\d+)?\b/g,
    message: (token) =>
      `Avoid colored drop shadow "${token}". Keep buttons and controls 100% pure-flat with zero colored shadows.`,
  },
];

const FORBIDDEN_LOW_CONTRAST_STATUS_TEXT_CHECKS = [
  {
    regex: /(?<![a-zA-Z0-9:-])text-emerald-600(?:\/\d+)?\b/g,
    replacement: 'text-ink-success',
  },
  {
    regex: /(?<![a-zA-Z0-9:-])text-amber-600(?:\/\d+)?\b/g,
    replacement: 'text-ink-warning',
  },
  {
    regex: /(?<![a-zA-Z0-9:-])text-red-(?:500|600)(?:\/\d+)?\b/g,
    replacement: 'text-ink-danger',
  },
  {
    regex: /(?<![a-zA-Z0-9:-])text-blue-600(?:\/\d+)?\b/g,
    replacement: 'text-ink-info',
  },
];

function getJsxTagName(openingElement) {
  if (!openingElement || !openingElement.name) return null;
  if (openingElement.name.type === 'JSXIdentifier') {
    return openingElement.name.name;
  }
  return null;
}

function isIconJsxElement(jsxElement) {
  if (!jsxElement || jsxElement.type !== 'JSXElement') return false;
  const tagName = getJsxTagName(jsxElement.openingElement);
  if (!tagName) return false;
  if (tagName === 'svg') return true;
  return Boolean(jsxElement.openingElement.selfClosing && /^[A-Z]/.test(tagName));
}

function isIconOnlyExpression(expr) {
  if (!expr) return false;
  if (expr.type === 'JSXElement') {
    return isIconJsxElement(expr) || isIconOnlyContainer(expr);
  }
  if (expr.type === 'ConditionalExpression') {
    return isIconOnlyExpression(expr.consequent) && isIconOnlyExpression(expr.alternate);
  }
  if (expr.type === 'LogicalExpression') {
    return isIconOnlyExpression(expr.right);
  }
  if (expr.type === 'Literal') {
    return expr.value === null || expr.value === false;
  }
  return false;
}

function isIconOnlyContainer(jsxElement) {
  if (!jsxElement || jsxElement.type !== 'JSXElement') return false;
  let hasIconChild = false;
  for (const child of jsxElement.children || []) {
    if (child.type === 'JSXText') {
      if (child.value.trim() !== '') return false;
      continue;
    }
    if (child.type === 'JSXElement') {
      if (!isIconJsxElement(child) && !isIconOnlyContainer(child)) return false;
      hasIconChild = true;
      continue;
    }
    if (child.type === 'JSXExpressionContainer') {
      if (child.expression.type === 'JSXEmptyExpression') continue;
      if (!isIconOnlyExpression(child.expression)) return false;
      hasIconChild = true;
      continue;
    }
    return false;
  }
  return hasIconChild;
}

function isExemptFromLowContrastTextCheck(node) {
  let current = node.parent;
  while (current) {
    if (current.type === 'JSXAttribute') {
      if (current.name?.type !== 'JSXIdentifier' || current.name.name !== 'className') {
        return false;
      }
      const opening = current.parent;
      if (!opening || opening.type !== 'JSXOpeningElement') return false;
      const tagName = getJsxTagName(opening);
      if (tagName === 'input' || tagName === 'svg') return true;
      if (opening.selfClosing && tagName && /^[A-Z]/.test(tagName)) return true;
      if (opening.parent?.type === 'JSXElement' && isIconOnlyContainer(opening.parent)) {
        return true;
      }
      return false;
    }
    if (
      current.type === 'VariableDeclarator' ||
      current.type === 'FunctionDeclaration' ||
      current.type === 'ArrowFunctionExpression' ||
      current.type === 'Program'
    ) {
      return false;
    }
    current = current.parent;
  }
  return false;
}

const INDICATOR_BAR_COMPONENTS = new Set(['ProgressBar', 'CapsuleBar']);

const FORBIDDEN_INDICATOR_FILL_CHECKS = [
  {
    regex: /(?<![a-zA-Z0-9:-])bg-emerald-500(?:\/\d+)?\b/g,
    replacement: 'tone="good" or bg-indicator-good',
  },
  {
    regex: /(?<![a-zA-Z0-9:-])bg-amber-500(?:\/\d+)?\b/g,
    replacement: 'tone="warn" or bg-indicator-warn',
  },
];

const ROUNDED_FULL_REGEX = /\brounded-full\b/;

function collectStaticTextFragments(node, parts) {
  if (!node) return;
  if (node.type === 'Literal' && typeof node.value === 'string') {
    parts.push(node.value);
    return;
  }
  if (node.type === 'TemplateLiteral') {
    for (const quasi of node.quasis || []) {
      if (typeof quasi.value?.raw === 'string') {
        parts.push(quasi.value.raw);
      }
    }
    for (const expr of node.expressions || []) {
      collectStaticTextFragments(expr, parts);
    }
    return;
  }
  if (node.type === 'JSXExpressionContainer') {
    collectStaticTextFragments(node.expression, parts);
    return;
  }
  if (node.type === 'ConditionalExpression') {
    collectStaticTextFragments(node.consequent, parts);
    collectStaticTextFragments(node.alternate, parts);
    return;
  }
  if (node.type === 'LogicalExpression' || node.type === 'BinaryExpression') {
    collectStaticTextFragments(node.left, parts);
    collectStaticTextFragments(node.right, parts);
    return;
  }
  if (node.type === 'CallExpression') {
    for (const arg of node.arguments || []) {
      collectStaticTextFragments(arg, parts);
    }
    return;
  }
  if (node.type === 'ArrayExpression') {
    for (const elem of node.elements || []) {
      collectStaticTextFragments(elem, parts);
    }
  }
}

function isInsideRoundedFullIndicatorClassName(node) {
  let current = node.parent;
  while (current) {
    if (current.type === 'JSXAttribute') {
      if (current.name?.type !== 'JSXIdentifier' || current.name.name !== 'className') {
        return false;
      }
      const parts = [];
      collectStaticTextFragments(current.value, parts);
      return parts.some((part) => ROUNDED_FULL_REGEX.test(part));
    }
    if (
      current.type === 'VariableDeclarator' ||
      current.type === 'FunctionDeclaration' ||
      current.type === 'ArrowFunctionExpression' ||
      current.type === 'Program'
    ) {
      return false;
    }
    current = current.parent;
  }
  return false;
}

function isInsideIndicatorBarProp(node) {
  let current = node.parent;
  while (current) {
    if (current.type === 'JSXAttribute') {
      const opening = current.parent;
      if (!opening || opening.type !== 'JSXOpeningElement') return false;
      const tagName = getJsxTagName(opening);
      return Boolean(tagName && INDICATOR_BAR_COMPONENTS.has(tagName));
    }
    if (
      current.type === 'VariableDeclarator' ||
      current.type === 'FunctionDeclaration' ||
      current.type === 'ArrowFunctionExpression' ||
      current.type === 'Program'
    ) {
      return false;
    }
    current = current.parent;
  }
  return false;
}

const MENU_ITEM_COMPONENTS = new Set([
  'PopoverMenuItem',
  'DropdownMenu.Item',
  'DropdownMenu.SubTrigger',
]);

const FORBIDDEN_MENUITEM_OUTLINE_NONE_REGEX =
  /(?<![a-zA-Z0-9:-])(?:(?:focus|focus-visible):)?outline-none\b/g;

function getJsxFullTagName(openingElement) {
  if (!openingElement || !openingElement.name) return null;
  if (openingElement.name.type === 'JSXIdentifier') {
    return openingElement.name.name;
  }
  if (
    openingElement.name.type === 'JSXMemberExpression' &&
    openingElement.name.object?.type === 'JSXIdentifier' &&
    openingElement.name.property?.type === 'JSXIdentifier'
  ) {
    return `${openingElement.name.object.name}.${openingElement.name.property.name}`;
  }
  return null;
}

function getStaticJsxAttrString(attr) {
  if (!attr || !attr.value) return null;
  if (attr.value.type === 'Literal' && typeof attr.value.value === 'string') {
    return attr.value.value;
  }
  if (attr.value.type === 'JSXExpressionContainer') {
    const expr = attr.value.expression;
    if (expr.type === 'Literal' && typeof expr.value === 'string') {
      return expr.value;
    }
    if (expr.type === 'TemplateLiteral' && expr.expressions.length === 0) {
      return expr.quasis[0]?.value?.cooked ?? null;
    }
  }
  return null;
}

function isMenuItemOpeningElement(openingElement) {
  if (!openingElement || openingElement.type !== 'JSXOpeningElement') return false;
  const fullName = getJsxFullTagName(openingElement);
  if (fullName && MENU_ITEM_COMPONENTS.has(fullName)) {
    return true;
  }
  for (const attr of openingElement.attributes || []) {
    if (
      attr.type === 'JSXAttribute' &&
      attr.name?.type === 'JSXIdentifier' &&
      attr.name.name === 'role' &&
      getStaticJsxAttrString(attr) === 'menuitem'
    ) {
      return true;
    }
  }
  return false;
}

function isInsideMenuItemClassName(node) {
  let current = node.parent;
  while (current) {
    if (current.type === 'JSXAttribute') {
      if (current.name?.type !== 'JSXIdentifier' || current.name.name !== 'className') {
        return false;
      }
      return isMenuItemOpeningElement(current.parent);
    }
    if (
      current.type === 'VariableDeclarator' ||
      current.type === 'FunctionDeclaration' ||
      current.type === 'ArrowFunctionExpression' ||
      current.type === 'Program'
    ) {
      return false;
    }
    current = current.parent;
  }
  return false;
}

const FORM_CONTROL_COMPONENTS = new Set([
  'input',
  'select',
  'textarea',
  'FieldInput',
  'FieldSelect',
  'FieldTextarea',
  'FilterSelect',
  'SearchField',
]);

const FORM_CONTROL_CLASS_PROPS = new Set(['className', 'inputClassName']);

const FORBIDDEN_FORM_CONTROL_BORDER_CHECKS = [
  {
    regex: /(?<![a-zA-Z0-9:-])(?:[a-z-]+:)*border-border-default(?:\/\d+)?\b/g,
    replacement: 'border-control-border',
  },
  {
    regex: /(?<![a-zA-Z0-9:-])(?:[a-z-]+:)*border-border-subtle(?:\/\d+)?\b/g,
    replacement: 'border-control-border',
  },
  {
    regex: /(?<![a-zA-Z0-9:-])(?:[a-z-]+:)*hover:border-border-strong(?:\/\d+)?\b/g,
    replacement: 'hover:border-control-border-hover',
  },
];

function isInsideFormControlClassProp(node) {
  let current = node.parent;
  while (current) {
    if (current.type === 'JSXAttribute') {
      if (
        current.name?.type !== 'JSXIdentifier' ||
        !FORM_CONTROL_CLASS_PROPS.has(current.name.name)
      ) {
        return false;
      }
      const opening = current.parent;
      if (!opening || opening.type !== 'JSXOpeningElement') return false;
      const tagName = getJsxTagName(opening);
      return Boolean(tagName && FORM_CONTROL_COMPONENTS.has(tagName));
    }
    if (
      current.type === 'VariableDeclarator' ||
      current.type === 'FunctionDeclaration' ||
      current.type === 'ArrowFunctionExpression' ||
      current.type === 'Program'
    ) {
      return false;
    }
    current = current.parent;
  }
  return false;
}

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
    'no-low-contrast-status-text': {
      meta: {
        type: 'problem',
        docs: {
          description:
            'Disallow raw low-contrast Tailwind status text utilities (text-emerald-600, text-amber-600, text-red-500, text-red-600, text-blue-600) in favor of WCAG 2.2 AA semantic text-ink-* tokens',
        },
        schema: [],
      },
      create(context) {
        function checkText(node, text) {
          if (isExemptFromLowContrastTextCheck(node)) return;
          for (const check of FORBIDDEN_LOW_CONTRAST_STATUS_TEXT_CHECKS) {
            check.regex.lastIndex = 0;
            let match;
            while ((match = check.regex.exec(text)) !== null) {
              context.report({
                node,
                message: `Avoid raw low-contrast status text utility "${match[0]}". Use semantic "${check.replacement}" instead.`,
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
    'no-low-contrast-indicator-fill': {
      meta: {
        type: 'problem',
        docs: {
          description:
            'Disallow raw bg-emerald-500 and bg-amber-500 fill overrides on ProgressBar, CapsuleBar, and rounded-full indicator dots in favor of semantic tone props or bg-indicator-* tokens',
        },
        schema: [],
      },
      create(context) {
        function checkText(node, text) {
          const inBarProp = isInsideIndicatorBarProp(node);
          const inRoundedFullDot = !inBarProp && isInsideRoundedFullIndicatorClassName(node);
          if (!inBarProp && !inRoundedFullDot) return;
          for (const check of FORBIDDEN_INDICATOR_FILL_CHECKS) {
            check.regex.lastIndex = 0;
            let match;
            while ((match = check.regex.exec(text)) !== null) {
              context.report({
                node,
                message: inBarProp
                  ? `Avoid raw low-contrast indicator fill "${match[0]}" on ProgressBar/CapsuleBar. Use ${check.replacement} instead.`
                  : `Avoid raw low-contrast indicator dot fill "${match[0]}" on rounded-full indicators. Use ${check.replacement} instead.`,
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
    'no-menuitem-outline-none': {
      meta: {
        type: 'problem',
        docs: {
          description:
            'Disallow outline-none or focus:outline-none on menu items so keyboard focus indicators remain visible per WCAG 2.2 SC 2.4.7',
        },
        schema: [],
      },
      create(context) {
        function checkText(node, text) {
          if (!isInsideMenuItemClassName(node)) return;
          FORBIDDEN_MENUITEM_OUTLINE_NONE_REGEX.lastIndex = 0;
          let match;
          while ((match = FORBIDDEN_MENUITEM_OUTLINE_NONE_REGEX.exec(text)) !== null) {
            context.report({
              node,
              message: `Avoid "${match[0]}" on menu items. Preserve the global :focus-visible outline and use PopoverMenuItem with focus-visible:outline-offset-[-2px] instead.`,
            });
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
    'no-hairline-form-control-border': {
      meta: {
        type: 'problem',
        docs: {
          description:
            'Disallow hairline border-border-default, border-border-subtle, and hover:border-border-strong on form controls in favor of WCAG 2.2 AA border-control-border and hover:border-control-border-hover tokens',
        },
        schema: [],
      },
      create(context) {
        function checkText(node, text) {
          if (!isInsideFormControlClassProp(node)) return;
          for (const check of FORBIDDEN_FORM_CONTROL_BORDER_CHECKS) {
            check.regex.lastIndex = 0;
            let match;
            while ((match = check.regex.exec(text)) !== null) {
              context.report({
                node,
                message: `Avoid hairline form control border "${match[0]}". Use "${check.replacement}" (border-control-border and hover:border-control-border-hover) instead.`,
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

const ROOT_TYPES_IMPORT_MESSAGE =
  "Root 'src/types.ts' barrel was removed. Import directly from 'src/types/<domain>' instead.";
const UI_PRIMITIVES_IMPORT_MESSAGE =
  "Root 'UiPrimitives' barrel was removed. Import directly from 'src/components/ui/<primitive>' (or 'src/components/ui/styles') instead.";

function createRestrictedBarrelImportsRule(rootTypesPaths = []) {
  const paths = rootTypesPaths.map((name) => ({
    name,
    message: ROOT_TYPES_IMPORT_MESSAGE,
  }));
  return [
    'error',
    {
      ...(paths.length > 0 ? { paths } : {}),
      patterns: [
        {
          regex: '(?:^|/)src/types(?:\\.ts)?$',
          message: ROOT_TYPES_IMPORT_MESSAGE,
        },
        {
          regex: '(?:^|/)UiPrimitives(?:\\.(?:ts|tsx))?$',
          message: UI_PRIMITIVES_IMPORT_MESSAGE,
        },
      ],
    },
  ];
}

const ROOT_TYPES_DEPTH_OVERRIDES = [0, 1, 2, 3, 4, 5].map((depth) => {
  const prefix = depth === 0 ? '.' : Array(depth).fill('..').join('/');
  const glob =
    depth === 0 ? 'src/*.{ts,tsx}' : `src/${Array(depth).fill('*').join('/')}/*.{ts,tsx}`;
  return {
    files: [glob],
    rules: {
      'no-restricted-imports': createRestrictedBarrelImportsRule([
        `${prefix}/types`,
        `${prefix}/types.ts`,
      ]),
    },
  };
});

export default tseslint.config(
  { ignores: ['dist', 'node_modules', 'coverage', 'playwright-report', 'test-results'] },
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
      'no-restricted-imports': createRestrictedBarrelImportsRule(),
      '@typescript-eslint/no-unused-vars': [
        'error',
        {
          argsIgnorePattern: '^_',
          varsIgnorePattern: '^_',
          caughtErrorsIgnorePattern: '^_',
        },
      ],
      'react-refresh/only-export-components': ['warn', { allowConstantExport: true }],
    },
  },
  ...ROOT_TYPES_DEPTH_OVERRIDES,
  {
    files: ['src/components/**/*.tsx'],
    ignores: ['src/components/**/*.test.tsx'],
    rules: {
      'strmflow-tokens/no-low-contrast-status-text': 'error',
      'strmflow-tokens/no-low-contrast-indicator-fill': 'error',
      'strmflow-tokens/no-menuitem-outline-none': 'error',
      'strmflow-tokens/no-hairline-form-control-border': 'error',
    },
  },
  {
    extends: [js.configs.recommended, ...tseslint.configs.recommended],
    files: ['e2e/**/*.ts'],
    languageOptions: {
      ecmaVersion: 2020,
      globals: {
        ...globals.node,
        ...globals.browser,
      },
    },
    rules: {
      'no-restricted-imports': createRestrictedBarrelImportsRule(),
      '@typescript-eslint/no-unused-vars': [
        'error',
        {
          argsIgnorePattern: '^_',
          varsIgnorePattern: '^_',
          caughtErrorsIgnorePattern: '^_',
        },
      ],
    },
  },
  {
    extends: [js.configs.recommended, ...tseslint.configs.recommended],
    files: [
      'playwright.config.ts',
      'vite.config.ts',
      'vitest.config.ts',
      'eslint.config.js',
      'postcss.config.js',
      'tailwind.config.js',
      'scripts/**/*.mjs',
    ],
    languageOptions: {
      ecmaVersion: 2020,
      globals: globals.node,
    },
    rules: {
      '@typescript-eslint/no-unused-vars': [
        'error',
        {
          argsIgnorePattern: '^_',
          varsIgnorePattern: '^_',
          caughtErrorsIgnorePattern: '^_',
        },
      ],
    },
  },
  eslintConfigPrettier
);
