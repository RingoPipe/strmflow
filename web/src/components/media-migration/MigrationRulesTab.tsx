import { Loader2, Plus } from 'lucide-react';
import type { SyncTask } from '../../types/tasks';
import { MigrationRuleCard } from './migration-rules/MigrationRuleCard';
import { RuleEditorModal } from './migration-rules/RuleEditorModal';
import { RulePreviewModal } from './migration-rules/RulePreviewModal';
import { useMigrationRulesState } from './migration-rules/useMigrationRulesState';

interface MigrationRulesTabProps {
  tasks: SyncTask[];
}

export function MigrationRulesTab({ tasks }: MigrationRulesTabProps) {
  const {
    cachedRules,
    rules,
    loading,
    editorOpen,
    draft,
    setDraft,
    groupsText,
    setGroupsText,
    saving,
    runningModes,
    togglingIds,
    deletingIds,
    previewReport,
    openCreate,
    openEdit,
    closeEditor,
    closePreview,
    handleSave,
    handleToggleEnabled,
    handleDelete,
    handleRun,
  } = useMigrationRulesState(tasks);

  const taskNameById = new Map(tasks.map((t) => [t.id, t.name]));

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <p className="text-xs text-ink-muted">
          按 Cron
          定时扫描源任务的官方完结与多版本齐集进度，支持生成待办审批或直接自动无损归档，也可在「工作流编排」中通过
          media_migrate 节点串联通知。
        </p>
        <button
          type="button"
          onClick={openCreate}
          className="sf-btn-primary inline-flex items-center gap-1.5 rounded-lg border px-3.5 py-1.5 text-xs font-semibold focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ink-primary"
        >
          <Plus className="w-3.5 h-3.5" aria-hidden="true" />
          新建自动归档规则
        </button>
      </div>

      {loading && cachedRules === null ? (
        <div
          role="status"
          aria-live="polite"
          className="flex items-center justify-center py-12 text-sm text-ink-muted gap-2"
        >
          <Loader2 className="w-4 h-4 animate-spin" aria-hidden="true" />
          加载自动归档规则...
        </div>
      ) : rules.length === 0 ? (
        <div className="rounded-xl border border-dashed border-border-default surface-card p-10 text-center space-y-2">
          <div className="text-sm font-medium text-ink-primary">暂无自动归档规则</div>
          <div className="text-xs text-ink-muted">
            点击上方按钮创建规则，例如「追新动漫 → 完结动漫（单季完结且全版本齐集 →
            生成待办审批）」。
          </div>
        </div>
      ) : (
        <div className="grid grid-cols-1 lg:grid-cols-2 gap-3.5">
          {rules.map((rule) => {
            const ruleRunningMode = runningModes[rule.id] ?? null;
            return (
              <MigrationRuleCard
                key={rule.id}
                rule={rule}
                taskNameById={taskNameById}
                busy={ruleRunningMode !== null}
                runningMode={ruleRunningMode}
                toggling={Boolean(togglingIds[rule.id])}
                deleting={Boolean(deletingIds[rule.id])}
                onToggleEnabled={(r) => void handleToggleEnabled(r)}
                onDryRun={(r) => void handleRun(r, true)}
                onRunNow={(r) => void handleRun(r, false)}
                onEdit={openEdit}
                onDelete={(r) => void handleDelete(r)}
              />
            );
          })}
        </div>
      )}

      <RuleEditorModal
        open={editorOpen}
        draft={draft}
        groupsText={groupsText}
        saving={saving}
        tasks={tasks}
        onDraftChange={setDraft}
        onGroupsTextChange={setGroupsText}
        onClose={closeEditor}
        onSave={() => void handleSave()}
      />

      <RulePreviewModal report={previewReport} onClose={closePreview} />
    </div>
  );
}
