import { useEffect, useRef, useState } from 'react';
import { mediaCatalogApi } from '../../../api/mediaCatalog';
import {
  loadMediaMigrationRules,
  setMediaMigrationRules,
  useMediaCatalogStore,
} from '../../../stores/mediaCatalogStore';
import { notify } from '../../../stores/toastStore';
import type { MediaMigrationRule, RuleEvalReport } from '../../../types/mediaCatalog';
import type { SyncTask } from '../../../types/tasks';
import { emptyDraft, parsePreferredGroups } from './ruleHelpers';

export type RuleRunMode = 'dry' | 'live' | null;

export function useMigrationRulesState(tasks: SyncTask[]) {
  const { rules: cachedRules, rulesLoading: loading } = useMediaCatalogStore();
  const rules = cachedRules ?? [];
  const [editorOpen, setEditorOpen] = useState(false);
  const [draft, setDraft] = useState<MediaMigrationRule>(() => emptyDraft(tasks));
  const [groupsText, setGroupsText] = useState('');
  const [saving, setSaving] = useState(false);
  const [runningModes, setRunningModes] = useState<Record<string, 'dry' | 'live'>>({});
  const [togglingIds, setTogglingIds] = useState<Record<string, boolean>>({});
  const [deletingIds, setDeletingIds] = useState<Record<string, boolean>>({});
  const [previewReport, setPreviewReport] = useState<RuleEvalReport | null>(null);
  const mountedRef = useRef(true);
  const savingRef = useRef(false);
  const runningModesRef = useRef<Map<string, 'dry' | 'live'>>(new Map());
  const togglingSetRef = useRef<Set<string>>(new Set());
  const deletingSetRef = useRef<Set<string>>(new Set());

  useEffect(() => {
    mountedRef.current = true;
    void loadMediaMigrationRules(false);
    return () => {
      mountedRef.current = false;
    };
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

  const closeEditor = () => {
    setEditorOpen(false);
  };

  const closePreview = () => {
    setPreviewReport(null);
  };

  const handleSave = async () => {
    if (savingRef.current) return;
    savingRef.current = true;
    setSaving(true);
    try {
      const payload: MediaMigrationRule = {
        ...draft,
        name: draft.name.trim(),
        cron_expr: draft.cron_expr.trim(),
        dst_subpath: draft.dst_subpath.trim(),
        preferred_groups: parsePreferredGroups(groupsText),
      };
      if (draft.id) {
        await mediaCatalogApi.updateRule(draft.id, payload);
        notify('success', '已更新自动归档规则');
      } else {
        await mediaCatalogApi.createRule(payload);
        notify('success', '已创建自动归档规则');
      }
      if (mountedRef.current) {
        setEditorOpen(false);
      }
      await loadMediaMigrationRules(true);
    } catch (err) {
      notify('error', err instanceof Error ? err.message : '保存规则失败');
    } finally {
      savingRef.current = false;
      if (mountedRef.current) {
        setSaving(false);
      }
    }
  };

  const handleToggleEnabled = async (rule: MediaMigrationRule) => {
    if (togglingSetRef.current.has(rule.id) || deletingSetRef.current.has(rule.id)) return;
    togglingSetRef.current.add(rule.id);
    setTogglingIds((prev) => ({ ...prev, [rule.id]: true }));
    try {
      const updated = await mediaCatalogApi.updateRule(rule.id, {
        ...rule,
        enabled: !rule.enabled,
      });
      if (!mountedRef.current) return;
      setMediaMigrationRules((prev) => prev.map((r) => (r.id === updated.id ? updated : r)));
    } catch (err) {
      notify('error', err instanceof Error ? err.message : '切换启用状态失败');
    } finally {
      togglingSetRef.current.delete(rule.id);
      if (mountedRef.current) {
        setTogglingIds((prev) => {
          const next = { ...prev };
          delete next[rule.id];
          return next;
        });
      }
    }
  };

  const handleDelete = async (rule: MediaMigrationRule) => {
    if (deletingSetRef.current.has(rule.id)) return;
    deletingSetRef.current.add(rule.id);
    setDeletingIds((prev) => ({ ...prev, [rule.id]: true }));
    try {
      await mediaCatalogApi.deleteRule(rule.id);
      if (!mountedRef.current) return;
      setMediaMigrationRules((prev) => prev.filter((r) => r.id !== rule.id));
      if (editorOpen && draft.id === rule.id) {
        setEditorOpen(false);
      }
      notify('success', `已删除规则「${rule.name}」`);
    } catch (err) {
      notify('error', err instanceof Error ? err.message : '删除规则失败');
    } finally {
      deletingSetRef.current.delete(rule.id);
      if (mountedRef.current) {
        setDeletingIds((prev) => {
          const next = { ...prev };
          delete next[rule.id];
          return next;
        });
      }
    }
  };

  const handleRun = async (rule: MediaMigrationRule, dryRun: boolean) => {
    if (runningModesRef.current.has(rule.id) || deletingSetRef.current.has(rule.id)) return;
    const mode: 'dry' | 'live' = dryRun ? 'dry' : 'live';
    runningModesRef.current.set(rule.id, mode);
    setRunningModes((prev) => ({ ...prev, [rule.id]: mode }));
    try {
      const report = await mediaCatalogApi.runRule(rule.id, dryRun);
      if (!mountedRef.current) return;
      if (dryRun) {
        setPreviewReport(report);
      } else {
        notify(
          'success',
          report.approval_batch_id
            ? `命中 ${report.matched_count} 项，已生成待办审批`
            : `命中 ${report.matched_count} 项，已自动迁移 ${report.executed_count} 项`
        );
        await loadMediaMigrationRules(true);
      }
    } catch (err) {
      if (mountedRef.current) {
        notify('error', err instanceof Error ? err.message : '执行规则失败');
      }
    } finally {
      runningModesRef.current.delete(rule.id);
      if (mountedRef.current) {
        setRunningModes((prev) => {
          const next = { ...prev };
          delete next[rule.id];
          return next;
        });
      }
    }
  };

  return {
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
  };
}
