import { useCallback, useEffect, useRef, useState } from 'react';
import { Loader2, RefreshCw, Trash2 } from 'lucide-react';
import type { FmLocalOrganizeResp } from '../../../types';
import { fileManagerApi } from '../../../api/filemanager';
import { Modal, btnDangerCls, btnSecondaryCls } from '../../UiPrimitives';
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
  const [loading, setLoading] = useState(false);
  const [executing, setExecuting] = useState(false);

  const runScan = useCallback(
    async (dryRun: boolean) => {
      if (dryRun) setLoading(true);
      else setExecuting(true);
      try {
        const res = await fileManagerApi.fmLocalOrganize({
          root_path: rootPath,
          dry_run: dryRun,
          clean_empty_dirs: cleanEmptyDirs,
          clean_orphan_metas: cleanOrphanMetas,
          clean_zero_files: cleanZeroFiles,
        });
        setReport(res);
        if (!dryRun) {
          notify('success', `本地目录整理完成：已清理 ${res.deleted_total} 项`);
          onDone();
        }
      } catch (e: unknown) {
        notify('error', getErrorMessage(e, '目录整理失败'));
      } finally {
        setLoading(false);
        setExecuting(false);
      }
    },
    [cleanEmptyDirs, cleanOrphanMetas, cleanZeroFiles, notify, onDone, rootPath]
  );

  const runScanRef = useRef(runScan);
  runScanRef.current = runScan;

  useEffect(() => {
    void runScanRef.current(true);
  }, []);

  const totalFound =
    (report?.empty_dirs || 0) + (report?.orphan_metas || 0) + (report?.zero_files || 0);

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
              onClick={() => void runScan(true)}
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
              onClick={() => void runScan(false)}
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
              onChange={(e) => setCleanEmptyDirs(e.target.checked)}
              className="rounded border-control-border accent-emerald-600 dark:accent-emerald-400"
            />
            清理空目录
          </label>
          <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
            <input
              type="checkbox"
              checked={cleanOrphanMetas}
              onChange={(e) => setCleanOrphanMetas(e.target.checked)}
              className="rounded border-control-border accent-emerald-600 dark:accent-emerald-400"
            />
            清理孤儿元数据（自动保护剧根 tvshow.nfo / poster.jpg）
          </label>
          <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
            <input
              type="checkbox"
              checked={cleanZeroFiles}
              onChange={(e) => setCleanZeroFiles(e.target.checked)}
              className="rounded border-control-border accent-emerald-600 dark:accent-emerald-400"
            />
            清理 0 字节残缺文件
          </label>
        </div>

        {report && (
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
              <div className="rounded-md border border-emerald-200 dark:border-emerald-900/60 bg-emerald-50/70 dark:bg-emerald-950/30 px-3 py-2 text-xs text-emerald-700 dark:text-emerald-300">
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
                            ? 'bg-amber-50 dark:bg-amber-950/40 text-amber-700 dark:text-amber-300'
                            : 'bg-red-50 dark:bg-red-950/40 text-red-700 dark:text-red-300'
                      }`}
                    >
                      {it.detail}
                    </span>
                  </div>
                ))
              )}
            </div>
          </>
        )}
      </div>
    </Modal>
  );
}
