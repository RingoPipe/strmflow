import { useCallback, useEffect, useRef, useState } from 'react';
import { fileManagerApi } from '../../../../api/filemanager';
import { useAbortableRequest } from '../../../../hooks/useAbortableRequest';
import { notify } from '../../../../stores/toastStore';
import type { FmLocalOrganizeResp } from '../../../../types/filemanager';
import { getErrorMessage } from '../../../../utils/error';

export interface LocalOrganizeOptions {
  cleanEmptyDirs: boolean;
  cleanOrphanMetas: boolean;
  cleanZeroFiles: boolean;
}

export type LocalOrganizeOptionKey = keyof LocalOrganizeOptions;

export function useLocalOrganizeModal({
  rootPath,
  onDone,
}: {
  rootPath: string;
  onDone: () => void;
}) {
  const [options, setOptions] = useState<LocalOrganizeOptions>({
    cleanEmptyDirs: true,
    cleanOrphanMetas: true,
    cleanZeroFiles: true,
  });
  const [report, setReport] = useState<FmLocalOrganizeResp | null>(null);
  const {
    loading,
    run: runDryScan,
    cancel: cancelDryScan,
  } = useAbortableRequest({ initialLoading: true });
  const [executing, setExecuting] = useState(false);

  const mountedRef = useRef(true);
  const executingRef = useRef(false);
  const onDoneRef = useRef(onDone);
  onDoneRef.current = onDone;

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const { cleanEmptyDirs, cleanOrphanMetas, cleanZeroFiles } = options;

  const updateOption = useCallback((key: LocalOrganizeOptionKey, checked: boolean) => {
    setReport(null);
    setOptions((prev) => ({ ...prev, [key]: checked }));
  }, []);

  const runPreview = useCallback(() => {
    setReport(null);
    return runDryScan(
      (signal) =>
        fileManagerApi.fmLocalOrganize(
          {
            root_path: rootPath,
            dry_run: true,
            clean_empty_dirs: cleanEmptyDirs,
            clean_orphan_metas: cleanOrphanMetas,
            clean_zero_files: cleanZeroFiles,
          },
          { signal }
        ),
      {
        onSuccess: (res) => {
          setReport(res);
        },
        onError: (e) => {
          notify('error', getErrorMessage(e, '目录整理失败'));
        },
      }
    );
  }, [cleanEmptyDirs, cleanOrphanMetas, cleanZeroFiles, rootPath, runDryScan]);

  useEffect(() => {
    void runPreview();
  }, [runPreview]);

  const totalFound =
    (report?.empty_dirs || 0) + (report?.orphan_metas || 0) + (report?.zero_files || 0);
  const canExecute = !executing && !loading && Boolean(report?.dry_run) && totalFound > 0;

  const runExecute = useCallback(async () => {
    if (executingRef.current || loading || !report || !report.dry_run || totalFound === 0) {
      return;
    }
    cancelDryScan();
    executingRef.current = true;
    setExecuting(true);
    try {
      const res = await fileManagerApi.fmLocalOrganize({
        root_path: rootPath,
        dry_run: false,
        clean_empty_dirs: cleanEmptyDirs,
        clean_orphan_metas: cleanOrphanMetas,
        clean_zero_files: cleanZeroFiles,
      });
      if (mountedRef.current) {
        setReport(res);
      }
      notify('success', `本地目录整理完成：已清理 ${res.deleted_total} 项`);
      onDoneRef.current();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '目录整理失败'));
    } finally {
      executingRef.current = false;
      if (mountedRef.current) {
        setExecuting(false);
      }
    }
  }, [
    cancelDryScan,
    cleanEmptyDirs,
    cleanOrphanMetas,
    cleanZeroFiles,
    loading,
    report,
    rootPath,
    totalFound,
  ]);

  return {
    options,
    report,
    loading,
    executing,
    totalFound,
    canExecute,
    updateOption,
    runPreview,
    runExecute,
  };
}
