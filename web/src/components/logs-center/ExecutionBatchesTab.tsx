import { Clock, Filter } from 'lucide-react';
import type { SyncExecutionStats } from '../../types';
import { formatCompactTime, formatDuration } from '../../utils/format';
import {
  Checkbox,
  FilterSelect,
  Panel,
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
  return (
    <TabPanel id={panelId} labelledBy={labelledBy} className="space-y-4">
      <Toolbar
        left={
          <div className="flex flex-wrap items-center gap-2.5">
            <Filter className="h-3.5 w-3.5 text-ink-muted" />
            <FilterSelect
              label="按任务筛选"
              value={taskFilter}
              onChange={(e) => onTaskFilterChange(e.target.value)}
              className={`${selectInlineCls} max-w-[240px]`}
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
              className={`${selectInlineCls} w-40`}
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
            <Checkbox
              checked={onlyEffective}
              onChange={(e) => onOnlyEffectiveChange(e.target.checked)}
              label="隐藏无变更空跑（+0 / -0）"
              wrapperClassName="gap-2 rounded-md border border-slate-200 dark:border-zinc-700 bg-surface-card px-3 lg:h-9 text-xs text-slate-700 dark:text-zinc-300"
            />
          </div>
        }
      />

      <Panel noPad>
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
          <tbody>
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
                    className="group/row cursor-pointer hover:bg-slate-50/90 dark:hover:bg-zinc-800/50 transition-colors"
                  >
                    <td className={`${tableTdCls} whitespace-nowrap`}>
                      <div className="font-mono text-xs text-slate-700 dark:text-zinc-200">
                        {t.main}
                      </div>
                      <div className="text-[11px] text-ink-muted mt-0.5">{t.rel}</div>
                    </td>

                    <td className={`${tableTdCls} whitespace-nowrap`}>
                      <button
                        type="button"
                        onClick={(e) => {
                          e.stopPropagation();
                          onSelectDetail({ ts, st });
                        }}
                        className="font-semibold text-left text-slate-900 dark:text-zinc-100 hover:text-blue-600 dark:hover:text-blue-400 rounded transition-colors"
                      >
                        {st.task_name}
                      </button>
                      <div className="mt-1">
                        <ExecutionModeBadge mode={st.mode} dryRun={st.dry_run} />
                      </div>
                    </td>

                    <td className={tableTdCls}>
                      <div className="flex flex-wrap items-center gap-1.5 font-mono text-xs">
                        {st.strm_created > 0 && (
                          <span className="rounded-md bg-emerald-50 dark:bg-emerald-950/60 px-2 py-0.5 font-semibold text-emerald-700 dark:text-emerald-400">
                            +{st.strm_created.toLocaleString()} 新增
                          </span>
                        )}
                        {st.strm_updated > 0 && (
                          <span className="rounded-md bg-blue-50 dark:bg-blue-950/60 px-2 py-0.5 font-semibold text-blue-700 dark:text-blue-400">
                            ~{st.strm_updated.toLocaleString()} 改写
                          </span>
                        )}
                        {st.strm_deleted > 0 && (
                          <span className="rounded-md bg-rose-50 dark:bg-rose-950/60 px-2 py-0.5 font-semibold text-rose-700 dark:text-rose-400">
                            -{st.strm_deleted.toLocaleString()} 删除
                          </span>
                        )}
                        {st.folders_fast_deleted > 0 && (
                          <span className="rounded-md bg-rose-100 dark:bg-rose-950 px-2 py-0.5 text-rose-700 dark:text-rose-300">
                            整目录×{st.folders_fast_deleted}
                          </span>
                        )}
                        {st.meta_downloaded > 0 && (
                          <span className="rounded-md bg-sky-50 dark:bg-sky-950/60 px-2 py-0.5 text-sky-700 dark:text-sky-400">
                            元数据 +{st.meta_downloaded}
                          </span>
                        )}
                        {st.meta_deleted_or_gc > 0 && (
                          <span className="rounded-md bg-violet-50 dark:bg-violet-950/60 px-2 py-0.5 text-violet-700 dark:text-violet-400">
                            GC {st.meta_deleted_or_gc}
                          </span>
                        )}
                        {st.duplicate_siblings_spared > 0 && (
                          <span className="rounded-md bg-amber-50 dark:bg-amber-950/60 px-2 py-0.5 text-amber-700 dark:text-amber-300">
                            同名保护×{st.duplicate_siblings_spared}
                          </span>
                        )}
                        {(st.errors?.length ?? 0) > 0 && (
                          <span className="rounded-md bg-red-100 dark:bg-red-950 px-2 py-0.5 text-red-700 dark:text-red-300">
                            异常 {st.errors.length}
                          </span>
                        )}
                        {!hasAny && <span className="text-ink-muted">无变更</span>}
                      </div>
                    </td>

                    <td className={`${tableTdCls} max-w-[340px]`}>
                      {previewLine ? (
                        <div className="flex items-center gap-1.5 min-w-0">
                          <span
                            className="font-mono text-xs text-slate-600 dark:text-zinc-300 truncate"
                            title={previewLine}
                          >
                            {previewLine}
                          </span>
                          {extraCount > 0 && (
                            <span className="shrink-0 rounded bg-slate-100 dark:bg-zinc-800 px-1.5 py-0.5 font-mono text-[11px] text-ink-muted">
                              等 {extraCount + 1} 项
                            </span>
                          )}
                        </div>
                      ) : (
                        <span className="text-xs text-ink-muted">-</span>
                      )}
                    </td>

                    <td
                      className={`${tableTdCls} font-mono text-xs text-ink-muted whitespace-nowrap`}
                    >
                      <span className="inline-flex items-center gap-1">
                        <Clock className="h-3 w-3 opacity-60" />
                        {formatDuration(st.duration_ms)}
                      </span>
                    </td>

                    <td className={stickyActionTdCls}>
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
      </Panel>
    </TabPanel>
  );
}
