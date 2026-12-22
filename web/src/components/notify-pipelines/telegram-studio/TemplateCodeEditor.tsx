import { useMemo, useRef, type MutableRefObject } from 'react';
import type { TelegramTemplateDiagnostic } from '../../../api/integrations';
import { highlightTelegramTemplate } from '../telegramCodeHighlight';
import { TemplateDiagnosticsBar } from './TemplateDiagnosticsBar';
import { TemplateEditorHeader } from './TemplateEditorHeader';
import type { StudioViewMode } from './useTelegramTemplateStudio';

export {
  TemplateFormattingToolbar,
  type TemplateFormattingToolbarProps,
} from './TemplateFormattingToolbar';
export { TemplateSyntaxHelp } from './TemplateSyntaxHelp';

export interface TemplateCodeEditorProps {
  mode: 'standard' | 'rich';
  viewMode: StudioViewMode;
  code: string;
  validating: boolean;
  validationError: string;
  activeErrors: TelegramTemplateDiagnostic[];
  activeWarnings: TelegramTemplateDiagnostic[];
  editorRef: MutableRefObject<HTMLTextAreaElement | null>;
  onChange: (next: string) => void;
  onIndentSelection: (direction: 'indent' | 'outdent') => void;
  onJumpToLine: (line: number) => void;
}

export function TemplateCodeEditor({
  mode,
  viewMode,
  code,
  validating,
  validationError,
  activeErrors,
  activeWarnings,
  editorRef,
  onChange,
  onIndentSelection,
  onJumpToLine,
}: TemplateCodeEditorProps) {
  const highlightRef = useRef<HTMLPreElement | null>(null);
  const gutterRef = useRef<HTMLDivElement | null>(null);
  const lineCount = useMemo(() => Math.max(12, code.split('\n').length), [code]);
  const highlightedCode = useMemo(() => highlightTelegramTemplate(code), [code]);
  const label = mode === 'rich' ? 'Rich Message HTML 源码' : '普通消息 HTML 源码';

  return (
    <div
      className={`flex flex-col min-h-0 min-w-0 ${
        viewMode === 'split' ? 'lg:w-[56%] lg:border-r border-border-subtle flex-1' : 'flex-1'
      }`}
    >
      <TemplateEditorHeader
        label={label}
        validating={validating}
        validationError={validationError}
        errorCount={activeErrors.length}
        charCount={code.length}
      />

      <div className="relative m-2 flex flex-1 min-h-0 overflow-hidden rounded-lg border border-border-subtle/80 bg-surface-canvas/70 focus-within:ring-2 focus-within:ring-[var(--focus-ring-color)] focus-within:ring-offset-1 focus-within:ring-offset-[rgb(var(--surface-card))] forced-colors:focus-within:outline forced-colors:focus-within:outline-2 forced-colors:focus-within:outline-[Highlight]">
        <div
          ref={gutterRef}
          aria-hidden="true"
          className="select-none overflow-hidden border-r border-border-subtle/70 bg-surface-subtle/40 px-2.5 py-3 text-right font-mono text-[12.5px] leading-[22px] text-ink-muted tabular-nums"
        >
          {Array.from({ length: lineCount }, (_, idx) => (
            <div key={idx} className="h-[22px] leading-[22px]">
              {idx + 1}
            </div>
          ))}
        </div>
        <div className="relative flex-1 min-w-0 overflow-hidden">
          <pre
            ref={highlightRef}
            aria-hidden="true"
            className="pointer-events-none absolute inset-0 m-0 overflow-hidden whitespace-pre px-3.5 py-3 font-mono text-[12.5px] leading-[22px] text-ink-primary"
          >
            {highlightedCode}
            {'\n'}
          </pre>
          <textarea
            ref={editorRef}
            aria-label={label}
            value={code}
            onChange={(e) => onChange(e.target.value)}
            onScroll={(e) => {
              if (gutterRef.current) {
                gutterRef.current.scrollTop = e.currentTarget.scrollTop;
              }
              if (highlightRef.current) {
                highlightRef.current.scrollTop = e.currentTarget.scrollTop;
                highlightRef.current.scrollLeft = e.currentTarget.scrollLeft;
              }
            }}
            onKeyDown={(e) => {
              if ((e.ctrlKey || e.metaKey) && !e.altKey) {
                if (e.key === ']' || e.code === 'BracketRight') {
                  e.preventDefault();
                  onIndentSelection('indent');
                } else if (e.key === '[' || e.code === 'BracketLeft') {
                  e.preventDefault();
                  onIndentSelection('outdent');
                }
              }
            }}
            spellCheck={false}
            className="relative z-10 h-full w-full resize-none bg-transparent px-3.5 py-3 font-mono text-[12.5px] leading-[22px] text-transparent caret-slate-900 dark:caret-slate-100 selection:bg-emerald-500/25 focus:outline-none overflow-auto whitespace-pre"
          />
        </div>
      </div>

      <TemplateDiagnosticsBar
        validationError={validationError}
        activeErrors={activeErrors}
        activeWarnings={activeWarnings}
        onJumpToLine={onJumpToLine}
      />
    </div>
  );
}
