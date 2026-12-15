import { Play, Redo2, Save, Trash2, Undo2 } from 'lucide-react';
import type { WorkflowDefinition } from '../../types';
import { Switch, btnDangerCls, btnPrimaryCls, btnSecondaryCls } from '../UiPrimitives';
import { AddNodePopover } from './AddNodePopover';

export function WorkflowEditorToolbar({
  draft,
  dirty,
  saving,
  running,
  canUndo,
  canRedo,
  onNameChange,
  onEnabledChange,
  onUndo,
  onRedo,
  onAddNode,
  onSave,
  onRun,
  onDeleteWorkflow,
}: {
  draft: WorkflowDefinition;
  dirty: boolean;
  saving: boolean;
  running: boolean;
  canUndo: boolean;
  canRedo: boolean;
  onNameChange: (name: string) => void;
  onEnabledChange: (enabled: boolean) => void;
  onUndo: () => void;
  onRedo: () => void;
  onAddNode: (kind: string) => void;
  onSave: () => void;
  onRun: () => void;
  onDeleteWorkflow: () => void;
}) {
  return (
    <div className="relative z-30 shrink-0 px-3.5 py-2.5 border-b border-border-subtle flex flex-wrap items-center justify-between gap-2 bg-surface-card rounded-t-xl">
      <div className="flex items-center gap-2.5 min-w-0">
        <input
          aria-label="工作流名称"
          value={draft.name}
          onChange={(e) => onNameChange(e.target.value)}
          className="h-11 lg:h-8 w-56 rounded-md border border-control-border hover:border-control-border-hover bg-surface-subtle px-2.5 text-xs font-semibold text-ink-primary focus:border-ink-success focus:outline-none transition-colors"
        />
        <Switch
          checked={draft.enabled}
          onChange={onEnabledChange}
          label={draft.enabled ? '已启用' : '已停用'}
        />
        {dirty && (
          <span className="shrink-0 inline-flex items-center gap-1.5 rounded border border-border-default bg-surface-subtle px-2 py-0.5 text-[11px] font-medium text-ink-warning">
            <span className="h-1.5 w-1.5 rounded-full bg-amber-500" aria-hidden="true" />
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
            className="inline-flex h-11 w-11 lg:h-8 lg:w-8 items-center justify-center rounded-md border border-control-border bg-surface-card text-slate-600 dark:text-zinc-300 hover:bg-slate-50 dark:hover:bg-zinc-800 hover:border-control-border-hover disabled:opacity-40 disabled:cursor-not-allowed"
          >
            <Undo2 className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            disabled={!canRedo}
            onClick={onRedo}
            aria-label="重做"
            title="重做 (Ctrl+Shift+Z)"
            className="inline-flex h-11 w-11 lg:h-8 lg:w-8 items-center justify-center rounded-md border border-control-border bg-surface-card text-slate-600 dark:text-zinc-300 hover:bg-slate-50 dark:hover:bg-zinc-800 hover:border-control-border-hover disabled:opacity-40 disabled:cursor-not-allowed"
          >
            <Redo2 className="h-3.5 w-3.5" />
          </button>
        </div>

        <AddNodePopover onAddNode={onAddNode} />

        <button type="button" disabled={saving} onClick={onSave} className={btnSecondaryCls}>
          <Save className="h-3.5 w-3.5" /> {saving ? '保存中...' : '保存'}
        </button>

        <button type="button" disabled={running} onClick={onRun} className={btnPrimaryCls}>
          <Play className="h-3.5 w-3.5" /> {running ? '运行中...' : '立即运行'}
        </button>

        <button
          type="button"
          aria-label="删除此工作流"
          title="删除此工作流"
          onClick={onDeleteWorkflow}
          className={btnDangerCls}
        >
          <Trash2 className="h-3.5 w-3.5" />
        </button>
      </div>
    </div>
  );
}
