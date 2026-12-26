import { ESLint } from 'eslint';
import { describe, expect, it } from 'vitest';

const sharedEslint = new ESLint({
  overrideConfigFile: 'eslint.config.js',
});

async function lintSnippet(
  code: string,
  ruleId = 'strmflow-tokens/no-low-contrast-status-text',
  filePath = 'src/components/SampleStatus.tsx'
) {
  const results = await sharedEslint.lintText(code, { filePath });
  return results[0]?.messages.filter((m) => m.ruleId === ruleId);
}

describe('strmflow-tokens/no-low-contrast-status-text ESLint guardrail', () => {
  it('flags raw low-contrast status text utilities on text elements', async () => {
    const code = `
      export function SampleStatus() {
        return (
          <div>
            <span className="text-xs text-emerald-600">Synced</span>
            <p className="text-[11px] text-amber-600">Warning</p>
            <span className="text-xs text-red-500">Orphan</span>
            <div className="text-xs text-red-600">Error</div>
            <button type="button" className="text-xs text-blue-600">Active</button>
          </div>
        );
      }
    `;
    const messages = await lintSnippet(code);
    expect(messages).toHaveLength(5);
    expect(messages.map((m) => m.message)).toEqual([
      expect.stringContaining('text-ink-success'),
      expect.stringContaining('text-ink-warning'),
      expect.stringContaining('text-ink-danger'),
      expect.stringContaining('text-ink-danger'),
      expect.stringContaining('text-ink-info'),
    ]);
  });

  it('allows semantic ink tokens, decorative SVG icons, and native inputs', async () => {
    const code = `
      import { Check, AlertTriangle } from 'lucide-react';
      export function ValidStatus() {
        return (
          <div>
            <span className="text-xs text-ink-success">Synced</span>
            <span className="text-xs text-ink-warning">Warning</span>
            <span className="text-xs text-ink-danger">Error</span>
            <span className="text-xs text-ink-info">Active</span>
            <Check className="h-3.5 w-3.5 text-emerald-600" />
            <div className="h-9 w-9 flex items-center justify-center text-red-600">
              <AlertTriangle className="h-4 w-4" />
            </div>
            <input type="checkbox" className="rounded text-blue-600" />
          </div>
        );
      }
    `;
    const messages = await lintSnippet(code);
    expect(messages).toHaveLength(0);
  });
  it('flags opacity modifiers, template literals, and mixed icon+text containers while exempting svg elements', async () => {
    const code = `
      import { AlertTriangle } from 'lucide-react';
      export function EdgeStatus({ failed }: { failed: boolean }) {
        return (
          <div>
            <span className="text-xs text-emerald-600/80">Synced</span>
            <span className={\`text-xs \${failed ? 'text-red-500/90' : 'text-ink-muted'}\`}>State</span>
            <div className="flex items-center gap-1 text-red-600">
              <AlertTriangle className="h-4 w-4" />
              Failed
            </div>
            <svg className="h-4 w-4 text-emerald-600" viewBox="0 0 16 16" />
          </div>
        );
      }
    `;
    const messages = await lintSnippet(code);
    expect(messages).toHaveLength(3);
    expect(messages.map((m) => m.message)).toEqual([
      expect.stringContaining('text-ink-success'),
      expect.stringContaining('text-ink-danger'),
      expect.stringContaining('text-ink-danger'),
    ]);
  });
});

describe('strmflow-tokens/no-low-contrast-indicator-fill ESLint guardrail', () => {
  const ruleId = 'strmflow-tokens/no-low-contrast-indicator-fill';

  it('flags raw bg-emerald-500 and bg-amber-500 overrides on ProgressBar and CapsuleBar', async () => {
    const code = `
      import { ProgressBar } from './ui/ProgressBar';
      import { CapsuleBar } from './ui/CapsuleBar';
      export function SampleIndicators({ paused }: { paused: boolean }) {
        return (
          <div>
            <ProgressBar
              label="Sync"
              value={50}
              fillClassName={paused ? 'h-full bg-amber-500' : 'h-full bg-emerald-500'}
              indeterminateClassName={\`h-full w-2/5 \${paused ? 'bg-amber-500/90' : 'bg-emerald-500/80'}\`}
            />
            <CapsuleBar
              className="w-16 bg-emerald-500"
              segments={[{ key: 'g', percent: 100, tone: 'good' }]}
            />
          </div>
        );
      }
    `;
    const messages = await lintSnippet(code, ruleId);
    expect(messages).toHaveLength(5);
    expect(messages.map((m) => m.message)).toEqual([
      expect.stringContaining('bg-indicator-warn'),
      expect.stringContaining('bg-indicator-good'),
      expect.stringContaining('bg-indicator-warn'),
      expect.stringContaining('bg-indicator-good'),
      expect.stringContaining('bg-indicator-good'),
    ]);
  });

  it('flags raw bg-emerald-500 and bg-amber-500 classes on rounded-full indicator dots', async () => {
    const code = `
      export function BadIndicatorDots({ active }: { active: boolean }) {
        return (
          <div>
            <span className="h-2 w-2 rounded-full bg-emerald-500" />
            <span className="h-1.5 w-1.5 rounded-full bg-amber-500" />
            <span className="status-pulse-ring rounded-full bg-emerald-500/50" />
            <span className={\`h-2 w-2 rounded-full \${active ? 'bg-emerald-500' : 'bg-amber-500'}\`} />
          </div>
        );
      }
    `;
    const messages = await lintSnippet(code, ruleId);
    expect(messages).toHaveLength(5);
    expect(messages.map((m) => m.message)).toEqual([
      expect.stringContaining('bg-indicator-good'),
      expect.stringContaining('bg-indicator-warn'),
      expect.stringContaining('bg-indicator-good'),
      expect.stringContaining('bg-indicator-good'),
      expect.stringContaining('bg-indicator-warn'),
    ]);
  });

  it('allows semantic tone props and bg-indicator-* tokens on ProgressBar, CapsuleBar, and rounded-full indicator dots', async () => {
    const code = `
      import { ProgressBar } from './ui/ProgressBar';
      import { CapsuleBar } from './ui/CapsuleBar';
      export function ValidIndicators({ paused }: { paused: boolean }) {
        return (
          <div>
            <ProgressBar
              label="Sync"
              value={50}
              tone={paused ? 'warn' : 'good'}
              indeterminateClassName="h-full w-1/4 rounded-full bg-indicator-good animate-pulse"
            />
            <CapsuleBar
              className="w-16"
              segments={[{ key: 'g', percent: 100, tone: 'good' }]}
            />
            <span className="h-2 w-2 rounded-full bg-indicator-good" />
            <span className="h-2 w-2 rounded-full bg-indicator-warn" />
            <span className="rounded px-1 bg-emerald-500/15 text-ink-success">diff</span>
          </div>
        );
      }
    `;
    const messages = await lintSnippet(code, ruleId);
    expect(messages).toHaveLength(0);
  });

  it('flags call/array className expressions with rounded-full while allowing non-rounded-full fills', async () => {
    const code = `
      function cn(...parts: Array<string | string[]>) {
        return parts.flat().join(' ');
      }
      export function DynamicDots({ active }: { active: boolean }) {
        return (
          <div>
            <span className={cn(['h-2 w-2 rounded-full', active ? 'bg-emerald-500' : 'bg-amber-500'])} />
            <div className="rounded-md bg-emerald-500 text-white">Banner</div>
          </div>
        );
      }
    `;
    const messages = await lintSnippet(code, ruleId);
    expect(messages).toHaveLength(2);
    expect(messages.map((m) => m.message)).toEqual([
      expect.stringContaining('bg-indicator-good'),
      expect.stringContaining('bg-indicator-warn'),
    ]);
  });
});

describe('strmflow-tokens/no-menuitem-outline-none ESLint guardrail', () => {
  const ruleId = 'strmflow-tokens/no-menuitem-outline-none';

  it('flags outline-none and focus:outline-none on PopoverMenuItem, DropdownMenu.Item, DropdownMenu.SubTrigger, and role="menuitem"', async () => {
    const code = `
      import * as DropdownMenu from '@radix-ui/react-dropdown-menu';
      import { PopoverMenuItem } from './ui/PopoverMenu';
      export function BadMenu({ active }: { active: boolean }) {
        return (
          <DropdownMenu.Root>
            <DropdownMenu.Content className="focus:outline-none">
              <PopoverMenuItem className="flex outline-none">Action A</PopoverMenuItem>
              <DropdownMenu.Item className={\`flex \${active ? 'focus:outline-none' : ''}\`}>
                Action B
              </DropdownMenu.Item>
              <DropdownMenu.SubTrigger className="flex outline-none">More</DropdownMenu.SubTrigger>
              <button type="button" role="menuitem" className="focus:outline-none">
                Action C
              </button>
            </DropdownMenu.Content>
          </DropdownMenu.Root>
        );
      }
    `;
    const messages = await lintSnippet(code, ruleId);
    expect(messages).toHaveLength(4);
    expect(messages.map((m) => m.message)).toEqual([
      expect.stringContaining('outline-none'),
      expect.stringContaining('focus:outline-none'),
      expect.stringContaining('outline-none'),
      expect.stringContaining('focus:outline-none'),
    ]);
  });

  it('allows focus:outline-none on menu containers and valid inset focus-visible classes on menu items', async () => {
    const code = `
      import * as DropdownMenu from '@radix-ui/react-dropdown-menu';
      import { PopoverMenu, PopoverMenuItem } from './ui/PopoverMenu';
      export function GoodMenu() {
        return (
          <PopoverMenu
            className="focus:outline-none"
            trigger={<button type="button">Open</button>}
          >
            <PopoverMenuItem className="flex focus-visible:outline-offset-[-2px]">
              Default Action
            </PopoverMenuItem>
            <PopoverMenuItem variant="danger" className="flex">
              Danger Action
            </PopoverMenuItem>
            <DropdownMenu.Item className="flex focus-visible:outline-offset-[-2px]">
              Raw Item
            </DropdownMenu.Item>
            <button type="button" role="menuitem" className="focus-visible:outline-offset-[-2px]">
              Custom Item
            </button>
          </PopoverMenu>
        );
      }
    `;
    const messages = await lintSnippet(code, ruleId);
    expect(messages).toHaveLength(0);
  });

  it('flags focus-visible:outline-none and JSX expression role="menuitem" attributes', async () => {
    const code = `
      export function ExpressionRoleMenu() {
        return (
          <div>
            <button type="button" role={'menuitem'} className="focus-visible:outline-none">A</button>
            <button type="button" role={\`menuitem\`} className="outline-none">B</button>
          </div>
        );
      }
    `;
    const messages = await lintSnippet(code, ruleId);
    expect(messages).toHaveLength(2);
    expect(messages.map((m) => m.message)).toEqual([
      expect.stringContaining('focus-visible:outline-none'),
      expect.stringContaining('outline-none'),
    ]);
  });
});

describe('strmflow-tokens/no-hairline-form-control-border ESLint guardrail', () => {
  const ruleId = 'strmflow-tokens/no-hairline-form-control-border';

  it('flags border-border-default, border-border-subtle, and hover:border-border-strong on form controls', async () => {
    const code = `
      import {
        FieldInput,
        FieldSelect,
        FieldTextarea,
        FilterSelect,
        SearchField,
      } from './ui/FormControls';
      export function BadFormControls({ compact }: { compact: boolean }) {
        return (
          <div>
            <input className="border border-border-default bg-surface-card" />
            <select className="border border-border-subtle hover:border-border-strong" />
            <textarea className={\`border \${compact ? 'border-border-default' : ''}\`} />
            <FieldInput className="border border-border-default" />
            <FieldSelect className="border border-border-subtle" />
            <FieldTextarea className="border hover:border-border-strong" />
            <FilterSelect label="Level" className="border border-border-default" />
            <SearchField
              label="Search"
              value=""
              onChange={() => {}}
              inputClassName="border border-border-default hover:border-border-strong"
            />
          </div>
        );
      }
    `;
    const messages = await lintSnippet(code, ruleId);
    expect(messages).toHaveLength(10);
    expect(messages.map((m) => m.message)).toEqual([
      expect.stringContaining('border-control-border'),
      expect.stringContaining('border-control-border'),
      expect.stringContaining('hover:border-control-border-hover'),
      expect.stringContaining('border-control-border'),
      expect.stringContaining('border-control-border'),
      expect.stringContaining('border-control-border'),
      expect.stringContaining('hover:border-control-border-hover'),
      expect.stringContaining('border-control-border'),
      expect.stringContaining('border-control-border'),
      expect.stringContaining('hover:border-control-border-hover'),
    ]);
  });

  it('allows calibrated control borders on form controls and hairline borders on containers', async () => {
    const code = `
      import {
        FieldInput,
        FieldSelect,
        FieldTextarea,
        FilterSelect,
        SearchField,
      } from './ui/FormControls';
      export function GoodFormControls() {
        return (
          <div className="rounded-lg border border-border-default bg-surface-card">
            <div className="border-b border-border-subtle">
              <button type="button" className="border border-border-default hover:border-border-strong">
                Action
              </button>
            </div>
            <input className="border border-control-border hover:border-control-border-hover" />
            <select className="border border-control-border hover:border-control-border-hover" />
            <textarea className="border border-control-border hover:border-control-border-hover" />
            <FieldInput className="border border-control-border hover:border-control-border-hover" />
            <FieldSelect className="border border-control-border hover:border-control-border-hover" />
            <FieldTextarea className="border border-control-border hover:border-control-border-hover" />
            <FilterSelect label="Level" size="compact" className="w-28" />
            <SearchField label="Search" size="compact" value="" onChange={() => {}} />
          </div>
        );
      }
    `;
    const messages = await lintSnippet(code, ruleId);
    expect(messages).toHaveLength(0);
  });

  it('flags state-prefixed and opacity hairline borders on form controls while ignoring non-class props', async () => {
    const code = `
      export function PrefixedFormControl() {
        return (
          <input
            placeholder="border-border-default"
            className="border focus:border-border-default dark:border-border-subtle/80"
          />
        );
      }
    `;
    const messages = await lintSnippet(code, ruleId);
    expect(messages).toHaveLength(2);
    expect(messages.map((m) => m.message)).toEqual([
      expect.stringContaining('border-control-border'),
      expect.stringContaining('border-control-border'),
    ]);
  });
});

describe('strmflow-tokens/no-hardcoded-dark-tokens ESLint guardrail', () => {
  const ruleId = 'strmflow-tokens/no-hardcoded-dark-tokens';
  const dark = (cls: string) => ['dark', cls].join(':');
  const scrim = (opacity: number) => ['bg-black', opacity].join('/');
  const coloredShadow = (token: string) => ['shadow', token].join('-');

  it('flags hardcoded zinc borders, zinc dividers, zinc-800 surfaces/hovers, black scrims, and colored button shadows', async () => {
    const code = `
      export function BadDarkTokens() {
        return (
          <div className="${scrim(45)}">
            <div className="border ${dark('border-zinc-800')} ${dark('hover:border-zinc-700')} ${dark('divide-zinc-800/80')}">
              <span className="${dark('bg-zinc-800')} ${dark('bg-zinc-800/95')}">Badge</span>
              <button
                type="button"
                className="${dark('hover:bg-zinc-800')} ${dark('data-[highlighted]:bg-zinc-800')} ${coloredShadow('red-600/15')}"
              >
                Delete
              </button>
              <button type="button" className="${coloredShadow('emerald-500/20')}">
                Save
              </button>
            </div>
          </div>
        );
      }
    `;
    const messages = await lintSnippet(code, ruleId);
    expect(messages).toHaveLength(10);
    expect(messages.map((m) => m.message)).toEqual([
      expect.stringContaining('bg-surface-scrim'),
      expect.stringContaining('border-border-default'),
      expect.stringContaining('border-border-default'),
      expect.stringContaining('divide-border-subtle'),
      expect.stringContaining('bg-surface-subtle'),
      expect.stringContaining('bg-surface-subtle'),
      expect.stringContaining('bg-surface-subtle'),
      expect.stringContaining('bg-surface-subtle'),
      expect.stringContaining('pure-flat'),
      expect.stringContaining('pure-flat'),
    ]);
  });

  it('allows semantic borders, dividers, surfaces, scrims, subtle bracket tints, and pure-flat buttons', async () => {
    const code = `
      export function GoodSemanticTokens() {
        return (
          <div className="bg-surface-scrim/45 dark:bg-surface-scrim/65">
            <div className="border border-border-default divide-y divide-border-subtle surface-elevated shadow-modal">
              <div className="bg-surface-tooltip/95 border border-border-tooltip text-ink-tooltip shadow-popover">
                Tooltip
              </div>
              <button
                type="button"
                className="bg-black/[0.045] dark:bg-white/[0.06] hover:bg-black/[0.08] dark:hover:bg-white/[0.1]"
              >
                Subtle Tint
              </button>
              <button
                type="button"
                className="bg-surface-danger-solid hover:bg-surface-danger-solid-hover text-white"
              >
                Confirm Delete
              </button>
            </div>
          </div>
        );
      }
    `;
    const messages = await lintSnippet(code, ruleId);
    expect(messages).toHaveLength(0);
  });

  it('flags dark zinc-900, 950 tinted surfaces, zinc-50/400 text, and raw hex dark backgrounds in literals and templates', async () => {
    const code = `
      export function MoreBadDarkTokens({ open }: { open: boolean }) {
        return (
          <div className={\`${dark('bg-zinc-900')} \${open ? '${dark('bg-red-950/80')}' : '${dark('bg-[#111214]')}'}\`}>
            <span className="${dark('text-zinc-50')} ${dark('text-zinc-400/90')}">Label</span>
          </div>
        );
      }
    `;
    const messages = await lintSnippet(code, ruleId);
    expect(messages).toHaveLength(5);
    expect(messages.map((m) => m.message)).toEqual([
      expect.stringContaining('bg-surface-canvas'),
      expect.stringContaining('bg-surface-danger'),
      expect.stringContaining('raw hex dark background'),
      expect.stringContaining('text-ink-primary'),
      expect.stringContaining('text-ink-muted'),
    ]);
  });

  it('flags group-hover zinc borders, data-state 950 fills, and hover colored shadows while allowing bracket opacity tints', async () => {
    const code = `
      export function VariantDarkTokens() {
        return (
          <div className="bg-black/[0.04] ${dark('group-hover:border-zinc-700')} ${dark('data-[state=open]:bg-emerald-950/60')}">
            <button type="button" className="hover:${coloredShadow('blue-500/20')}">Run</button>
          </div>
        );
      }
    `;
    const messages = await lintSnippet(code, ruleId);
    expect(messages).toHaveLength(3);
    expect(messages.map((m) => m.message)).toEqual([
      expect.stringContaining('bg-surface-danger'),
      expect.stringContaining('border-border-default'),
      expect.stringContaining('pure-flat'),
    ]);
  });
});

describe('no-restricted-imports removed barrel guardrails', () => {
  const ruleId = 'no-restricted-imports';

  it('blocks imports from removed root types and UiPrimitives barrels across directory depths', async () => {
    const rootCode = `import type { AppConfig } from './types';\nexport type C = AppConfig;`;
    const nestedCode = `import { Button } from '../components/UiPrimitives';\nimport type { SyncTask } from '../../types';\nexport { Button };\nexport type T = SyncTask;`;

    const rootMessages = await lintSnippet(rootCode, ruleId, 'src/sample.ts');
    const nestedMessages = await lintSnippet(nestedCode, ruleId, 'src/components/tasks/Sample.tsx');

    expect(rootMessages).toHaveLength(1);
    expect(rootMessages[0].message).toContain('src/types/<domain>');
    expect(nestedMessages).toHaveLength(2);
    expect(nestedMessages.map((m) => m.message)).toEqual([
      expect.stringContaining('UiPrimitives'),
      expect.stringContaining('src/types/<domain>'),
    ]);
  });

  it('allows direct imports from domain type modules and ui primitive modules', async () => {
    const code = `
      import type { AppConfig } from '../types/config';
      import { inputCls } from './ui/styles';
      export { inputCls };
      export type C = AppConfig;
    `;
    const messages = await lintSnippet(code, ruleId, 'src/components/Sample.tsx');
    expect(messages).toHaveLength(0);
  });

  it('blocks explicit .ts and .tsx extensions on removed root barrels', async () => {
    const code = `
      import type { AppConfig } from '../types.ts';
      import { Button } from './UiPrimitives.tsx';
      export { Button };
      export type C = AppConfig;
    `;
    const messages = await lintSnippet(code, ruleId, 'src/components/Sample.tsx');
    expect(messages).toHaveLength(2);
    expect(messages.map((m) => m.message)).toEqual([
      expect.stringContaining('src/types/<domain>'),
      expect.stringContaining('UiPrimitives'),
    ]);
  });
});
