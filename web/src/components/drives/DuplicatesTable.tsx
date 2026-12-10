import { memo, useEffect, useMemo, useState } from 'react';
import { ExternalLink } from 'lucide-react';
import type { DuplicateSiblingGroup } from '../../types';
import { Panel, tableTdCls, tableThCls } from '../UiPrimitives';
import { formatBytes, formatEpoch } from './driveHelpers';

export const DuplicatesTable = memo(function DuplicatesTable({
  groups,
  totalLoaded,
  loading,
}: {
  groups: DuplicateSiblingGroup[];
  totalLoaded: number;
  loading: boolean;
}) {
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(50);

  useEffect(() => {
    setPage(1);
  }, [groups, pageSize]);

  const totalPages = Math.max(1, Math.ceil(groups.length / pageSize));
  const safePage = Math.min(page, totalPages);
  const startIdx = (safePage - 1) * pageSize;
  const pageItems = useMemo(
    () => groups.slice(startIdx, startIdx + pageSize),
    [groups, startIdx, pageSize]
  );

  return (
    <Panel noPad>
      <div className="h-[calc(100vh-335px)] min-h-[340px] overflow-y-auto">
        <table className="w-full border-collapse">
          <thead>
            <tr>
              <th className={tableThCls}>父目录路径</th>
              <th className={tableThCls}>重名文件/目录名</th>
              <th className={`${tableThCls} whitespace-nowrap`}>诊断状态</th>
              <th className={`${tableThCls} w-16`}>份数</th>
              <th className={tableThCls}>各副本详情（大小 / 子项 / 直达链接）</th>
            </tr>
          </thead>
          <tbody>
            {loading ? (
              <tr>
                <td colSpan={5} className="py-12 text-center text-xs text-ink-muted">
                  检测中...
                </td>
              </tr>
            ) : pageItems.length === 0 ? (
              <tr>
                <td colSpan={5} className="py-12 text-center text-xs text-ink-muted">
                  {totalLoaded === 0
                    ? '未发现同目录重名项（如仍有 0B 空文件或空目录，也可点右上角一键整合清理）'
                    : '当前筛选条件下无匹配项'}
                </td>
              </tr>
            ) : (
              pageItems.map((g, i) => {
                const badge =
                  g.conflict_kind === 'dir_duplicate'
                    ? {
                        label: '同名目录',
                        cls: 'bg-blue-50 text-blue-700 dark:bg-blue-950/60 dark:text-blue-300',
                      }
                    : g.conflict_kind === 'file_size_mismatch'
                      ? {
                          label: '大小不同',
                          cls: 'bg-rose-50 text-rose-700 dark:bg-rose-950/60 dark:text-rose-300',
                        }
                      : g.conflict_kind === 'file_has_zero_byte'
                        ? {
                            label: '含0B空文件',
                            cls: 'bg-amber-50 text-amber-700 dark:bg-amber-950/60 dark:text-amber-300',
                          }
                        : {
                            label: '内容一致',
                            cls: 'bg-emerald-50 text-emerald-700 dark:bg-emerald-950/60 dark:text-emerald-300',
                          };
                const nodes =
                  g.nodes && g.nodes.length > 0
                    ? g.nodes
                    : g.node_ids.map((id) => ({
                        id,
                        size: 0,
                        md5_checksum: '',
                        modified_time: 0,
                        mime_type: '',
                        child_count: 0,
                      }));
                return (
                  <tr
                    key={`${g.parent_id}-${g.name}-${startIdx + i}`}
                    className="hover:bg-slate-50 dark:hover:bg-zinc-800/60"
                  >
                    <td className={`${tableTdCls} font-mono text-xs`}>{g.parent_path}</td>
                    <td className={`${tableTdCls} font-medium text-xs`}>{g.name}</td>
                    <td className={`${tableTdCls} whitespace-nowrap`}>
                      <span
                        className={`inline-flex items-center rounded px-1.5 py-0.5 text-[11px] font-medium ${badge.cls}`}
                      >
                        {badge.label}
                      </span>
                    </td>
                    <td
                      className={`${tableTdCls} font-mono text-xs text-ink-warning font-semibold`}
                    >
                      {g.count}
                    </td>
                    <td className={`${tableTdCls} text-xs`}>
                      <div className="flex flex-wrap gap-1.5">
                        {nodes.map((nd) => {
                          const href = g.is_dir
                            ? `https://drive.google.com/drive/folders/${nd.id}`
                            : `https://drive.google.com/file/d/${nd.id}/view`;
                          return (
                            <a
                              key={nd.id}
                              href={href}
                              target="_blank"
                              rel="noreferrer"
                              title={`在 Google Drive 打开 (${nd.id})`}
                              className="inline-flex items-center gap-1 rounded border border-slate-200 dark:border-zinc-700 bg-slate-50 dark:bg-zinc-800/80 px-1.5 py-0.5 text-[11px] text-slate-700 dark:text-zinc-200 hover:border-blue-400 hover:text-blue-600"
                            >
                              <span className="font-semibold">
                                {g.is_dir ? `${nd.child_count} 子项` : formatBytes(nd.size)}
                              </span>
                              <span className="text-ink-muted">
                                {formatEpoch(nd.modified_time)}
                              </span>
                              <span className="font-mono text-ink-muted">{nd.id.slice(0, 8)}…</span>
                              <ExternalLink className="h-2.5 w-2.5 text-ink-muted" />
                            </a>
                          );
                        })}
                      </div>
                    </td>
                  </tr>
                );
              })
            )}
          </tbody>
        </table>
      </div>
      {groups.length > 0 && (
        <div className="flex flex-wrap items-center justify-between gap-2 border-t border-slate-200 dark:border-zinc-800 px-4 py-2 text-xs text-ink-muted">
          <div className="flex items-center gap-2">
            <span>
              显示第{' '}
              <strong className="font-mono text-slate-700 dark:text-zinc-200">
                {startIdx + 1}–{Math.min(startIdx + pageSize, groups.length)}
              </strong>{' '}
              组，共{' '}
              <strong className="font-mono text-slate-700 dark:text-zinc-200">
                {groups.length}
              </strong>{' '}
              组
            </span>
            <select
              aria-label="每页显示组数"
              value={pageSize}
              onChange={(e) => setPageSize(Number(e.target.value) || 50)}
              className="rounded border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-1.5 py-0.5 text-xs text-slate-700 dark:text-zinc-200"
            >
              <option value={50}>50 组/页</option>
              <option value={100}>100 组/页</option>
              <option value={200}>200 组/页</option>
            </select>
          </div>
          <div className="flex items-center gap-1.5">
            <button
              type="button"
              disabled={safePage <= 1}
              onClick={() => setPage((p) => Math.max(1, p - 1))}
              className="rounded border border-slate-200 dark:border-zinc-700 px-2 py-0.5 text-xs hover:bg-slate-100 dark:hover:bg-zinc-800 disabled:opacity-40"
            >
              上一页
            </button>
            <span className="font-mono px-1.5">
              {safePage} / {totalPages}
            </span>
            <button
              type="button"
              disabled={safePage >= totalPages}
              onClick={() => setPage((p) => Math.min(totalPages, p + 1))}
              className="rounded border border-slate-200 dark:border-zinc-700 px-2 py-0.5 text-xs hover:bg-slate-100 dark:hover:bg-zinc-800 disabled:opacity-40"
            >
              下一页
            </button>
          </div>
        </div>
      )}
    </Panel>
  );
});
