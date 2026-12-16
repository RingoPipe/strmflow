import { Clock, Filter } from 'lucide-react';
import type { SyncExecutionStats } from '../../types';
import { useIsMobile } from '../../hooks/useMediaQuery';
import { formatCompactTime, formatDuration } from '../../utils/format';
import {
  Checkbox,
  FilterSelect,
  MetaTag,
  ScrollableTable,
  SkeletonTableRows,
  TabPanel,
  Toolbar,
  btnGhostCls,
  selectInlineCls,
  stickyActionTdCls,
  stickyActionThCls,
  tableTdCls,
  tableThCls,
} from '../UiPrimitives';
import { stickyActionScrollCls } from '../ui/styles';
import { ExecutionModeBadge } from './ExecutionModeBadge';
import {
  EXECUTION_MODE_FILTER_OPTIONS,
  cleanActionPreview,
  getExecutionModeLabel,
  hasEffectiveChanges,
} from './logsCenterHelpers';
import type { ExecutionDetailItem } from './logsCenterTypes';

interface ExecutionBatchesTabProps {
  panelId: string;
  labelledBy: string;
  loading?: boolean;
  historyCount: number;
  filteredHistory: [string, SyncExecutionStats][];
  taskNames: string[];
  availableModes?: string[];
  taskFilter: string;
  modeFilter: string;
  onlyEffective: boolean;
  onTaskFilterChange: (value: string) => void;
  onModeFilterChange: (value: string) => void;
  onOnlyEffectiveChange: (checked: boolean) => void;
  onSelectDetail: (detail: ExecutionDetailItem) => void;
}

export function ExecutionBatchesTab({
  panelId,
  labelledBy,
  loading = false,
  historyCount,
  filteredHistory,
  taskNames,
  availableModes,
  taskFilter,
  modeFilter,
  onlyEffective,
  onTaskFilterChange,
  onModeFilterChange,
  onOnlyEffectiveChange,
  onSelectDetail,
}: ExecutionBatchesTabProps) {
  const isMobile = useIsMobile();
  return (
    <TabPanel id={panelId} labelledBy={labelledBy} className="space-y-4">
      <Toolbar
        left={
          <div className="flex flex-col sm:flex-row sm:flex-wrap sm:items-center gap-2.5 w-full sm:w-auto">
            <div className="flex flex-col sm:flex-row sm:items-center gap-2 w-full sm:w-auto">
              <Filter className="hidden sm:inline-block h-3.5 w-3.5 text-ink-muted shrink-0" />
              <FilterSelect
                label="按任务筛选"
                value={taskFilter}
                onChange={(e) => onTaskFilterChange(e.target.value)}
                className={`${selectInlineCls} w-full sm:w-auto sm:max-w-[240px]`}
              >
                <option value="ALL">全部任务</option>
                {taskNames.map((n) => (
                  <option key={n} value={n}>
                    {n}
                  </option>
                ))}
              </FilterSelect>
              <FilterSelect
                label="按触发模式筛选"
                value={modeFilter}
                onChange={(e) => onModeFilterChange(e.target.value)}
                className={`${selectInlineCls} w-full sm:w-40`}
              >
                <option value="ALL">全部触发模式</option>
                {EXECUTION_MODE_FILTER_OPTIONS.map((opt) => (
                  <option key={opt.value} value={opt.value}>
                    {opt.label}
                  </option>
                ))}
                {Array.from(
                  new Set(
                    (availableModes ?? filteredHistory.map(([, s]) => s.mode)).filter(
                      (m) =>
                        Boolean(m) && !EXECUTION_MODE_FILTER_OPTIONS.some((opt) => opt.value === m)
                    )
                  )
                ).map((extraMode) => (
                  <option key={extraMode} value={extraMode}>
                    {getExecutionModeLabel(extraMode)}
                  </option>
                ))}
              </FilterSelect>
            </div>
            <Checkbox
              checked={onlyEffective}
              onChange={(e) => onOnlyEffectiveChange(e.target.checked)}
              label="隐藏无变更空跑（+0 / -0）"
              wrapperClassName="gap-2 rounded-lg border border-border-default bg-surface-card px-3 lg:h-9 text-xs text-ink-secondary self-start sm:self-auto"
            />
          </div>
        }
      />

      <div className="rounded-[14px] border border-border-default surface-card overflow-hidden">
        {isMobile ? (
          loading ? (
            <div className="py-10 text-center text-xs text-ink-muted">加载执行记录...</div>
          ) : filteredHistory.length === 0 ? (
            <div className="py-12 px-4 text-center text-sm text-ink-muted">
              {onlyEffective && historyCount > 0
                ? '当前筛选条件下暂无有效变更（取消勾选“隐藏无变更空跑”可查看全部批次）'
                : '暂无执行记录'}
            </div>
          ) : (
            <div className="divide-y divide-border-subtle">
              {filteredHistory.map(([ts, st], i) => {
                const t = formatCompactTime(ts);
                const hasAny = hasEffectiveChanges(st);
                const previewLine = st.sample_actions?.[0]
                  ? cleanActionPreview(st.sample_actions[0])
                  : '';
                const extraCount = Math.max(
                  0,
                  st.strm_created + st.strm_updated + st.strm_deleted - 1
                );
                return (
                  <div
                    key={i}
                    className="p-3.5 space-y-2 hover:bg-surface-subtle/55 transition-colors"
                  >
                    <div className="flex items-start justify-between gap-2">
                      <div className="min-w-0">
                        <div className="font-semibold text-sm text-ink-primary break-words">
                          {st.task_name}
                        </div>
                        <div className="mt-1 flex flex-wrap items-center gap-1.5">
                          <ExecutionModeBadge mode={st.mode} dryRun={st.dry_run} />
                          <span className="font-mono text-[11px] text-ink-muted tabular-nums">
                            {t.main} · {t.rel}
                          </span>
                        </div>
                      </div>
                      <button
                        type="button"
                        aria-label={`查看 ${st.task_name} (${t.main}) 执行明细`}
                        onClick={() => onSelectDetail({ ts, st })}
                        className={btnGhostCls}
                      >
                        明细
                      </button>
                    </div>
                    <div className="flex flex-wrap items-center gap-1.5 font-mono text-xs tabular-nums">
                      {st.strm_created > 0 && (
                        <span className="font-semibold text-ink-success">
                          +{st.strm_created.toLocaleString()} 新增
                        </span>
                      )}
                      {st.strm_updated > 0 && (
                        <span className="font-medium text-ink-secondary">
                          ~{st.strm_updated.toLocaleString()} 改写
                        </span>
                      )}
                      {st.strm_deleted > 0 && (
                        <span className="font-semibold text-ink-danger">
                          -{st.strm_deleted.toLocaleString()} 删除
                        </span>
                      )}
                      {(st.meta_oversize_skipped ?? 0) > 0 && (
                        <MetaTag className="border-border-warning bg-surface-warning text-ink-warning">
                          超大跳过 {st.meta_oversize_skipped}
                        </MetaTag>
                      )}
                      {(st.errors?.length ?? 0) > 0 && (
                        <MetaTag className="border-border-danger bg-surface-danger text-ink-danger">
                          异常 {st.errors.length}
                        </MetaTag>
                      )}
                      {!hasAny && <span className="text-ink-muted">无变更</span>}
                      <span className="ml-auto inline-flex items-center gap-1 text-[11px] text-ink-muted">
                        <Clock className="h-3 w-3 opacity-60" aria-hidden="true" />
                        {formatDuration(st.duration_ms)}
                      </span>
                    </div>
                    {previewLine && (
                      <div className="flex items-center gap-1.5 min-w-0 text-xs font-mono text-ink-secondary">
                        <span className="truncate">{previewLine}</span>
                        {extraCount > 0 && <MetaTag>等 {extraCount + 1} 项</MetaTag>}
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
          )
        ) : (
          <ScrollableTable label="执行批次记录列表" className={stickyActionScrollCls}>
            <thead>
              <tr>
                <th scope="col" className={tableThCls}>
                  执行时间
                </th>
                <th scope="col" className={tableThCls}>
                  任务与触发方式
                </th>
                <th scope="col" className={tableThCls}>
                  变更统计
                </th>
                <th scope="col" className={tableThCls}>
                  变更内容预览
                </th>
                <th scope="col" className={tableThCls}>
                  耗时
                </th>
                <th scope="col" className={stickyActionThCls}>
                  操作
                </th>
              </tr>
            </thead>
            <tbody className="sf-tbody">
              {loading ? (
                <SkeletonTableRows cols={6} rows={5} label="加载执行记录..." />
              ) : filteredHistory.length === 0 ? (
                <tr>
                  <td colSpan={6} className="py-12 text-center text-sm text-ink-muted">
                    {onlyEffective && historyCount > 0
                      ? '当前筛选条件下暂无有效变更（取消勾选“隐藏无变更空跑”可查看全部批次）'
                      : '暂无执行记录'}
                  </td>
                </tr>
              ) : (
                filteredHistory.map(([ts, st], i) => {
                  const t = formatCompactTime(ts);
                  const hasAny = hasEffectiveChanges(st);
                  const previewLine = st.sample_actions?.[0]
                    ? cleanActionPreview(st.sample_actions[0])
                    : '';
                  const extraCount = Math.max(
                    0,
                    st.strm_created + st.strm_updated + st.strm_deleted - 1
                  );
                  return (
                    <tr
                      key={i}
                      onClick={() => onSelectDetail({ ts, st })}
                      className="group/row cursor-pointer hover:bg-surface-subtle/55 transition-colors duration-100"
                    >
                      <td className={`${tableTdCls} border-b-0 whitespace-nowrap`}>
                        <div className="font-mono text-xs text-ink-primary">{t.main}</div>
                        <div className="text-[11px] text-ink-muted mt-0.5">{t.rel}</div>
                      </td>

                      <td className={`${tableTdCls} border-b-0 whitespace-nowrap`}>
                        <button
                          type="button"
                          onClick={(e) => {
                            e.stopPropagation();
                            onSelectDetail({ ts, st });
                          }}
                          className="font-semibold text-left text-ink-primary hover:underline rounded transition-colors"
                        >
                          {st.task_name}
                        </button>
                        <div className="mt-1">
                          <ExecutionModeBadge mode={st.mode} dryRun={st.dry_run} />
                        </div>
                      </td>

                      <td className={`${tableTdCls} border-b-0`}>
                        <div className="flex flex-wrap items-center gap-1.5 font-mono text-xs tabular-nums">
                          {st.strm_created > 0 && (
                            <span className="font-semibold text-ink-success">
                              +{st.strm_created.toLocaleString()} 新增
                            </span>
                          )}
                          {st.strm_updated > 0 && (
                            <span className="font-medium text-ink-secondary">
                              ~{st.strm_updated.toLocaleString()} 改写
                            </span>
                          )}
                          {st.strm_deleted > 0 && (
                            <span className="font-semibold text-ink-danger">
                              -{st.strm_deleted.toLocaleString()} 删除
                            </span>
                          )}
                          {st.folders_fast_deleted > 0 && (
                            <MetaTag>整目录×{st.folders_fast_deleted}</MetaTag>
                          )}
                          {st.meta_downloaded > 0 && (
                            <MetaTag>元数据 +{st.meta_downloaded}</MetaTag>
                          )}
                          {st.meta_deleted_or_gc > 0 && (
                            <MetaTag>GC {st.meta_deleted_or_gc}</MetaTag>
                          )}
                          {st.duplicate_siblings_spared > 0 && (
                            <MetaTag>同名保护×{st.duplicate_siblings_spared}</MetaTag>
                          )}
                          {(st.meta_oversize_skipped ?? 0) > 0 && (
                            <MetaTag className="border-border-warning bg-surface-warning text-ink-warning">
                              超大跳过 {st.meta_oversize_skipped}
                            </MetaTag>
                          )}
                          {(st.errors?.length ?? 0) > 0 && (
                            <MetaTag className="border-border-danger bg-surface-danger text-ink-danger">
                              异常 {st.errors.length}
                            </MetaTag>
                          )}
                          {!hasAny && <span className="text-ink-muted">无变更</span>}
                        </div>
                      </td>

                      <td className={`${tableTdCls} border-b-0 max-w-[340px]`}>
                        {previewLine ? (
                          <div className="flex items-center gap-1.5 min-w-0">
                            <span
                              className="font-mono text-xs text-ink-secondary truncate"
                              title={previewLine}
                            >
                              {previewLine}
                            </span>
                            {extraCount > 0 && <MetaTag>等 {extraCount + 1} 项</MetaTag>}
                          </div>
                        ) : (
                          <span className="text-xs text-ink-muted">-</span>
                        )}
                      </td>

                      <td
                        className={`${tableTdCls} border-b-0 font-mono text-xs text-ink-muted whitespace-nowrap`}
                      >
                        <span className="inline-flex items-center gap-1">
                          <Clock className="h-3 w-3 opacity-60" aria-hidden="true" />
                          {formatDuration(st.duration_ms)}
                        </span>
                      </td>

                      <td className={`${stickyActionTdCls} border-b-0`}>
                        <button
                          type="button"
                          aria-label={`查看 ${st.task_name} (${t.main}) 执行明细`}
                          onClick={(e) => {
                            e.stopPropagation();
                            onSelectDetail({ ts, st });
                          }}
                          className={btnGhostCls}
                        >
                          明细
                        </button>
                      </td>
                    </tr>
                  );
                })
              )}
            </tbody>
          </ScrollableTable>
        )}
      </div>
    </TabPanel>
  );
}
