import type { MutableRefObject } from 'react';
import { ChevronDown } from 'lucide-react';
import { PopoverMenu, PopoverMenuItem } from '../../ui/PopoverMenu';
import type { TelegramVariableSpec } from '../telegramTemplateHelpers';

export interface TemplateVariableInsertMenuProps {
  open: boolean;
  container: HTMLDivElement | null;
  groupedVariables: Array<[string, TelegramVariableSpec[]]>;
  editorRef: MutableRefObject<HTMLTextAreaElement | null>;
  restoreEditorFocusRef: MutableRefObject<boolean>;
  onInsertToken: (token: string) => void;
  onOpenChange: (open: boolean) => void;
}

export function TemplateVariableInsertMenu({
  open,
  container,
  groupedVariables,
  editorRef,
  restoreEditorFocusRef,
  onInsertToken,
  onOpenChange,
}: TemplateVariableInsertMenuProps) {
  return (
    <PopoverMenu
      open={open}
      onOpenChange={(nextOpen) => {
        if (nextOpen) {
          restoreEditorFocusRef.current = false;
        }
        onOpenChange(nextOpen);
      }}
      container={container}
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
                    onInsertToken(v.token);
                    onOpenChange(false);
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
  );
}
