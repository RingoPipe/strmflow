import { useCallback, useEffect, useRef, useState } from 'react';
import { Loader2, RefreshCw, Trash2 } from 'lucide-react';
import type { FmLocalOrganizeResp } from '../../../types';
import { fileManagerApi } from '../../../api/filemanager';
import { useAbortableRequest } from '../../../hooks/useAbortableRequest';
import {
  Modal,
  SkeletonKpiCard,
  SkeletonListRows,
  btnDangerCls,
  btnSecondaryCls,
} from '../../UiPrimitives';
import { getErrorMessage } from '../../../utils/error';

export function LocalOrganizeModal({
  open = true,
  rootPath,
  onClose,
  onDone,
  notify,
}: {
  open?: boolean;
  rootPath: string;
  onClose: () => void;
  onDone: () => void;
  notify: (type: 'success' | 'error' | 'info', text: string) => void;
}) {
  const [cleanEmptyDirs, setCleanEmptyDirs] = useState(true);
  const [cleanOrphanMetas, setCleanOrphanMetas] = useState(true);
  const [cleanZeroFiles, setCleanZeroFiles] = useState(true);
  const [report, setReport] = useState<FmLocalOrganizeResp | null>(null);
  const {
    loading,
    run: runDryScan,
    cancel: cancelDryScan,
  } = useAbortableRequest({ initialLoading: true });
  const [executing, setExecuting] = useState(false);

  const mountedRef = useRef(true);
  const executingRef = useRef(false);
  const notifyRef = useRef(notify);
  const onDoneRef = useRef(onDone);
  notifyRef.current = notify;
  onDoneRef.current = onDone;

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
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
          notifyRef.current('error', getErrorMessage(e, '目录整理失败'));
        },
      }
    );
  }, [cleanEmptyDirs, cleanOrphanMetas, cleanZeroFiles, rootPath, runDryScan]);

  useEffect(() => {
    void runPreview();
  }, [runPreview]);

  const totalFound =
    (report?.empty_dirs || 0) + (report?.orphan_metas || 0) + (report?.zero_files || 0);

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
      notifyRef.current('success', `本地目录整理完成：已清理 ${res.deleted_total} 项`);
      onDoneRef.current();
    } catch (e: unknown) {
      notifyRef.current('error', getErrorMessage(e, '目录整理失败'));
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

  return (
    <Modal
      open={open}
      title="本地目录整理（先预演 · 再清理）"
      widthCls="max-w-3xl"
      onClose={onClose}
      footer={
        <div className="flex w-full items-center justify-between gap-2">
          <span className="text-xs font-mono text-ink-muted truncate">扫描目录：{rootPath}</span>
          <div className="flex items-center gap-2 shrink-0">
            <button type="button" onClick={onClose} className={btnSecondaryCls}>
              {executing ? '后台运行并关闭' : '关闭'}
            </button>
            <button
              type="button"
              disabled={loading || executing}
              onClick={() => void runPreview()}
              className={btnSecondaryCls}
            >
              {loading ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <RefreshCw className="h-3.5 w-3.5" />
              )}
              重新预演
            </button>
            <button
              type="button"
              disabled={executing || loading || !report || !report.dry_run || totalFound === 0}
              onClick={() => void runExecute()}
              className={`${btnDangerCls} lg:h-9 px-3.5 text-[13px]`}
            >
              {executing ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <Trash2 className="h-3.5 w-3.5" />
              )}
              确认清理 ({totalFound})
            </button>
          </div>
        </div>
      }
    >
      <div className="space-y-4">
        <div className="flex flex-wrap items-center gap-5 rounded-lg border border-slate-200/80 dark:border-zinc-800 bg-surface-subtle/60 px-4 py-3">
          <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
            <input
              type="checkbox"
              checked={cleanEmptyDirs}
              disabled={executing}
              onChange={(e) => {
                setReport(null);
                setCleanEmptyDirs(e.target.checked);
              }}
              className="rounded border-control-border accent-emerald-600 dark:accent-emerald-400"
            />
            清理空目录
          </label>
          <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
            <input
              type="checkbox"
              checked={cleanOrphanMetas}
              disabled={executing}
              onChange={(e) => {
                setReport(null);
                setCleanOrphanMetas(e.target.checked);
              }}
              className="rounded border-control-border accent-emerald-600 dark:accent-emerald-400"
            />
            清理孤儿元数据（自动保护剧根 tvshow.nfo / poster.jpg）
          </label>
          <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
            <input
              type="checkbox"
              checked={cleanZeroFiles}
              disabled={executing}
              onChange={(e) => {
                setReport(null);
                setCleanZeroFiles(e.target.checked);
              }}
              className="rounded border-control-border accent-emerald-600 dark:accent-emerald-400"
            />
            清理 0 字节残缺文件
          </label>
        </div>

        {loading ? (
          <>
            <div className="grid grid-cols-1 sm:grid-cols-3 gap-2.5 sm:gap-3">
              <SkeletonKpiCard label="正在扫描空目录..." />
              <SkeletonKpiCard label="正在扫描孤儿元数据..." />
              <SkeletonKpiCard label="正在扫描 0 字节文件..." />
            </div>
            <div className="rounded-lg border border-slate-200 dark:border-zinc-800">
              <SkeletonListRows rows={4} label="正在预演目录整理..." />
            </div>
          </>
        ) : (
          report && (
            <>
              <div className="grid grid-cols-1 sm:grid-cols-3 gap-2.5 sm:gap-3 text-center">
                <div className="rounded-lg border border-slate-200 dark:border-zinc-800 py-2.5">
                  <div className="text-[11px] text-ink-muted">空目录</div>
                  <div className="text-lg font-bold text-slate-800 dark:text-zinc-100">
                    {report.empty_dirs}
                  </div>
                </div>
                <div className="rounded-lg border border-slate-200 dark:border-zinc-800 py-2.5">
                  <div className="text-[11px] text-ink-muted">孤儿元数据</div>
                  <div className="text-lg font-bold text-ink-warning">{report.orphan_metas}</div>
                </div>
                <div className="rounded-lg border border-slate-200 dark:border-zinc-800 py-2.5">
                  <div className="text-[11px] text-ink-muted">0 字节文件</div>
                  <div className="text-lg font-bold text-ink-danger">{report.zero_files}</div>
                </div>
              </div>

              {!report.dry_run && (
                <div className="rounded-md border border-border-success bg-surface-success/70 px-3 py-2 text-xs text-ink-success">
                  已实际清理 {report.deleted_total} 个项目。
                </div>
              )}

              <div className="rounded-lg border border-slate-200 dark:border-zinc-800 max-h-64 overflow-y-auto divide-y divide-slate-100 dark:divide-zinc-800/80">
                {report.items.length === 0 ? (
                  <div className="py-10 text-center text-xs text-ink-muted">
                    当前目录非常干净，没有需要清理的项
                  </div>
                ) : (
                  report.items.map((it, idx) => (
                    <div
                      key={`${it.path}-${idx}`}
                      className="flex items-center justify-between gap-2 px-3.5 py-2 text-xs"
                    >
                      <span
                        className="truncate font-mono text-slate-700 dark:text-zinc-300"
                        title={it.path}
                      >
                        {it.path}
                      </span>
                      <span
                        className={`rounded px-1.5 py-0.5 text-[11px] shrink-0 ${
                          it.kind === 'empty_dir'
                            ? 'bg-slate-100 dark:bg-zinc-800 text-slate-600 dark:text-zinc-300'
                            : it.kind === 'orphan_meta'
                              ? 'bg-surface-warning text-ink-warning'
                              : 'bg-surface-danger text-ink-danger'
                        }`}
                      >
                        {it.detail}
                      </span>
                    </div>
                  ))
                )}
              </div>
            </>
          )
        )}
      </div>
    </Modal>
  );
}
