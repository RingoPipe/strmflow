import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { FmCompareStrmResp } from '../../../../types/filemanager';
import type { SyncTask } from '../../../../types/tasks';
import { fileManagerApi } from '../../../../api/filemanager';
import { useFieldErrors } from '../../../../hooks/useFieldErrors';
import { notify } from '../../../../stores/toastStore';
import { getErrorMessage } from '../../../../utils/error';
import { useConfirm } from '../../../ui/confirmContext';

export type CompareStrmTab = 'missing' | 'orphan';

export function useCompareStrmModal({
  driveId,
  folderId,
  tasks,
}: {
  driveId: string;
  folderId: string;
  tasks: SyncTask[];
}) {
  const confirmDialog = useConfirm();
  const formRef = useRef<HTMLFormElement>(null);
  const { errors: fieldErrors, validate, clearError } = useFieldErrors<'localDir'>(formRef);
  const driveTasks = useMemo(() => tasks.filter((t) => t.drive_id === driveId), [tasks, driveId]);
  const [taskId, setTaskId] = useState(driveTasks[0]?.id || '');
  const [localDir, setLocalDir] = useState(driveTasks[0]?.strm_output_dir || '');
  const [result, setResult] = useState<FmCompareStrmResp | null>(null);
  const [submitError, setSubmitError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [fixing, setFixing] = useState(false);
  const [tab, setTab] = useState<CompareStrmTab>('missing');
  const mountedRef = useRef(true);
  const fixingRef = useRef(false);
  const compareSeqRef = useRef(0);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      compareSeqRef.current += 1;
    };
  }, []);

  const runCompare = useCallback(
    async (e?: React.FormEvent) => {
      e?.preventDefault();
      setSubmitError(null);
      if (
        !validate({
          localDir:
            !taskId && !localDir.trim() ? '请选择关联同步任务或填写本地 STRM 目录' : undefined,
        })
      ) {
        return;
      }
      const seq = ++compareSeqRef.current;
      setLoading(true);
      try {
        const res = await fileManagerApi.fmCompareStrm({
          drive_id: driveId,
          folder_id: folderId,
          task_id: taskId,
          local_strm_dir: localDir.trim(),
        });
        if (mountedRef.current && compareSeqRef.current === seq) {
          setResult(res);
        }
      } catch (err: unknown) {
        if (mountedRef.current && compareSeqRef.current === seq) {
          setSubmitError(getErrorMessage(err, '对照失败'));
        }
      } finally {
        if (mountedRef.current && compareSeqRef.current === seq) {
          setLoading(false);
        }
      }
    },
    [driveId, folderId, localDir, taskId, validate]
  );

  const initialCompareRef = useRef({
    shouldRun: Boolean(taskId || localDir.trim()),
    run: runCompare,
  });
  initialCompareRef.current.run = runCompare;

  useEffect(() => {
    if (initialCompareRef.current.shouldRun) {
      void initialCompareRef.current.run();
    }
  }, []);

  const handleTaskChange = (nextId: string) => {
    setTaskId(nextId);
    clearError('localDir');
    setSubmitError(null);
    const found = driveTasks.find((t) => t.id === nextId);
    if (found) setLocalDir(found.strm_output_dir);
  };

  const handleLocalDirChange = (nextDir: string) => {
    clearError('localDir');
    setSubmitError(null);
    setLocalDir(nextDir);
  };

  const handleGenerateMissing = async () => {
    if (!result || result.missing_local.length === 0 || fixingRef.current) return;
    fixingRef.current = true;
    setFixing(true);
    try {
      const res = await fileManagerApi.fmSync({
        drive_id: driveId,
        item_ids: result.missing_local.map((m) => m.node_id),
        task_id: taskId,
        output_dir: localDir.trim() || result.local_strm_dir,
        force_overwrite_strm: false,
        download_missing_meta: false,
        notify_emby: true,
      });
      notify('success', `已补生成 ${res.succeeded} 个缺失 STRM`);
      if (mountedRef.current) {
        await runCompare();
      }
    } catch (e: unknown) {
      if (mountedRef.current) {
        setSubmitError(getErrorMessage(e, '补生成失败'));
      }
    } finally {
      fixingRef.current = false;
      if (mountedRef.current) {
        setFixing(false);
      }
    }
  };

  const handleDeleteOrphans = async () => {
    if (!result || result.orphan_local.length === 0 || fixingRef.current) return;
    if (
      !(await confirmDialog({
        title: '清理孤儿 STRM 文件',
        message: `确定删除本地多余的 ${result.orphan_local.length} 个孤儿 STRM 文件吗？`,
        confirmLabel: '确认删除',
      }))
    ) {
      return;
    }
    if (!mountedRef.current || fixingRef.current) return;
    fixingRef.current = true;
    setFixing(true);
    try {
      const res = await fileManagerApi.fmDelete({
        medium: 'local',
        item_ids: result.orphan_local.map((o) => o.local_path),
      });
      notify('success', `已清理 ${res.succeeded} 个孤儿 STRM`);
      if (mountedRef.current) {
        await runCompare();
      }
    } catch (e: unknown) {
      if (mountedRef.current) {
        setSubmitError(getErrorMessage(e, '清理失败'));
      }
    } finally {
      fixingRef.current = false;
      if (mountedRef.current) {
        setFixing(false);
      }
    }
  };

  return {
    formRef,
    fieldErrors,
    driveTasks,
    taskId,
    localDir,
    result,
    submitError,
    loading,
    fixing,
    tab,
    setTab,
    runCompare,
    handleTaskChange,
    handleLocalDirChange,
    handleGenerateMissing,
    handleDeleteOrphans,
  };
}
