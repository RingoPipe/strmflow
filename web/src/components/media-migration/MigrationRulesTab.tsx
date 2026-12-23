import { useEffect, useState } from 'react';
import { Clock, FlaskConical, Loader2, Pencil, Play, Plus, Trash2 } from 'lucide-react';
import { mediaCatalogApi } from '../../api/mediaCatalog';
import { notify } from '../../stores/toastStore';
import { Modal } from '../ui/Modal';
import type {
  MediaMigrationCompletionScope,
  MediaMigrationExecutionMode,
  MediaMigrationGranularity,
  MediaMigrationRule,
  MediaMigrationVersionPolicy,
  RuleEvalReport,
  SharedMetaSyncMode,
} from '../../types/mediaCatalog';
import type { SyncTask } from '../../types/tasks';
import { cn } from './cn';

interface MigrationRulesTabProps {
  tasks: SyncTask[];
}

function emptyDraft(tasks: SyncTask[]): MediaMigrationRule {
  return {
    id: '',
    name: '',
    enabled: true,
    src_task_id: tasks[0]?.id ?? '',
    dst_task_id: tasks[1]?.id ?? tasks[0]?.id ?? '',
    dst_subpath: '',
    granularity: 'season',
    completion_scope: 'season_ended',
    version_policy: 'all_versions',
    preferred_groups: [],
    quiet_days: 7,
    conflict_policy: 'skip_existing',
    shared_meta_mode: 'copy',
    refresh_emby: true,
    refresh_rclone: true,
    execution_mode: 'approval',
    cron_expr: '0 4 * * *',
    last_run_at: null,
    last_summary: '',
  };
}

export function MigrationRulesTab({ tasks }: MigrationRulesTabProps) {
  const [rules, setRules] = useState<MediaMigrationRule[]>([]);
  const [loading, setLoading] = useState(true);
  const [editorOpen, setEditorOpen] = useState(false);
  const [draft, setDraft] = useState<MediaMigrationRule>(() => emptyDraft(tasks));
  const [groupsText, setGroupsText] = useState('');
  const [saving, setSaving] = useState(false);
  const [runningId, setRunningId] = useState<string | null>(null);
  const [previewReport, setPreviewReport] = useState<RuleEvalReport | null>(null);

  const taskNameById = new Map(tasks.map((t) => [t.id, t.name]));

  const loadRules = async () => {
    setLoading(true);
    try {
      const list = await mediaCatalogApi.listRules();
      setRules(list);
    } catch (err) {
      notify('error', err instanceof Error ? err.message : '加载自动归档规则失败');
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    void loadRules();
  }, []);

  const openCreate = () => {
    const next = emptyDraft(tasks);
    setDraft(next);
    setGroupsText('');
    setEditorOpen(true);
  };

  const openEdit = (rule: MediaMigrationRule) => {
    setDraft({ ...rule });
    setGroupsText(rule.preferred_groups.join(', '));
    setEditorOpen(true);
  };

  const handleSave = async () => {
    setSaving(true);
    try {
      const payload: MediaMigrationRule = {
        ...draft,
        preferred_groups: groupsText
          .split(/[,，;\n]/)
          .map((s) => s.trim())
          .filter(Boolean),
      };
      if (draft.id) {
        await mediaCatalogApi.updateRule(draft.id, payload);
        notify('success', '已更新自动归档规则');
      } else {
        await mediaCatalogApi.createRule(payload);
        notify('success', '已创建自动归档规则');
      }
      setEditorOpen(false);
      await loadRules();
    } catch (err) {
      notify('error', err instanceof Error ? err.message : '保存规则失败');
    } finally {
      setSaving(false);
    }
  };

  const handleToggleEnabled = async (rule: MediaMigrationRule) => {
    try {
      const updated = await mediaCatalogApi.updateRule(rule.id, {
        ...rule,
        enabled: !rule.enabled,
      });
      setRules((prev) => prev.map((r) => (r.id === updated.id ? updated : r)));
    } catch (err) {
      notify('error', err instanceof Error ? err.message : '切换启用状态失败');
    }
  };

  const handleDelete = async (rule: MediaMigrationRule) => {
    try {
      await mediaCatalogApi.deleteRule(rule.id);
      setRules((prev) => prev.filter((r) => r.id !== rule.id));
      notify('success', `已删除规则「${rule.name}」`);
    } catch (err) {
      notify('error', err instanceof Error ? err.message : '删除规则失败');
    }
  };

  const handleRun = async (rule: MediaMigrationRule, dryRun: boolean) => {
    setRunningId(rule.id);
    try {
      const report = await mediaCatalogApi.runRule(rule.id, dryRun);
      if (dryRun) {
        setPreviewReport(report);
      } else {
        notify(
          'success',
          report.approval_batch_id
            ? `命中 ${report.matched_count} 项，已生成待办审批`
            : `命中 ${report.matched_count} 项，已自动迁移 ${report.executed_count} 项`
        );
        await loadRules();
      }
    } catch (err) {
      notify('error', err instanceof Error ? err.message : '执行规则失败');
    } finally {
      setRunningId(null);
    }
  };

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
          className="inline-flex items-center gap-1.5 rounded-lg bg-emerald-600 px-3.5 py-1.5 text-xs font-semibold text-white hover:bg-emerald-700"
        >
          <Plus className="w-3.5 h-3.5" />
          新建自动归档规则
        </button>
      </div>

      {loading ? (
        <div className="flex items-center justify-center py-12 text-sm text-ink-muted gap-2">
          <Loader2 className="w-4 h-4 animate-spin" />
          加载自动归档规则...
        </div>
      ) : rules.length === 0 ? (
        <div className="rounded-2xl border border-dashed border-border-default bg-surface-card p-10 text-center space-y-2">
          <div className="text-sm font-medium text-ink-primary">暂无自动归档规则</div>
          <div className="text-xs text-ink-muted">
            点击上方按钮创建规则，例如「追新动漫 → 完结动漫（单季完结且全版本齐集 →
            生成待办审批）」。
          </div>
        </div>
      ) : (
        <div className="grid grid-cols-1 lg:grid-cols-2 gap-3.5">
          {rules.map((rule) => {
            const busy = runningId === rule.id;
            return (
              <div
                key={rule.id}
                className="rounded-2xl border border-border-default bg-surface-card p-4 space-y-3"
              >
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <div className="flex items-center gap-2">
                      <span className="truncate text-sm font-semibold text-ink-primary">
                        {rule.name}
                      </span>
                      <span
                        className={cn(
                          'rounded-md px-2 py-0.5 text-[10px] font-semibold',
                          rule.execution_mode === 'auto'
                            ? 'bg-status-success-bg text-ink-success'
                            : 'bg-surface-subtle text-ink-secondary'
                        )}
                      >
                        {rule.execution_mode === 'auto' ? '直接自动迁移' : '生成待办审批'}
                      </span>
                    </div>
                    <div className="mt-1 text-xs text-ink-secondary">
                      {taskNameById.get(rule.src_task_id) ?? rule.src_task_id} →{' '}
                      {taskNameById.get(rule.dst_task_id) ?? rule.dst_task_id}
                      {rule.dst_subpath ? ` / ${rule.dst_subpath}` : ''}
                    </div>
                  </div>
                  <label className="inline-flex items-center gap-1.5 text-xs text-ink-muted cursor-pointer">
                    <input
                      type="checkbox"
                      checked={rule.enabled}
                      onChange={() => void handleToggleEnabled(rule)}
                    />
                    启用
                  </label>
                </div>

                <div className="flex flex-wrap items-center gap-1.5 text-[11px] text-ink-muted">
                  <span className="rounded-md bg-surface-subtle px-2 py-0.5">
                    粒度：
                    {rule.granularity === 'version'
                      ? '按单一版本'
                      : rule.granularity === 'season'
                        ? '按单季'
                        : '整部剧集'}
                  </span>
                  <span className="rounded-md bg-surface-subtle px-2 py-0.5">
                    完结：{rule.completion_scope === 'series_ended' ? '全剧完结' : '本季完结'}
                  </span>
                  <span className="rounded-md bg-surface-subtle px-2 py-0.5">
                    版本：
                    {rule.version_policy === 'all_versions'
                      ? '全版本齐集'
                      : rule.version_policy === 'preferred_groups'
                        ? `优先组 (${rule.preferred_groups.join('/') || '任意'})`
                        : `任一版本 + 静默 ${rule.quiet_days} 天`}
                  </span>
                  {rule.granularity !== 'series' && (
                    <span className="rounded-md bg-surface-subtle px-2 py-0.5">
                      整体元数据：
                      {(rule.shared_meta_mode ?? 'copy') === 'skip'
                        ? '不同步（Emby 自刷）'
                        : '复制两边保留'}
                    </span>
                  )}
                  {rule.cron_expr && (
                    <span className="inline-flex items-center gap-1 rounded-md bg-surface-subtle px-2 py-0.5 font-mono">
                      <Clock className="w-3 h-3" />
                      {rule.cron_expr}
                    </span>
                  )}
                </div>

                {rule.last_summary && (
                  <div className="rounded-lg bg-surface-subtle/60 px-2.5 py-1.5 text-[11px] text-ink-secondary">
                    最近执行：{rule.last_summary}
                  </div>
                )}

                <div className="flex flex-wrap items-center justify-end gap-2 pt-1 border-t border-border-subtle">
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => void handleRun(rule, true)}
                    className="inline-flex items-center gap-1 rounded-lg border border-border-default bg-surface-card px-2.5 py-1 text-xs text-ink-secondary hover:bg-surface-hover disabled:opacity-50"
                  >
                    {busy ? (
                      <Loader2 className="w-3 h-3 animate-spin" />
                    ) : (
                      <FlaskConical className="w-3 h-3" />
                    )}
                    模拟演练
                  </button>
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => void handleRun(rule, false)}
                    className="inline-flex items-center gap-1 rounded-lg border border-emerald-500/40 bg-emerald-500/10 px-2.5 py-1 text-xs font-medium text-emerald-700 dark:text-emerald-300 hover:bg-emerald-500/20 disabled:opacity-50"
                  >
                    <Play className="w-3 h-3" />
                    立即执行
                  </button>
                  <button
                    type="button"
                    onClick={() => openEdit(rule)}
                    className="inline-flex items-center gap-1 rounded-lg border border-border-default bg-surface-card px-2.5 py-1 text-xs text-ink-secondary hover:bg-surface-hover"
                  >
                    <Pencil className="w-3 h-3" />
                    编辑
                  </button>
                  <button
                    type="button"
                    onClick={() => void handleDelete(rule)}
                    className="inline-flex items-center gap-1 rounded-lg border border-rose-500/30 bg-rose-500/10 px-2.5 py-1 text-xs text-rose-600 dark:text-rose-400 hover:bg-rose-500/20"
                  >
                    <Trash2 className="w-3 h-3" />
                    删除
                  </button>
                </div>
              </div>
            );
          })}
        </div>
      )}

      <Modal
        open={editorOpen}
        title={draft.id ? '编辑自动归档规则' : '新建自动归档规则'}
        widthCls="max-w-xl"
        busy={saving}
        onClose={() => setEditorOpen(false)}
        footer={
          <>
            <button
              type="button"
              onClick={() => setEditorOpen(false)}
              className="rounded-lg border border-border-default bg-surface-card px-3.5 py-1.5 text-xs text-ink-secondary"
            >
              取消
            </button>
            <button
              type="button"
              disabled={saving || !draft.name.trim() || !draft.src_task_id || !draft.dst_task_id}
              onClick={() => void handleSave()}
              className="inline-flex items-center gap-1.5 rounded-lg bg-emerald-600 px-4 py-1.5 text-xs font-semibold text-white hover:bg-emerald-700 disabled:opacity-50"
            >
              {saving && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
              保存规则
            </button>
          </>
        }
      >
        <div className="space-y-3.5 text-xs">
          <label className="block space-y-1">
            <span className="text-ink-muted">规则名称</span>
            <input
              type="text"
              value={draft.name}
              onChange={(e) => setDraft({ ...draft, name: e.target.value })}
              placeholder="例如：追新番单季完结自动归档"
              className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-3 py-1.5 text-ink-primary"
            />
          </label>

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
            <label className="block space-y-1">
              <span className="text-ink-muted">源同步任务</span>
              <select
                value={draft.src_task_id}
                onChange={(e) => setDraft({ ...draft, src_task_id: e.target.value })}
                className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 py-1.5 text-ink-primary"
              >
                {tasks.map((t) => (
                  <option key={t.id} value={t.id}>
                    {t.name}
                  </option>
                ))}
              </select>
            </label>
            <label className="block space-y-1">
              <span className="text-ink-muted">目标同步任务</span>
              <select
                value={draft.dst_task_id}
                onChange={(e) => setDraft({ ...draft, dst_task_id: e.target.value })}
                className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 py-1.5 text-ink-primary"
              >
                {tasks.map((t) => (
                  <option key={t.id} value={t.id}>
                    {t.name}
                  </option>
                ))}
              </select>
            </label>
          </div>

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
            <label className="block space-y-1">
              <span className="text-ink-muted">迁移粒度</span>
              <select
                value={draft.granularity}
                onChange={(e) =>
                  setDraft({ ...draft, granularity: e.target.value as MediaMigrationGranularity })
                }
                className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 py-1.5 text-ink-primary"
              >
                <option value="season">按单季目录迁移（适合多季连载）</option>
                <option value="version">按单一版本迁移（仅迁齐集制作组，保留其他版本）</option>
                <option value="series">迁移整部剧集目录</option>
              </select>
            </label>
            <label className="block space-y-1">
              <span className="text-ink-muted">完结判定条件</span>
              <select
                value={draft.completion_scope}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    completion_scope: e.target.value as MediaMigrationCompletionScope,
                  })
                }
                className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 py-1.5 text-ink-primary"
              >
                <option value="season_ended">本季完结（官方末集已播）</option>
                <option value="series_ended">全剧完结（TMDB Ended/Canceled）</option>
              </select>
            </label>
          </div>

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
            <label className="block space-y-1">
              <span className="text-ink-muted">多版本齐集策略</span>
              <select
                value={draft.version_policy}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    version_policy: e.target.value as MediaMigrationVersionPolicy,
                  })
                }
                className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 py-1.5 text-ink-primary"
              >
                <option value="all_versions">全部已有版本均齐集</option>
                <option value="preferred_groups">指定优先制作组齐集</option>
                <option value="any_version_quiet_days">任一版本齐集 + 连续静默 N 天</option>
              </select>
            </label>

            <label className="block space-y-1">
              <span className="text-ink-muted">执行方式</span>
              <select
                value={draft.execution_mode}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    execution_mode: e.target.value as MediaMigrationExecutionMode,
                  })
                }
                className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 py-1.5 text-ink-primary"
              >
                <option value="approval">生成待办审批（安全推荐）</option>
                <option value="auto">直接自动无损迁移</option>
              </select>
            </label>
          </div>

          {draft.version_policy === 'preferred_groups' && (
            <label className="block space-y-1">
              <span className="text-ink-muted">优先制作组关键词（逗号分隔）</span>
              <input
                type="text"
                value={groupsText}
                onChange={(e) => setGroupsText(e.target.value)}
                placeholder="例如：LoliHouse, VCB-Studio, ANi"
                className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-3 py-1.5 text-ink-primary"
              />
            </label>
          )}

          {draft.version_policy === 'any_version_quiet_days' && (
            <label className="block space-y-1">
              <span className="text-ink-muted">静默等待天数（天）</span>
              <input
                type="number"
                min={0}
                max={90}
                value={draft.quiet_days}
                onChange={(e) => setDraft({ ...draft, quiet_days: Number(e.target.value) || 0 })}
                className="w-32 rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-3 py-1.5 text-ink-primary tabular-nums"
              />
            </label>
          )}

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
            <label className="block space-y-1">
              <span className="text-ink-muted">共享整体元数据策略（单季/单版本）</span>
              <select
                aria-label="规则共享整体元数据策略"
                value={draft.shared_meta_mode ?? 'copy'}
                onChange={(e) =>
                  setDraft({ ...draft, shared_meta_mode: e.target.value as SharedMetaSyncMode })
                }
                className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 py-1.5 text-ink-primary"
              >
                <option value="copy">复制到目标，源与目标均保留（推荐）</option>
                <option value="skip">不同步整体元数据（由 Emby 自行刮削）</option>
              </select>
            </label>
            <label className="block space-y-1">
              <span className="text-ink-muted">同名元数据冲突策略</span>
              <select
                aria-label="规则元数据冲突策略"
                value={draft.conflict_policy}
                onChange={(e) => setDraft({ ...draft, conflict_policy: e.target.value })}
                className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 py-1.5 text-ink-primary"
              >
                <option value="skip_existing">保留目标已有（推荐）</option>
                <option value="keep_newer">保留修改时间较新</option>
                <option value="overwrite">覆盖目标元数据</option>
              </select>
            </label>
          </div>

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
            <label className="block space-y-1">
              <span className="text-ink-muted">定时扫描 Cron（留空则仅手动/工作流触发）</span>
              <input
                type="text"
                value={draft.cron_expr}
                onChange={(e) => setDraft({ ...draft, cron_expr: e.target.value })}
                placeholder="0 4 * * *"
                className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-3 py-1.5 font-mono text-ink-primary"
              />
            </label>
            <label className="block space-y-1">
              <span className="text-ink-muted">目标子目录（可选）</span>
              <input
                type="text"
                value={draft.dst_subpath}
                onChange={(e) => setDraft({ ...draft, dst_subpath: e.target.value })}
                placeholder="留空则直接放入目标任务根目录"
                className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-3 py-1.5 text-ink-primary"
              />
            </label>
          </div>
        </div>
      </Modal>

      <Modal
        open={previewReport !== null}
        title={`模拟演练结果：${previewReport?.rule_name ?? ''}`}
        widthCls="max-w-lg"
        onClose={() => setPreviewReport(null)}
        footer={
          <button
            type="button"
            onClick={() => setPreviewReport(null)}
            className="rounded-lg bg-emerald-600 px-4 py-1.5 text-xs font-semibold text-white"
          >
            关闭
          </button>
        }
      >
        {previewReport && (
          <div className="space-y-3 text-xs">
            <div className="text-ink-secondary">
              共命中{' '}
              <strong className="text-ink-primary tabular-nums">
                {previewReport.matched_count}
              </strong>{' '}
              项可归档媒体（演练模式未改动网盘和本地文件）。
            </div>
            {previewReport.candidates.length === 0 ? (
              <div className="rounded-xl border border-dashed border-border-default p-6 text-center text-ink-muted">
                当前暂无满足完结与多版本齐集条件的条目
              </div>
            ) : (
              <ul className="divide-y divide-border-subtle rounded-xl border border-border-default bg-surface-subtle/40">
                {previewReport.candidates.map((c) => (
                  <li
                    key={c.item_key}
                    className="px-3 py-2 flex items-center justify-between gap-2"
                  >
                    <span className="font-medium text-ink-primary truncate">{c.title}</span>
                    <span className="shrink-0 text-ink-muted">{c.summary}</span>
                  </li>
                ))}
              </ul>
            )}
          </div>
        )}
      </Modal>
    </div>
  );
}
