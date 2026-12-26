import type { FmLocalOrganizeResp } from '../../../../types/filemanager';
import { ScrollableRegion } from '../../../ui/ScrollableRegion';
import { SkeletonKpiCard, SkeletonListRows } from '../../../ui/Status';

export function LocalOrganizeReportSection({
  loading,
  report,
}: {
  loading: boolean;
  report: FmLocalOrganizeResp | null;
}) {
  if (loading) {
    return (
      <>
        <div className="grid grid-cols-1 sm:grid-cols-3 gap-2.5 sm:gap-3">
          <SkeletonKpiCard label="正在扫描空目录..." />
          <SkeletonKpiCard label="正在扫描孤儿元数据..." />
          <SkeletonKpiCard label="正在扫描 0 字节文件..." />
        </div>
        <div className="rounded-lg border border-border-default">
          <SkeletonListRows rows={4} label="正在预演目录整理..." />
        </div>
      </>
    );
  }

  if (!report) {
    return null;
  }

  return (
    <>
      <div className="grid grid-cols-1 sm:grid-cols-3 gap-2.5 sm:gap-3 text-center">
        <div className="rounded-lg border border-border-default py-2.5">
          <div className="text-[11px] text-ink-muted">空目录</div>
          <div className="text-lg font-bold text-ink-primary">{report.empty_dirs}</div>
        </div>
        <div className="rounded-lg border border-border-default py-2.5">
          <div className="text-[11px] text-ink-muted">孤儿元数据</div>
          <div className="text-lg font-bold text-ink-warning">{report.orphan_metas}</div>
        </div>
        <div className="rounded-lg border border-border-default py-2.5">
          <div className="text-[11px] text-ink-muted">0 字节文件</div>
          <div className="text-lg font-bold text-ink-danger">{report.zero_files}</div>
        </div>
      </div>

      {!report.dry_run && (
        <div
          role="status"
          aria-live="polite"
          className="rounded-md border border-border-success bg-surface-success/70 px-3 py-2 text-xs text-ink-success"
        >
          已实际清理 {report.deleted_total} 个项目。
        </div>
      )}

      <ScrollableRegion
        label="目录整理预演结果列表"
        className="rounded-lg border border-border-default max-h-64 overflow-y-auto divide-y divide-border-subtle"
      >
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
              <span className="truncate font-mono text-ink-secondary" title={it.path}>
                {it.path}
              </span>
              <span
                className={`rounded px-1.5 py-0.5 text-[11px] shrink-0 ${
                  it.kind === 'empty_dir'
                    ? 'bg-surface-subtle text-ink-secondary'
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
      </ScrollableRegion>
    </>
  );
}
