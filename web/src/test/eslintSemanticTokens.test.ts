import { ESLint } from 'eslint';
import { describe, expect, it } from 'vitest';

async function lintSnippet(
  code: string,
  ruleId = 'strmflow-tokens/no-low-contrast-status-text',
  filePath = 'src/components/SampleStatus.tsx'
) {
  const eslint = new ESLint({
    overrideConfigFile: 'eslint.config.js',
  });
  const results = await eslint.lintText(code, { filePath });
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
});

describe('strmflow-tokens/no-low-contrast-indicator-fill ESLint guardrail', () => {
  const ruleId = 'strmflow-tokens/no-low-contrast-indicator-fill';

  it('flags raw bg-emerald-500 and bg-amber-500 overrides on ProgressBar and CapsuleBar', async () => {
    const code = `
      import { ProgressBar, CapsuleBar } from './UiPrimitives';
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

  it('allows semantic tone props and bg-indicator-* tokens on ProgressBar and CapsuleBar', async () => {
    const code = `
      import { ProgressBar, CapsuleBar } from './UiPrimitives';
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
            <span className="h-2 w-2 rounded-full bg-emerald-500" />
          </div>
        );
      }
    `;
    const messages = await lintSnippet(code, ruleId);
    expect(messages).toHaveLength(0);
  });
});
