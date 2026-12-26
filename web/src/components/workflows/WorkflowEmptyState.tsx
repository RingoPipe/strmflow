import { LayoutTemplate, Plus } from 'lucide-react';
import type { DriveRecord } from '../../types/drives';
import type { SyncTask } from '../../types/tasks';
import type { WorkflowDefinition } from '../../types/workflows';
import { btnPrimaryCls, btnSecondaryCls } from '../ui/styles';
import { buildStarterTemplate } from './starterTemplates';

export function WorkflowEmptyState({
  drives,
  tasks,
  onCreateWorkflow,
}: {
  drives: DriveRecord[];
  tasks: SyncTask[];
  onCreateWorkflow: (template?: Partial<WorkflowDefinition>) => void;
}) {
  return (
    <div className="flex-1 flex flex-col items-center justify-center rounded-xl border border-dashed border-border-strong bg-surface-card/60 p-8 text-center space-y-3">
      <div className="text-sm font-semibold text-slate-800 dark:text-zinc-200">
        可视化 DAG 工作流编排
      </div>
      <p className="max-w-md text-xs text-ink-muted">
        通过拖拽节点与连线，将定时任务、Webhook
        回调、内部事件与全量拉树、树同步、重名整合、条件分支、并行刷缓存和通知自由串联。
      </p>
      <div className="flex flex-wrap items-center justify-center gap-2">
        <button
          type="button"
          onClick={() => onCreateWorkflow(buildStarterTemplate('nightly_tree', drives, tasks))}
          className={btnPrimaryCls}
        >
          <LayoutTemplate className="h-3.5 w-3.5" aria-hidden="true" /> 创建「每晚拉树 +
          树同步」模板
        </button>
        <button type="button" onClick={() => onCreateWorkflow()} className={btnSecondaryCls}>
          <Plus className="h-3.5 w-3.5" aria-hidden="true" /> 新建空白画布
        </button>
      </div>
    </div>
  );
}
