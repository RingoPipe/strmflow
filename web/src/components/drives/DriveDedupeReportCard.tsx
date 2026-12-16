import type { DriveDedupeReport } from '../../types';
import { ScrollableRegion, ScrollableTable } from '../UiPrimitives';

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
  return (
    <div className="space-y-2.5 rounded-lg border border-slate-200 dark:border-zinc-800 bg-surface-card p-3">
      <div className="flex items-center justify-between text-xs">
        <span className="font-semibold text-slate-900 dark:text-zinc-100">
          {report.dry_run ? '演练预览 (Dry-Run) 报告' : '真实执行结果报告'}
        </span>
        <span className="font-mono text-[11px] text-ink-muted">
          耗时 {report.duration_ms}ms · 剩余重名组 {report.remaining_duplicate_groups}
        </span>
      </div>

      <div className="grid grid-cols-2 sm:grid-cols-4 gap-2 text-xs">
        <div className="rounded bg-slate-50 dark:bg-zinc-800/70 px-2.5 py-1.5">
          <div className="text-[11px] text-ink-muted">合并目录 / 移子项</div>
          <div className="font-mono font-semibold text-ink-info">
            {report.dirs_merged} / {report.children_moved}
          </div>
        </div>
        <div className="rounded bg-slate-50 dark:bg-zinc-800/70 px-2.5 py-1.5">
          <div className="text-[11px] text-ink-muted">回收重复目录 / 一致文件</div>
          <div className="font-mono font-semibold text-ink-success">
            {report.duplicate_dirs_trashed} / {report.identical_files_trashed}
          </div>
        </div>
        <div className="rounded bg-slate-50 dark:bg-zinc-800/70 px-2.5 py-1.5">
          <div className="text-[11px] text-ink-muted">差异冲突 (回收/改名/跳过)</div>
          <div className="font-mono font-semibold text-ink-danger">
            {report.mismatch_files_trashed} / {report.mismatch_files_renamed} /{' '}
            {report.mismatch_groups_skipped}
          </div>
        </div>
        <div className="rounded bg-slate-50 dark:bg-zinc-800/70 px-2.5 py-1.5">
          <div className="text-[11px] text-ink-muted">回收 0B文件 / 空目录</div>
          <div className="font-mono font-semibold text-ink-warning">
            {report.zero_byte_files_trashed} / {report.empty_dirs_trashed}
          </div>
        </div>
      </div>

      {report.errors.length > 0 && (
        <ScrollableRegion
          label="整合异常信息"
          className="rounded border border-border-danger bg-surface-danger p-2 text-[11px] text-ink-danger space-y-1 max-h-28 overflow-y-auto"
        >
          {report.errors.map((err, idx) => (
            <div key={idx}>• {err}</div>
          ))}
        </ScrollableRegion>
      )}

      <div className="rounded border border-slate-200 dark:border-zinc-800">
        {report.actions.length === 0 ? (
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
            <tbody>
              {report.actions.map((act, idx) => {
                const t = DEDUPE_ACTION_TAGS[act.kind] || {
                  label: act.kind,
                  cls: 'bg-surface-badge text-ink-badge',
                };
                return (
                  <tr
                    key={idx}
                    className="border-b border-slate-100 dark:border-zinc-800 last:border-b-0"
                  >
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
