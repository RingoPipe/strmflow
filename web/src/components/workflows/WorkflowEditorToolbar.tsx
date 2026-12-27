import {
  PanelLeftClose,
  PanelLeftOpen,
  PanelRightClose,
  PanelRightOpen,
  Play,
  Redo2,
  Save,
  Trash2,
  Undo2,
} from 'lucide-react';
import { Switch } from '../ui/FormControls';
import { btnDangerToolbarCls, btnPrimaryCls, btnSecondaryCls } from '../ui/styles';
import { AddNodePopover } from './AddNodePopover';
import { useWorkflowStudioContext } from './workflowStudioContext';

export function WorkflowEditorToolbar() {
  const {
    draft,
    dirty,
    saving,
    running,
    canUndo,
    canRedo,
    leftCollapsed,
    rightCollapsed,
    onToggleLeft,
    onToggleRight,
    onNameChange,
    onEnabledChange,
    onUndo,
    onRedo,
    onAddNode,
    onSave,
    onRun,
    onDeleteWorkflow,
  } = useWorkflowStudioContext();
  return (
    <div className="relative z-30 shrink-0 px-3 sm:px-3.5 py-2.5 border-b border-border-subtle flex flex-wrap items-center justify-between gap-2 bg-surface-card rounded-t-xl">
      <div className="flex flex-wrap items-center gap-2 min-w-0 w-full sm:w-auto">
        {onToggleLeft && (
          <button
            type="button"
            onClick={onToggleLeft}
            aria-label={leftCollapsed ? '展开工作流列表' : '折叠工作流列表'}
            title={leftCollapsed ? '展开工作流列表' : '折叠工作流列表'}
            aria-pressed={leftCollapsed}
            className="inline-flex h-11 w-11 lg:h-9 lg:w-9 shrink-0 items-center justify-center rounded-lg border border-control-border bg-surface-card text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary hover:border-control-border-hover transition-colors"
          >
            {leftCollapsed ? (
              <PanelLeftOpen className="h-3.5 w-3.5" aria-hidden="true" />
            ) : (
              <PanelLeftClose className="h-3.5 w-3.5" aria-hidden="true" />
            )}
          </button>
        )}
        <input
          aria-label="工作流名称"
          value={draft.name}
          onChange={(e) => onNameChange(e.target.value)}
          className="h-11 lg:h-9 flex-1 min-w-[120px] sm:flex-initial sm:w-56 rounded-lg border border-control-border hover:border-control-border-hover bg-surface-subtle px-2.5 text-base lg:text-xs font-semibold text-ink-primary focus:border-ink-success focus:ring-2 focus:ring-emerald-500/15 transition-colors"
        />
        <Switch
          checked={draft.enabled}
          onChange={onEnabledChange}
          label={draft.enabled ? '已启用' : '已停用'}
        />
        {dirty && (
          <span className="shrink-0 inline-flex items-center gap-1.5 rounded border border-border-default bg-surface-subtle px-2 py-0.5 text-[11px] font-medium text-ink-warning">
            <span className="h-1.5 w-1.5 rounded-full bg-indicator-warn" aria-hidden="true" />
            未保存
          </span>
        )}
      </div>

      <div className="flex flex-wrap items-center gap-1.5">
        <div className="flex items-center gap-1" role="group" aria-label="历史记录">
          <button
            type="button"
            disabled={!canUndo}
            onClick={onUndo}
            aria-label="撤销"
            title="撤销 (Ctrl+Z)"
            className="inline-flex h-11 w-11 lg:h-9 lg:w-9 items-center justify-center rounded-lg border border-control-border bg-surface-card text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary hover:border-control-border-hover disabled:opacity-40 disabled:cursor-not-allowed"
          >
            <Undo2 className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
          <button
            type="button"
            disabled={!canRedo}
            onClick={onRedo}
            aria-label="重做"
            title="重做 (Ctrl+Shift+Z)"
            className="inline-flex h-11 w-11 lg:h-9 lg:w-9 items-center justify-center rounded-lg border border-control-border bg-surface-card text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary hover:border-control-border-hover disabled:opacity-40 disabled:cursor-not-allowed"
          >
            <Redo2 className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        </div>

        <AddNodePopover onAddNode={onAddNode} />

        <button
          type="button"
          disabled={saving}
          aria-busy={saving || undefined}
          onClick={onSave}
          className={btnSecondaryCls}
        >
          <Save className="h-3.5 w-3.5" aria-hidden="true" /> {saving ? '保存中...' : '保存'}
        </button>

        <button
          type="button"
          disabled={running}
          aria-busy={running || undefined}
          onClick={onRun}
          className={btnPrimaryCls}
        >
          <Play className="h-3.5 w-3.5" aria-hidden="true" /> {running ? '运行中...' : '立即运行'}
        </button>

        <button
          type="button"
          aria-label="删除此工作流"
          title="删除此工作流"
          onClick={onDeleteWorkflow}
          className={`${btnDangerToolbarCls} px-2.5`}
        >
          <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
        </button>

        {onToggleRight && (
          <button
            type="button"
            onClick={onToggleRight}
            aria-label={rightCollapsed ? '展开右侧配置栏' : '折叠右侧配置栏'}
            title={rightCollapsed ? '展开右侧配置栏' : '折叠右侧配置栏'}
            aria-pressed={rightCollapsed}
            className="inline-flex h-11 w-11 lg:h-9 lg:w-9 shrink-0 items-center justify-center rounded-lg border border-control-border bg-surface-card text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary hover:border-control-border-hover transition-colors"
          >
            {rightCollapsed ? (
              <PanelRightOpen className="h-3.5 w-3.5" aria-hidden="true" />
            ) : (
              <PanelRightClose className="h-3.5 w-3.5" aria-hidden="true" />
            )}
          </button>
        )}
      </div>
    </div>
  );
}
