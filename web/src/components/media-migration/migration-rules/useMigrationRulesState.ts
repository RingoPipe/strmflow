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
import { emptyDraft, parsePreferredGroups, validateRuleDraft } from './ruleHelpers';

export type RuleRunMode = 'dry' | 'live' | null;

export function useMigrationRulesState(tasks: SyncTask[]) {
  const { rules: cachedRules, rulesLoading: loading } = useMediaCatalogStore();
  const rules = Array.isArray(cachedRules) ? cachedRules : [];
  const [editorOpen, setEditorOpen] = useState(false);
  const [draft, setDraft] = useState<MediaMigrationRule>(() => emptyDraft(tasks));
  const [groupsText, setGroupsText] = useState('');
  const [saving, setSaving] = useState(false);
  const [runningId, setRunningId] = useState<string | null>(null);
  const [runningMode, setRunningMode] = useState<RuleRunMode>(null);
  const [togglingIds, setTogglingIds] = useState<Record<string, boolean>>({});
  const [deletingIds, setDeletingIds] = useState<Record<string, boolean>>({});
  const [previewReport, setPreviewReport] = useState<RuleEvalReport | null>(null);
  const mountedRef = useRef(true);
  const savingRef = useRef(false);
  const runSeqRef = useRef(0);
  const runningRuleIdRef = useRef<string | null>(null);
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
    setGroupsText(Array.isArray(rule.preferred_groups) ? rule.preferred_groups.join(', ') : '');
    setEditorOpen(true);
  };

  const closeEditor = () => {
    if (savingRef.current) return;
    setEditorOpen(false);
  };

  const closePreview = () => {
    setPreviewReport(null);
  };

  const handleSave = async () => {
    if (savingRef.current) return;
    const validation = validateRuleDraft(draft);
    if (!validation.valid) {
      notify('error', validation.error ?? '规则参数无效');
      return;
    }
    savingRef.current = true;
    setSaving(true);
    try {
      const payload: MediaMigrationRule = {
        ...draft,
        name: draft.name.trim(),
        cron_expr: (draft.cron_expr ?? '').trim(),
        dst_subpath: (draft.dst_subpath ?? '').trim(),
        preferred_groups: parsePreferredGroups(groupsText),
      };
      if (draft.id) {
        await mediaCatalogApi.updateRule(draft.id, payload);
        if (mountedRef.current) {
          notify('success', '已更新自动归档规则');
        }
      } else {
        await mediaCatalogApi.createRule(payload);
        if (mountedRef.current) {
          notify('success', '已创建自动归档规则');
        }
      }
      if (mountedRef.current) {
        setEditorOpen(false);
      }
      await loadMediaMigrationRules(true);
    } catch (err) {
      if (mountedRef.current) {
        notify('error', err instanceof Error ? err.message : '保存规则失败');
      }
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
      if (mountedRef.current) {
        notify('error', err instanceof Error ? err.message : '切换启用状态失败');
      }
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
      if (mountedRef.current) {
        notify('error', err instanceof Error ? err.message : '删除规则失败');
      }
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
    if (runningRuleIdRef.current === rule.id || deletingSetRef.current.has(rule.id)) return;
    const seq = ++runSeqRef.current;
    runningRuleIdRef.current = rule.id;
    setRunningId(rule.id);
    setRunningMode(dryRun ? 'dry' : 'live');
    try {
      const report = await mediaCatalogApi.runRule(rule.id, dryRun);
      if (!mountedRef.current || seq !== runSeqRef.current) return;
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
      if (!mountedRef.current || seq !== runSeqRef.current) return;
      notify('error', err instanceof Error ? err.message : '执行规则失败');
    } finally {
      if (seq === runSeqRef.current) {
        runningRuleIdRef.current = null;
        if (mountedRef.current) {
          setRunningId(null);
          setRunningMode(null);
        }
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
    runningId,
    runningMode,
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
