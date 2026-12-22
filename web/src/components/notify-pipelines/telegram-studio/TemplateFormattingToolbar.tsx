import type { MutableRefObject } from 'react';
import { Code2, Columns2, Eye } from 'lucide-react';
import { ToggleButton, ToggleButtonGroup } from '../../ui/ToggleButtonGroup';
import type { TelegramVariableSpec } from '../telegramTemplateHelpers';
import { TemplateVariableInsertMenu } from './TemplateVariableInsertMenu';
import { getVisibleToolbarActions } from './toolbarActions';
import type { StudioViewMode } from './useTelegramTemplateStudio';

const VIEW_MODE_ITEMS = [
  { key: 'code', label: '源码', Icon: Code2 },
  { key: 'split', label: '分屏', Icon: Columns2 },
  { key: 'preview', label: '预览', Icon: Eye },
] as const;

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
  const visibleTools = getVisibleToolbarActions(previewCodeTab);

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

        <TemplateVariableInsertMenu
          open={showVarMenu}
          container={varMenuContainer}
          groupedVariables={groupedVariables}
          editorRef={editorRef}
          restoreEditorFocusRef={restoreEditorFocusRef}
          onInsertToken={(token) => onApplyEdit({ insert: token })}
          onOpenChange={onShowVarMenuChange}
        />
      </div>

      <ToggleButtonGroup
        ariaLabel="视图模式"
        className="inline-flex items-center rounded-lg border border-border-subtle bg-surface-canvas p-0.5"
      >
        {VIEW_MODE_ITEMS.map(({ key, label, Icon }) => (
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
