import { useEffect, useMemo, useReducer, useRef } from 'react';
import type { FmBatchRenameRule, FmEntry } from '../../../types/filemanager';
import { isAbortError } from '../../../api/client';
import { fileManagerApi } from '../../../api/filemanager';
import { notify } from '../../../stores/toastStore';
import { getErrorMessage } from '../../../utils/error';
import { buildBatchRenameRulePayload } from './batch-rename/batchRenameRulePayload';
import {
  batchRenameReducer,
  initialBatchRenameState,
  isBatchRenameRuleDirty,
  type BatchRenameMode,
  type BatchRenameRuleState,
  type SetBatchRenameRuleField,
} from './batch-rename/batchRenameState';

export type { BatchRenameMode, BatchRenameRuleState, SetBatchRenameRuleField };

export function useBatchRename({
  medium,
  driveId,
  items,
  onClose,
  onDone,
}: {
  medium: string;
  driveId: string;
  items: FmEntry[];
  onClose: () => void;
  onDone: () => void;
}) {
  const [state, dispatch] = useReducer(batchRenameReducer, initialBatchRenameState);
  const { rule: ruleState, rows, loading, previewErr, executing } = state;
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const setRuleField = <K extends keyof BatchRenameRuleState>(
    field: K,
    value: BatchRenameRuleState[K]
  ) => {
    dispatch({ type: 'SET_RULE_PATCH', patch: { [field]: value } });
  };

  const rule: FmBatchRenameRule = useMemo(
    () => buildBatchRenameRulePayload(ruleState),
    [ruleState]
  );

  useEffect(() => {
    const controller = new AbortController();
    dispatch({ type: 'PREVIEW_START' });
    const timer = setTimeout(async () => {
      if (controller.signal.aborted) return;
      try {
        const res = await fileManagerApi.fmBatchRenamePreview(
          {
            medium,
            drive_id: driveId,
            items: items.map((it) => ({
              id: it.id,
              name: it.name,
              is_dir: it.is_dir,
              parent_id: it.parent_id,
            })),
            rule,
          },
          { signal: controller.signal }
        );
        if (!controller.signal.aborted) {
          dispatch({ type: 'PREVIEW_SUCCESS', rows: res });
        }
      } catch (e: unknown) {
        if (!controller.signal.aborted && !isAbortError(e)) {
          dispatch({ type: 'PREVIEW_ERROR', error: getErrorMessage(e, '预览失败') });
        }
      }
    }, 180);
    return () => {
      clearTimeout(timer);
      controller.abort();
    };
  }, [medium, driveId, items, rule]);

  const conflictCount = rows.filter((r) => Boolean(r.conflict)).length;
  const changedCount = rows.filter((r) => r.changed).length;
  const isDirty = useMemo(() => isBatchRenameRuleDirty(ruleState), [ruleState]);

  const handleExecute = async () => {
    if (executing || loading || Boolean(previewErr) || conflictCount > 0 || changedCount === 0) {
      return;
    }
    dispatch({ type: 'EXECUTE_START' });
    try {
      const res = await fileManagerApi.fmBatchRenameExecute({
        medium,
        drive_id: driveId,
        items: rows,
      });
      if (res.failed > 0) {
        const detail = res.errors[0] ? `（${res.errors[0]}）` : '';
        notify('error', `重命名完成：成功 ${res.succeeded}，失败 ${res.failed}${detail}`);
      } else {
        notify('success', `已批量重命名 ${res.succeeded} 个项目`);
      }
      if (mountedRef.current) {
        onDone();
        onClose();
      }
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '批量重命名失败'));
    } finally {
      if (mountedRef.current) {
        dispatch({ type: 'EXECUTE_END' });
      }
    }
  };

  return {
    ruleState,
    rows,
    loading,
    previewErr,
    executing,
    isDirty,
    conflictCount,
    changedCount,
    setRuleField,
    handleExecute,
  };
}
