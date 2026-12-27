import { useId } from 'react';
import { LayoutTemplate, Plus } from 'lucide-react';
import type { DriveRecord } from '../../types/drives';
import type { SyncTask } from '../../types/tasks';
import type { WorkflowDefinition } from '../../types/workflows';
import { SkeletonListRows } from '../ui/Status';
import { StatusDotLabel } from '../ui/PrecisionPrimitives';
import { btnSecondaryCls } from '../ui/styles';
import { buildStarterTemplate } from './starterTemplates';

export function WorkflowListSidebar({
  workflows,
  activeId,
  loading = false,
  showTemplates,
  drives,
  tasks,
  onToggleTemplates,
  onSelectWorkflow,
  onCreateWorkflow,
}: {
  workflows: WorkflowDefinition[];
  activeId: string;
  loading?: boolean;
  showTemplates: boolean;
  drives: DriveRecord[];
  tasks: SyncTask[];
  onToggleTemplates: () => void;
  onSelectWorkflow: (wf: WorkflowDefinition) => void;
  onCreateWorkflow: (template?: Partial<WorkflowDefinition>) => void;
}) {
  const headingId = useId();
  const templatesId = useId();
  const showSkeleton = loading && workflows.length === 0;
  return (
    <section
      aria-labelledby={headingId}
      className="w-full lg:w-64 flex-1 min-h-0 shrink-0 flex flex-col rounded-xl border border-border-subtle bg-surface-sidebar overflow-hidden"
    >
      <div className="p-3 border-b border-border-subtle flex items-center justify-between gap-2">
        <h2 id={headingId} className="text-xs font-semibold text-ink-primary tabular-nums">
          {showSkeleton ? '工作流列表' : `工作流列表 (${workflows.length})`}
        </h2>
        <div className="flex items-center gap-1.5 lg:gap-1">
          <button
            type="button"
            title="从模板创建"
            aria-expanded={showTemplates}
            aria-controls={showTemplates ? templatesId : undefined}
            onClick={onToggleTemplates}
            className="inline-flex items-center justify-center gap-1 rounded-md border border-control-border bg-surface-card px-2.5 lg:px-2 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 lg:h-6 text-xs lg:text-[11px] leading-none text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary transition-colors"
          >
            <LayoutTemplate className="h-3 w-3 text-ink-muted shrink-0" aria-hidden="true" /> 模板
          </button>
          <button
            type="button"
            title="新建空白工作流"
            aria-label="新建空白工作流"
            onClick={() => onCreateWorkflow()}
            className="inline-flex items-center justify-center rounded-md bg-surface-accent min-h-[44px] min-w-[44px] h-11 w-11 lg:min-h-6 lg:min-w-6 lg:h-6 lg:w-6 lg:p-1 text-ink-accent hover:opacity-90 transition-opacity"
          >
            <Plus className="h-4 w-4 lg:h-3.5 lg:w-3.5" aria-hidden="true" />
          </button>
        </div>
      </div>

      {showTemplates && (
        <div
          id={templatesId}
          className="p-2.5 border-b border-border-subtle bg-surface-subtle/60 space-y-1.5 text-xs"
        >
          <div className="text-[11px] font-medium text-ink-secondary">一键导入内置模板：</div>
          <button
            type="button"
            onClick={() => onCreateWorkflow(buildStarterTemplate('nightly_tree', drives, tasks))}
            className="w-full text-left rounded-md border border-border-subtle bg-surface-card px-2.5 py-1.5 hover:border-border-strong transition-colors"
          >
            <div className="font-medium text-ink-primary">每晚定时拉树 → 树同步 → 通知</div>
            <div className="text-[10px] text-ink-muted">Cron 03:00 + 条件分支判断变更</div>
          </button>
          <button
            type="button"
            onClick={() => onCreateWorkflow(buildStarterTemplate('webhook_dedupe', drives, tasks))}
            className="w-full text-left rounded-md border border-border-subtle bg-surface-card px-2.5 py-1.5 hover:border-border-strong transition-colors"
          >
            <div className="font-medium text-ink-primary">Webhook 触发重名体检</div>
            <div className="text-[10px] text-ink-muted">接口触发 + 整合预览 + 告警通知</div>
          </button>
          <button
            type="button"
            onClick={() => onCreateWorkflow(buildStarterTemplate('push_chain', drives, tasks))}
            className="w-full text-left rounded-md border border-border-subtle bg-surface-card px-2.5 py-1.5 hover:border-border-strong transition-colors"
          >
            <div className="font-medium text-ink-primary">Push 后并行刷缓存 + 通知</div>
            <div className="text-[10px] text-ink-muted">内部事件 + 延时 + 并行分支 + 汇合</div>
          </button>
        </div>
      )}

      <div className="flex-1 overflow-y-auto max-h-64 lg:max-h-none p-2 space-y-1">
        {showSkeleton ? (
          <SkeletonListRows
            rows={5}
            variant="card"
            label="加载工作流列表..."
            className="space-y-2 p-1"
          />
        ) : workflows.length === 0 ? (
          <div className="py-10 px-3 text-center text-xs text-ink-muted space-y-2">
            <div>还没有工作流</div>
            <button
              type="button"
              onClick={() => onCreateWorkflow(buildStarterTemplate('nightly_tree', drives, tasks))}
              className={btnSecondaryCls}
            >
              <LayoutTemplate className="h-3.5 w-3.5" aria-hidden="true" /> 导入示例模板
            </button>
          </div>
        ) : (
          workflows.map((w) => {
            const active = w.id === activeId;
            return (
              <button
                key={w.id}
                type="button"
                aria-current={active ? 'true' : undefined}
                onClick={() => onSelectWorkflow(w)}
                className={`w-full text-left rounded-lg border px-2.5 py-2 transition-colors ${
                  active
                    ? 'border-border-default bg-surface-card sf-row-selected'
                    : 'border-transparent hover:bg-surface-subtle'
                }`}
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="truncate text-xs font-semibold text-ink-primary">{w.name}</span>
                  <StatusDotLabel
                    tone={w.enabled ? 'good' : 'neutral'}
                    label={w.enabled ? '已启用' : '已停用'}
                    className="shrink-0"
                  />
                </div>
                <div className="mt-1 flex items-center justify-between text-[10px] text-ink-muted">
                  <span className="tabular-nums">
                    {w.nodes.length} 节点 · {w.edges.length} 连线
                  </span>
                  <span className="truncate max-w-[110px]">{w.last_status || '未运行'}</span>
                </div>
              </button>
            );
          })
        )}
      </div>
    </section>
  );
}
