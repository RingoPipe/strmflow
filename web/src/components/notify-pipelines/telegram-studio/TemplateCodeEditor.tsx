import { useMemo, useRef, type MutableRefObject } from 'react';
import {
  AlertCircle,
  AlertTriangle,
  CheckCircle2,
  ChevronDown,
  Code2,
  Columns2,
  Eye,
  RefreshCw,
} from 'lucide-react';
import type { TelegramTemplateDiagnostic } from '../../../api/integrations';
import { PopoverMenu, PopoverMenuItem } from '../../ui/PopoverMenu';
import { ToggleButton, ToggleButtonGroup } from '../../ui/ToggleButtonGroup';
import { highlightTelegramTemplate } from '../telegramCodeHighlight';
import type { TelegramVariableSpec } from '../telegramTemplateHelpers';
import { TemplateDiagnosticsBar } from './TemplateDiagnosticsBar';
import type { StudioViewMode } from './useTelegramTemplateStudio';

interface ToolbarAction {
  key: string;
  label: string;
  title: string;
  wrap?: [string, string];
  insert?: string;
  richOnly?: boolean;
}

const TOOLBAR_ACTIONS: ToolbarAction[] = [
  { key: 'b', label: 'B', title: '加粗 <b>...</b>', wrap: ['<b>', '</b>'] },
  { key: 'i', label: 'I', title: '斜体 <i>...</i>', wrap: ['<i>', '</i>'] },
  { key: 'u', label: 'U', title: '下划线 <u>...</u>', wrap: ['<u>', '</u>'] },
  { key: 's', label: 'S', title: '删除线 <s>...</s>', wrap: ['<s>', '</s>'] },
  { key: 'code', label: '<>', title: '行内代码 <code>...</code>', wrap: ['<code>', '</code>'] },
  {
    key: 'mark',
    label: '亮',
    title: '荧光高亮 <mark>...</mark>',
    wrap: ['<mark>', '</mark>'],
    richOnly: true,
  },
  {
    key: 'spoiler',
    label: '隐',
    title: '隐藏防剧透遮罩 <tg-spoiler>...</tg-spoiler>',
    wrap: ['<tg-spoiler>', '</tg-spoiler>'],
  },
  {
    key: 'a',
    label: '🔗',
    title: '超链接 <a href="...">...</a>',
    wrap: ['<a href="https://example.com">', '</a>'],
  },
  {
    key: 'h3',
    label: 'H3',
    title: '标题 <h3>...</h3>（任意 Telegram 标题级均可使用）',
    wrap: ['<h3>', '</h3>'],
    richOnly: true,
  },
  { key: 'p', label: 'P', title: '段落 <p>...</p>', wrap: ['<p>', '</p>'], richOnly: true },
  { key: 'br', label: '↵', title: '换行 <br>', insert: '<br>', richOnly: true },
  { key: 'hr', label: '—', title: '分隔线 <hr/>', insert: '\n<hr/>\n', richOnly: true },
  {
    key: 'quote',
    label: '❝',
    title: '引用块 <blockquote expandable>...</blockquote>',
    wrap: ['<blockquote expandable>', '</blockquote>'],
  },
  {
    key: 'table',
    label: '⊞',
    title: '紧凑双列表格 <table bordered striped compact>（可自由扩展列数）',
    insert:
      '\n<table bordered striped compact>\n<tr><td>⚙️\u00A0字段1</td><td><b>值1</b></td></tr>\n<tr><td>🎞️\u00A0字段2</td><td><code>值2</code></td></tr>\n</table>\n',
    richOnly: true,
  },
  {
    key: 'details',
    label: '⌄',
    title: '可折叠明细 <details><summary>...</summary>...</details>',
    insert: '\n<details><summary>📁 展开详情</summary>\n<p>明细内容</p>\n</details>\n',
    richOnly: true,
  },
  {
    key: 'diff',
    label: '±',
    title: 'Diff 语法高亮代码块',
    insert: '\n<pre><code class="language-diff">+ 新增项\n- 删除项</code></pre>\n',
  },
  {
    key: 'time',
    label: '🕒',
    title: '本地时区时间 <tg-time>',
    insert: '{{timestamp_html}}',
  },
  {
    key: 'btn',
    label: '🔘',
    title: '内置按钮行 <tg-button-row>',
    insert:
      '\n<tg-button-row><tg-button type="url" style="primary" url="https://example.com">打开链接</tg-button></tg-button-row>\n',
    richOnly: true,
  },
  {
    key: 'if',
    label: 'if',
    title: '条件渲染块 {{#if var}}...{{else}}...{{/if}}',
    wrap: ['{{#if rating}}', '{{else}}-{{/if}}'],
  },
];

export interface TemplateFormattingToolbarProps {
  previewCodeTab: 'standard' | 'rich';
  viewMode: StudioViewMode;
  showVarMenu: boolean;
  varMenuContainer: HTMLDivElement | null;
  groupedVariables: Array<[string, TelegramVariableSpec[]]>;
  editorRef: MutableRefObject<HTMLTextAreaElement | null>;
  restoreEditorFocusRef: MutableRefObject<boolean>;
  onApplyEdit: (action: { wrap?: [string, string]; insert?: string }) => void;
  onShowVarMenuChange: (open: boolean) => void;
  onViewModeChange: (mode: StudioViewMode) => void;
}

export function TemplateFormattingToolbar({
  previewCodeTab,
  viewMode,
  showVarMenu,
  varMenuContainer,
  groupedVariables,
  editorRef,
  restoreEditorFocusRef,
  onApplyEdit,
  onShowVarMenuChange,
  onViewModeChange,
}: TemplateFormattingToolbarProps) {
  const visibleTools = TOOLBAR_ACTIONS.filter((t) => previewCodeTab === 'rich' || !t.richOnly);

  return (
    <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border-subtle px-3 sm:px-5 py-2">
      <div className="flex items-center gap-1 overflow-x-auto sf-no-scrollbar max-w-full">
        {visibleTools.map((tool) => (
          <button
            key={tool.key}
            type="button"
            title={tool.title}
            aria-label={tool.title}
            onClick={() => onApplyEdit(tool)}
            className="inline-flex shrink-0 h-8 sm:h-7 min-w-[30px] sm:min-w-[28px] items-center justify-center rounded-md border border-transparent px-1.5 font-mono text-xs font-medium text-ink-secondary hover:border-border-subtle hover:bg-surface-subtle hover:text-ink-primary transition-colors"
          >
            {tool.label}
          </button>
        ))}

        <div className="mx-1 h-4 w-px bg-border-subtle" />

        <PopoverMenu
          open={showVarMenu}
          onOpenChange={(nextOpen) => {
            if (nextOpen) {
              restoreEditorFocusRef.current = false;
            }
            onShowVarMenuChange(nextOpen);
          }}
          container={varMenuContainer}
          onCloseAutoFocus={(event) => {
            if (restoreEditorFocusRef.current) {
              restoreEditorFocusRef.current = false;
              event.preventDefault();
              if (document.activeElement !== editorRef.current) {
                editorRef.current?.focus();
              }
            }
          }}
          align="start"
          sideOffset={6}
          ariaLabel="插入模板变量"
          className="w-[min(340px,calc(100vw-2rem))] max-h-[360px] overflow-y-auto rounded-xl border border-border-subtle bg-surface-card p-2 shadow-xl"
          trigger={
            <button
              type="button"
              className="inline-flex h-7 items-center gap-1 rounded-md border border-border-subtle bg-surface-subtle/70 px-2.5 text-xs font-medium text-ink-info hover:border-border-strong transition-colors"
            >
              <span className="font-mono" aria-hidden="true">
                {'{x}'}
              </span>
              插入变量
              <ChevronDown className="h-3 w-3" aria-hidden="true" />
            </button>
          }
        >
          <div className="space-y-2.5">
            {groupedVariables.map(([groupName, items]) => (
              <div key={groupName}>
                <div className="px-2 py-1 text-[10.5px] font-semibold uppercase tracking-wider text-ink-muted">
                  {groupName}
                </div>
                <div className="space-y-0.5">
                  {items.map((v) => (
                    <PopoverMenuItem
                      key={v.token}
                      onSelect={() => {
                        restoreEditorFocusRef.current = true;
                        onApplyEdit({ insert: v.token });
                        onShowVarMenuChange(false);
                      }}
                      className="flex w-full items-start justify-between gap-2 rounded-lg px-2 py-1.5 text-left data-[highlighted]:bg-surface-subtle hover:bg-surface-subtle transition-colors"
                    >
                      <div className="min-w-0">
                        <div className="text-xs font-medium text-ink-primary">{v.label}</div>
                        <div className="text-[10.5px] text-ink-muted truncate">{v.desc}</div>
                      </div>
                      <code className="shrink-0 rounded bg-surface-canvas px-1.5 py-0.5 font-mono text-[10.5px] text-ink-info">
                        {v.token}
                      </code>
                    </PopoverMenuItem>
                  ))}
                </div>
              </div>
            ))}
          </div>
        </PopoverMenu>
      </div>

      <ToggleButtonGroup
        ariaLabel="视图模式"
        className="inline-flex items-center rounded-lg border border-border-subtle bg-surface-canvas p-0.5"
      >
        {(
          [
            { key: 'code', label: '源码', Icon: Code2 },
            { key: 'split', label: '分屏', Icon: Columns2 },
            { key: 'preview', label: '预览', Icon: Eye },
          ] as const
        ).map(({ key, label, Icon }) => (
          <ToggleButton
            key={key}
            pressed={viewMode === key}
            onClick={() => onViewModeChange(key)}
            className={`inline-flex min-h-[26px] items-center gap-1 rounded-md px-2.5 py-1 text-xs font-medium transition-colors ${
              viewMode === key
                ? 'bg-surface-card text-ink-primary shadow-2xs'
                : 'text-ink-muted hover:text-ink-primary'
            }`}
          >
            <Icon className="h-3 w-3" aria-hidden="true" />
            {label}
          </ToggleButton>
        ))}
      </ToggleButtonGroup>
    </div>
  );
}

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
  const label = mode === 'rich' ? 'Rich Message HTML 源码' : '普通消息 HTML 源码';

  return (
    <div
      className={`flex flex-col min-h-0 min-w-0 ${
        viewMode === 'split' ? 'lg:w-[56%] lg:border-r border-border-subtle flex-1' : 'flex-1'
      }`}
    >
      <div className="h-[42px] shrink-0 flex items-center justify-between gap-2 border-b border-border-subtle bg-surface-subtle/30 px-4 text-xs">
        <div className="flex items-center gap-2.5 min-w-0">
          <span className="font-medium text-ink-secondary truncate">{label}</span>
          <span className="shrink-0 text-[11px] text-ink-muted">Tab 切换焦点 · Ctrl+] 缩进</span>
        </div>
        <div className="flex items-center gap-2.5 shrink-0">
          <div
            role={validationError ? 'alert' : 'status'}
            aria-live={validationError ? 'assertive' : 'polite'}
            aria-atomic="true"
            className="inline-flex items-center"
          >
            {validating ? (
              <span className="inline-flex items-center gap-1.5 text-[11px] text-ink-muted">
                <RefreshCw className="h-3 w-3 animate-spin" aria-hidden="true" />
                校验中…
              </span>
            ) : validationError ? (
              <span className="inline-flex items-center gap-1 text-[11px] font-medium text-ink-warning">
                <AlertTriangle className="h-3 w-3 shrink-0" aria-hidden="true" />
                校验暂不可用
              </span>
            ) : activeErrors.length > 0 ? (
              <span className="inline-flex items-center gap-1 text-[11px] font-medium text-ink-danger">
                <AlertCircle className="h-3 w-3 shrink-0" aria-hidden="true" />
                {activeErrors.length} 处语法错误
              </span>
            ) : (
              <span className="inline-flex items-center gap-1 text-[11px] font-medium text-ink-success">
                <CheckCircle2 className="h-3 w-3 shrink-0" aria-hidden="true" />
                语法检测通过
              </span>
            )}
          </div>
          <span className="text-[11px] text-ink-muted tabular-nums">{code.length} 字符</span>
        </div>
      </div>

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
            {highlightTelegramTemplate(code)}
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

export function TemplateSyntaxHelp({ id }: { id?: string }) {
  return (
    <div
      id={id}
      className="border-b border-border-subtle bg-surface-subtle/60 px-4 py-2.5 text-[11.5px] leading-relaxed text-ink-secondary sm:px-5"
    >
      <div className="grid grid-cols-1 md:grid-cols-3 gap-3">
        <div>
          <div className="font-semibold text-ink-primary mb-0.5">条件与变量语法</div>
          <div>
            使用 <code>{'{{变量名}}'}</code> 输出参数（普通变量自动 HTML 转义，带 <code>_html</code>{' '}
            后缀变量直接输出结构）；条件判断支持嵌套{' '}
            <code>{'{{#if 变量}}...{{else}}...{{/if}}'}</code>。
          </div>
        </div>
        <div>
          <div className="font-semibold text-ink-primary mb-0.5">Rich Message 全量元素</div>
          <div>
            支持全部 Bot API 10.1+ 元素：<code>&lt;p&gt;</code>、<code>&lt;h1&gt;–&lt;h6&gt;</code>
            、<code>&lt;table bordered striped compact&gt;</code>（含 <code>colspan</code>）、
            <code>&lt;details&gt;/&lt;summary&gt;</code>、
            <code>&lt;pre&gt;&lt;code class=&quot;language-diff&quot;&gt;</code>、
            <code>&lt;mark&gt;</code>、<code>&lt;tg-spoiler&gt;</code>、<code>&lt;tg-time&gt;</code>
            、<code>&lt;tg-button-row&gt;</code>、<code>&lt;blockquote&gt;</code>、
            <code>&lt;footer&gt;</code>。
          </div>
        </div>
        <div>
          <div className="font-semibold text-ink-primary mb-0.5">手机端防折行技巧</div>
          <div>
            表格左列图标与文字间使用不间断空格 <code>\u00A0</code>
            （工具栏插入的表格已自带），避免窄屏折成两行；单格 <code>
              &lt;td&gt;
            </code> 内不可嵌套 <code>&lt;p&gt;</code>/<code>&lt;table&gt;</code> 等块级标签。
          </div>
        </div>
      </div>
    </div>
  );
}
