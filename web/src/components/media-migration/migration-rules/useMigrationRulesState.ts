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

export function useMigrationRulesState(tasks: SyncTask[]) {
  const { rules: cachedRules, rulesLoading: loading } = useMediaCatalogStore();
  const rules = cachedRules ?? [];
  const [editorOpen, setEditorOpen] = useState(false);
  const [draft, setDraft] = useState<MediaMigrationRule>(() => emptyDraft(tasks));
  const [groupsText, setGroupsText] = useState('');
  const [saving, setSaving] = useState(false);
  const [runningId, setRunningId] = useState<string | null>(null);
  const [previewReport, setPreviewReport] = useState<RuleEvalReport | null>(null);
  const mountedRef = useRef(true);
  const runSeqRef = useRef(0);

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
    const validation = validateRuleDraft(draft);
    if (!validation.valid) {
      notify('error', validation.error ?? '规则参数无效');
      return;
    }
    setSaving(true);
    try {
      const payload: MediaMigrationRule = {
        ...draft,
        name: draft.name.trim(),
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
      if (mountedRef.current) {
        setSaving(false);
      }
    }
  };

  const handleToggleEnabled = async (rule: MediaMigrationRule) => {
    try {
      const updated = await mediaCatalogApi.updateRule(rule.id, {
        ...rule,
        enabled: !rule.enabled,
      });
      setMediaMigrationRules((prev) => prev.map((r) => (r.id === updated.id ? updated : r)));
    } catch (err) {
      notify('error', err instanceof Error ? err.message : '切换启用状态失败');
    }
  };

  const handleDelete = async (rule: MediaMigrationRule) => {
    try {
      await mediaCatalogApi.deleteRule(rule.id);
      setMediaMigrationRules((prev) => prev.filter((r) => r.id !== rule.id));
      notify('success', `已删除规则「${rule.name}」`);
    } catch (err) {
      notify('error', err instanceof Error ? err.message : '删除规则失败');
    }
  };

  const handleRun = async (rule: MediaMigrationRule, dryRun: boolean) => {
    const seq = ++runSeqRef.current;
    setRunningId(rule.id);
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
      if (mountedRef.current && seq === runSeqRef.current) {
        setRunningId(null);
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
