import { formatDuration } from '../../utils/format';
import { AlertBanner } from '../ui/AlertBanner';
import { Modal } from '../ui/Modal';
import { ScrollableRegion } from '../ui/ScrollableRegion';
import { ExecutionModeBadge } from './ExecutionModeBadge';
import type { ExecutionDetailItem } from './logsCenterTypes';

export function ExecutionDetailModal({
  open = true,
  detail,
  onClose,
}: {
  open?: boolean;
  detail: ExecutionDetailItem;
  onClose: () => void;
}) {
  const safeCount = (value: number | undefined) =>
    typeof value === 'number' && Number.isFinite(value) && value > 0 ? value : 0;
  const oversizedItems = detail.st.oversized_meta_items || [];
  const oversizedCount = safeCount(detail.st.meta_oversize_skipped ?? oversizedItems.length);
  const sampleActions = detail.st.sample_actions || [];
  const strmCreated = safeCount(detail.st.strm_created);
  const strmUpdated = safeCount(detail.st.strm_updated);
  const strmDeleted = safeCount(detail.st.strm_deleted);
  const metaDownloaded = safeCount(detail.st.meta_downloaded);
  const metaUploaded = safeCount(detail.st.meta_uploaded);
  const metaDeletedOrGc = safeCount(detail.st.meta_deleted_or_gc);
  const totalTrackedOps =
    strmCreated +
    strmUpdated +
    strmDeleted +
    metaDownloaded +
    metaUploaded +
    metaDeletedOrGc +
    oversizedCount +
    safeCount(detail.st.duplicate_conflicts_skipped) +
    safeCount(detail.st.wash_upgrades_refreshed);
  const sampleHeaderCount =
    sampleActions.length > 0 && totalTrackedOps > sampleActions.length
      ? `${sampleActions.length} / ${totalTrackedOps}`
      : String(sampleActions.length);
  const formatMetaSize = (bytes: number) => {
    const safeBytes = Number.isFinite(bytes) && bytes > 0 ? bytes : 0;
    const mb = safeBytes / (1024 * 1024);
    return mb >= 1024 ? `${(mb / 1024).toFixed(2)} GB` : `${mb.toFixed(1)} MB`;
  };
  const parsedTimestamp = new Date(detail.ts);
  const formattedTimestamp = Number.isNaN(parsedTimestamp.getTime())
    ? detail.ts
    : parsedTimestamp.toLocaleString();
  return (
    <Modal
      open={open}
      title={`执行明细 · ${detail.st.task_name}`}
      widthCls="max-w-3xl"
      onClose={onClose}
    >
      <div className="space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-ink-muted">
          <div className="flex items-center gap-2">
            <ExecutionModeBadge mode={detail.st.mode} dryRun={detail.st.dry_run} />
            <span className="font-mono tabular-nums">{formattedTimestamp}</span>
          </div>
          <span className="font-mono tabular-nums">
            耗时 {formatDuration(detail.st.duration_ms)}
          </span>
        </div>

        <div className="grid grid-cols-2 sm:grid-cols-4 gap-2.5 text-center font-mono tabular-nums">
          <div className="rounded-lg border border-border-default p-2.5">
            <div className="text-[11px] text-ink-muted">新增 STRM</div>
            <div className="mt-1 text-base font-bold text-ink-success">+{strmCreated}</div>
          </div>
          <div className="rounded-lg border border-border-default p-2.5">
            <div className="text-[11px] text-ink-muted">改写 STRM</div>
            <div className="mt-1 text-base font-bold text-ink-info">~{strmUpdated}</div>
          </div>
          <div className="rounded-lg border border-border-default p-2.5">
            <div className="text-[11px] text-ink-muted">删除 STRM</div>
            <div className="mt-1 text-base font-bold text-ink-danger">-{strmDeleted}</div>
          </div>
          <div className="rounded-lg border border-border-default p-2.5">
            <div className="text-[11px] text-ink-muted">元数据 下/传/GC</div>
            <div className="mt-1 text-base font-bold text-ink-primary">
              {metaDownloaded} / {metaUploaded} / {metaDeletedOrGc}
            </div>
          </div>
        </div>

        {detail.st.errors?.length > 0 && <AlertBanner variant="danger" items={detail.st.errors} />}

        {oversizedCount > 0 && (
          <div className="rounded-lg border border-border-warning bg-surface-warning/50 overflow-hidden">
            <div className="flex items-center justify-between gap-2 px-3 py-2 border-b border-border-warning text-xs font-medium text-ink-warning">
              <span className="tabular-nums">已跳过 {oversizedCount} 个超大元数据</span>
              <span className="font-mono tabular-nums text-[11px]">
                {oversizedItems.length} 项明细
              </span>
            </div>
            {oversizedItems.length > 0 && (
              <ScrollableRegion
                label="已跳过超大元数据明细"
                className="max-h-44 overflow-y-auto divide-y divide-border-subtle bg-surface-card"
              >
                {oversizedItems.map((item, i) => (
                  <div
                    key={`${item.rel_path}-${i}`}
                    className="flex items-center justify-between gap-2 px-3 py-1.5 text-[11px] font-mono"
                  >
                    <span className="truncate text-ink-primary" title={item.rel_path}>
                      {item.rel_path}
                    </span>
                    <span className="shrink-0 text-ink-warning tabular-nums">
                      {formatMetaSize(item.file_size)} &gt; {item.limit_mb} MB
                    </span>
                  </div>
                ))}
              </ScrollableRegion>
            )}
          </div>
        )}

        <div className="rounded-lg border border-border-default overflow-hidden">
          <div className="flex items-center justify-between gap-2 border-b border-border-subtle bg-surface-subtle/60 px-3.5 py-1.5 text-[11px] font-medium text-ink-muted">
            <span>变更样本</span>
            <span className="font-mono tabular-nums">{sampleHeaderCount}</span>
          </div>
          <ScrollableRegion
            label="文件变更样本"
            className="max-h-80 overflow-y-auto bg-surface-terminal p-3.5 font-mono text-xs space-y-1.5"
          >
            {sampleActions.length ? (
              sampleActions.map((line, idx) => (
                <div
                  key={idx}
                  className={`break-all ${
                    line.startsWith('[+STRM]')
                      ? 'text-emerald-700 dark:text-emerald-400'
                      : line.startsWith('[~STRM]')
                        ? 'text-ink-info'
                        : line.startsWith('[-')
                          ? 'text-rose-700 dark:text-rose-400'
                          : line.startsWith('[同名保护]') || line.startsWith('[跳过超大元数据]')
                            ? 'text-amber-700 dark:text-amber-300'
                            : 'text-slate-700 dark:text-slate-200'
                  }`}
                >
                  {line}
                </div>
              ))
            ) : (
              <div className="py-6 text-center text-ink-muted">该批次无文件变更样本</div>
            )}
          </ScrollableRegion>
        </div>
      </div>
    </Modal>
  );
}
