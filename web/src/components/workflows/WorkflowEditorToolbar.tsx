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
    <div className="relative z-30 shrink-0 px-3.5 py-2.5 border-b border-slate-200 dark:border-zinc-800 flex flex-wrap items-center justify-between gap-2 bg-white dark:bg-zinc-900 rounded-t-xl">
      <div className="flex items-center gap-2.5 min-w-0">
        <input
          aria-label="工作流名称"
          value={draft.name}
          onChange={(e) => onNameChange(e.target.value)}
          className="h-11 lg:h-8 w-56 rounded-md border border-slate-200 dark:border-zinc-700 bg-slate-50 dark:bg-zinc-800 px-2.5 text-xs font-semibold text-slate-900 dark:text-zinc-100 focus:border-blue-500 focus:outline-none"
        />
        <Switch
          checked={draft.enabled}
          onChange={onEnabledChange}
          label={draft.enabled ? '已启用' : '已停用'}
        />
        {dirty && (
          <span className="shrink-0 rounded-full border border-amber-200 dark:border-amber-800 bg-amber-50 dark:bg-amber-950/60 px-2 py-0.5 text-[11px] font-medium text-amber-700 dark:text-amber-300">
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
            className="inline-flex h-11 w-11 lg:h-8 lg:w-8 items-center justify-center rounded-md border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-slate-600 dark:text-zinc-300 hover:bg-slate-50 dark:hover:bg-zinc-800 disabled:opacity-40 disabled:cursor-not-allowed focus:outline-none focus-visible:ring-2 focus-visible:ring-blue-500"
          >
            <Undo2 className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            disabled={!canRedo}
            onClick={onRedo}
            aria-label="重做"
            title="重做 (Ctrl+Shift+Z)"
            className="inline-flex h-11 w-11 lg:h-8 lg:w-8 items-center justify-center rounded-md border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-slate-600 dark:text-zinc-300 hover:bg-slate-50 dark:hover:bg-zinc-800 disabled:opacity-40 disabled:cursor-not-allowed focus:outline-none focus-visible:ring-2 focus-visible:ring-blue-500"
          >
            <Redo2 className="h-3.5 w-3.5" />
          </button>
        </div>

        <AddNodePopover onAddNode={onAddNode} />

        <button
          type="button"
          disabled={saving}
          onClick={onSave}
          className={btnSecondaryCls}
        >
          <Save className="h-3.5 w-3.5" /> {saving ? '保存中...' : '保存'}
        </button>

        <button
          type="button"
          disabled={running}
          onClick={onRun}
          className={btnPrimaryCls}
        >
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
