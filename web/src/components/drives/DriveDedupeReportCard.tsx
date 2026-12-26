import type { DriveDedupeReport } from '../../types/drives';
import { AlertBanner } from '../ui/AlertBanner';
import { ScrollableRegion } from '../ui/ScrollableRegion';
import { ScrollableTable } from '../ui/ScrollableTable';
import { toSafeNonNegativeInt } from './driveHelpers';

const DEDUPE_ACTION_TAGS: Record<string, { label: string; cls: string }> = {
  merge_dir: { label: '合并目录', cls: 'bg-surface-info text-ink-info' },
  move_child: { label: '移动子项', cls: 'bg-surface-info text-ink-info' },
  trash_dup_dir: { label: '回收空壳', cls: 'bg-surface-info text-ink-info' },
  trash_identical_file: { label: '去重文件', cls: 'bg-surface-success text-ink-success' },
  trash_older_file: { label: '回收旧份', cls: 'bg-surface-danger text-ink-danger' },
  trash_smaller_file: { label: '回收小份', cls: 'bg-surface-danger text-ink-danger' },
  rename_conflict_file: { label: '改名共存', cls: 'bg-surface-warning text-ink-warning' },
  skip_mismatch: { label: '冲突跳过', cls: 'bg-surface-warning text-ink-warning' },
  trash_zero_file: { label: '清理0B', cls: 'bg-surface-warning text-ink-warning' },
  trash_empty_dir: { label: '清理空目录', cls: 'bg-surface-badge text-ink-badge' },
};

export function DriveDedupeReportCard({ report }: { report: DriveDedupeReport }) {
  const errors = Array.isArray(report.errors) ? report.errors : [];
  const actions = Array.isArray(report.actions) ? report.actions : [];

  return (
    <div className="space-y-2.5 rounded-lg border border-border-default bg-surface-card p-3">
      <div className="flex items-center justify-between text-xs">
        <span className="font-semibold text-slate-900 dark:text-zinc-100">
          {report.dry_run ? '演练预览 (Dry-Run) 报告' : '真实执行结果报告'}
        </span>
        <span className="font-mono tabular-nums text-[11px] text-ink-muted">
          耗时 {toSafeNonNegativeInt(report.duration_ms)}ms · 剩余重名组{' '}
          {toSafeNonNegativeInt(report.remaining_duplicate_groups)}
        </span>
      </div>

      <div className="grid grid-cols-2 sm:grid-cols-4 gap-2 text-xs">
        <div className="rounded bg-surface-subtle/70 px-2.5 py-1.5">
          <div className="text-[11px] text-ink-muted">合并目录 / 移子项</div>
          <div className="font-mono tabular-nums font-semibold text-ink-info">
            {toSafeNonNegativeInt(report.dirs_merged)} /{' '}
            {toSafeNonNegativeInt(report.children_moved)}
          </div>
        </div>
        <div className="rounded bg-surface-subtle/70 px-2.5 py-1.5">
          <div className="text-[11px] text-ink-muted">回收重复目录 / 一致文件</div>
          <div className="font-mono tabular-nums font-semibold text-ink-success">
            {toSafeNonNegativeInt(report.duplicate_dirs_trashed)} /{' '}
            {toSafeNonNegativeInt(report.identical_files_trashed)}
          </div>
        </div>
        <div className="rounded bg-surface-subtle/70 px-2.5 py-1.5">
          <div className="text-[11px] text-ink-muted">差异冲突 (回收/改名/跳过)</div>
          <div className="font-mono tabular-nums font-semibold text-ink-danger">
            {toSafeNonNegativeInt(report.mismatch_files_trashed)} /{' '}
            {toSafeNonNegativeInt(report.mismatch_files_renamed)} /{' '}
            {toSafeNonNegativeInt(report.mismatch_groups_skipped)}
          </div>
        </div>
        <div className="rounded bg-surface-subtle/70 px-2.5 py-1.5">
          <div className="text-[11px] text-ink-muted">回收 0B文件 / 空目录</div>
          <div className="font-mono tabular-nums font-semibold text-ink-warning">
            {toSafeNonNegativeInt(report.zero_byte_files_trashed)} /{' '}
            {toSafeNonNegativeInt(report.empty_dirs_trashed)}
          </div>
        </div>
      </div>

      {errors.length > 0 && (
        <ScrollableRegion label="整合异常信息" className="max-h-28 overflow-y-auto">
          <AlertBanner variant="danger" compact items={errors} />
        </ScrollableRegion>
      )}

      <div className="rounded border border-border-default">
        {actions.length === 0 ? (
          <div className="py-6 text-center text-xs text-ink-muted">
            当前范围和选项下无需执行任何整合操作
          </div>
        ) : (
          <ScrollableTable
            label={report.dry_run ? '演练预览整合操作明细' : '整合执行操作明细'}
            className="max-h-56 overflow-y-auto"
            tableClassName="w-full border-collapse text-xs"
          >
            <thead className="sr-only">
              <tr>
                <th scope="col">操作类型</th>
                <th scope="col">路径</th>
                <th scope="col">详情</th>
              </tr>
            </thead>
            <tbody className="sf-tbody">
              {actions.map((act, idx) => {
                const t = DEDUPE_ACTION_TAGS[act.kind] || {
                  label: act.kind,
                  cls: 'bg-surface-badge text-ink-badge',
                };
                return (
                  <tr key={idx} className="border-b border-border-subtle last:border-b-0">
                    <td className="px-2 py-1.5 whitespace-nowrap">
                      <span className={`rounded px-1.5 py-0.5 text-[10px] font-medium ${t.cls}`}>
                        {t.label}
                      </span>
                    </td>
                    <td className="px-2 py-1.5 font-mono text-[11px] text-slate-700 dark:text-zinc-200 break-all">
                      {act.path}
                    </td>
                    <td className="px-2 py-1.5 text-[11px] text-ink-muted">{act.detail}</td>
                  </tr>
                );
              })}
            </tbody>
          </ScrollableTable>
        )}
      </div>
    </div>
  );
}
