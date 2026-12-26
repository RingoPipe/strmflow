import { useCallback, useMemo, useRef, useState, type KeyboardEvent } from 'react';
import { ArrowRightLeft, CheckCircle2, Layers } from 'lucide-react';
import type { SeasonCatalogDetail } from '../../../types/mediaCatalog';
import { cn } from '../cn';
import {
  buildCellTooltip,
  formatCellStateLabel,
  type MatrixLayoutMetrics,
} from './episodeMatrixUtils';

export interface EpisodeMatrixGridProps {
  season: SeasonCatalogDetail;
  groupingMode?: string;
  layout: MatrixLayoutMetrics;
  selectedVersionKey?: string;
  showQuickMigrate: boolean;
  onSelectVersionForMigrate?: (versionKey: string) => void;
}

export function EpisodeMatrixGrid({
  season,
  groupingMode,
  layout,
  selectedVersionKey,
  showQuickMigrate,
  onSelectVersionForMigrate,
}: EpisodeMatrixGridProps) {
  const { epCount, truncatedCount, epNumbers, cellMinPx, denseGrid, stickyAction, rowGridCols } =
    layout;
  const isLocalOnly = groupingMode === 'local';
  const [activeCoord, setActiveCoord] = useState<{ row: number; col: number }>({ row: 0, col: 0 });
  const [focusedDetail, setFocusedDetail] = useState<string | null>(null);
  const cellRefs = useRef<Map<string, HTMLDivElement>>(new Map());

  const safeVersions = useMemo(
    () => (Array.isArray(season.versions) ? season.versions : []),
    [season.versions]
  );
  const rowCount = safeVersions.length;
  const safeRow = rowCount > 0 ? Math.min(activeCoord.row, rowCount - 1) : 0;
  const activeRowCells = Array.isArray(safeVersions[safeRow]?.cells)
    ? safeVersions[safeRow].cells.slice(0, epCount)
    : [];
  const activeRowCellCount = activeRowCells.length;
  const safeCol = activeRowCellCount > 0 ? Math.min(activeCoord.col, activeRowCellCount - 1) : 0;

  const focusCell = useCallback((rowIdx: number, colIdx: number) => {
    setActiveCoord({ row: rowIdx, col: colIdx });
    cellRefs.current.get(`${rowIdx}:${colIdx}`)?.focus();
  }, []);

  const handleCellKeyDown = useCallback(
    (e: KeyboardEvent<HTMLDivElement>, rowIdx: number, colIdx: number) => {
      const getRowCellCount = (r: number) => {
        const cells = safeVersions[r]?.cells;
        return Array.isArray(cells) ? Math.min(cells.length, epCount) : 0;
      };
      const currentRowCells = getRowCellCount(rowIdx);
      if (currentRowCells === 0) return;

      let nextRow = rowIdx;
      let nextCol = colIdx;

      switch (e.key) {
        case 'ArrowRight':
          nextCol = Math.min(currentRowCells - 1, colIdx + 1);
          break;
        case 'ArrowLeft':
          nextCol = Math.max(0, colIdx - 1);
          break;
        case 'ArrowDown':
          nextRow = Math.min(rowCount - 1, rowIdx + 1);
          nextCol = Math.min(Math.max(getRowCellCount(nextRow) - 1, 0), colIdx);
          break;
        case 'ArrowUp':
          nextRow = Math.max(0, rowIdx - 1);
          nextCol = Math.min(Math.max(getRowCellCount(nextRow) - 1, 0), colIdx);
          break;
        case 'Home':
          if (e.ctrlKey) {
            nextRow = 0;
            nextCol = 0;
          } else {
            nextCol = 0;
          }
          break;
        case 'End':
          if (e.ctrlKey) {
            nextRow = Math.max(0, rowCount - 1);
            nextCol = Math.max(getRowCellCount(nextRow) - 1, 0);
          } else {
            nextCol = currentRowCells - 1;
          }
          break;
        case 'PageUp':
          nextRow = 0;
          nextCol = Math.min(Math.max(getRowCellCount(0) - 1, 0), colIdx);
          break;
        case 'PageDown':
          nextRow = Math.max(0, rowCount - 1);
          nextCol = Math.min(Math.max(getRowCellCount(nextRow) - 1, 0), colIdx);
          break;
        default:
          return;
      }

      e.preventDefault();
      if (nextRow !== rowIdx || nextCol !== colIdx) {
        focusCell(nextRow, nextCol);
      }
    },
    [epCount, focusCell, rowCount, safeVersions]
  );

  return (
    <div className="rounded-xl border border-border-default surface-card overflow-hidden">
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border-subtle px-3.5 py-2.5 bg-surface-subtle/60">
        <div className="flex items-center gap-2 text-xs font-medium text-ink-secondary">
          <Layers className="w-3.5 h-3.5 text-ink-muted" aria-hidden="true" />
          <span>多版本发布进度</span>
          <span className="tabular-nums text-ink-muted">
            {isLocalOnly
              ? `${safeVersions.length} 个版本 · 本地已入库 ${season.expected_episodes} 集（未接入官方基准）`
              : `${safeVersions.length} 个版本 · ${season.aired_episodes}/${season.expected_episodes} 集已播`}
          </span>
        </div>
        <div className="flex items-center gap-3 text-[11px] text-ink-muted">
          <span className="inline-flex items-center gap-1.5">
            <span className="h-2 w-4 rounded-full bg-indicator-good" aria-hidden="true" />
            已入库
          </span>
          <span className="inline-flex items-center gap-1.5">
            <span
              className="h-2 w-4 rounded-full border border-indicator-neutral/60 bg-indicator-neutral/25 dark:bg-indicator-neutral/35"
              aria-hidden="true"
            />
            已播缺集
          </span>
          <span className="inline-flex items-center gap-1.5">
            <span
              className="h-2 w-4 rounded-full border border-dashed border-control-border"
              aria-hidden="true"
            />
            未播出
          </span>
        </div>
      </div>

      {truncatedCount > 0 && (
        <div
          role="note"
          className="border-b border-border-subtle bg-surface-warning/50 px-3.5 py-1.5 text-[11px] text-ink-warning"
        >
          当前季集数过多，矩阵仅展示前 {epCount} 集（已省略后续 {truncatedCount}{' '}
          集以保证流畅渲染）。
        </div>
      )}

      <div className="overflow-x-auto">
        <div
          role="grid"
          aria-label={`${season.season_name} 多版本分集进度矩阵`}
          className={cn('min-w-full px-3.5 py-3 space-y-2', stickyAction && 'w-max')}
        >
          <div
            role="row"
            className={cn(
              'grid items-center gap-2.5 text-[11px] text-ink-muted font-medium',
              rowGridCols
            )}
          >
            <span role="columnheader">制作组 / 规格</span>
            <div
              className={cn(
                'grid text-center tabular-nums',
                denseGrid ? 'gap-0.5 text-[10px]' : 'gap-1'
              )}
              style={{
                gridTemplateColumns: `repeat(${Math.max(epNumbers.length, 1)}, minmax(${cellMinPx}px, 1fr))`,
              }}
            >
              {epNumbers.map((ep) => (
                <span key={ep} role="columnheader" className="select-none">
                  {ep}
                </span>
              ))}
            </div>
            <span role="columnheader" className="text-right whitespace-nowrap">
              已入库
            </span>
            {showQuickMigrate && (
              <span
                role="columnheader"
                className={cn(
                  'text-right whitespace-nowrap',
                  stickyAction && 'sticky right-0 bg-surface-card pl-1.5'
                )}
              >
                单版迁移
              </span>
            )}
          </div>

          {safeVersions.map((row, rowIdx) => {
            const isSelected = selectedVersionKey === row.version_key;
            const visibleCells = Array.isArray(row.cells) ? row.cells.slice(0, epCount) : [];
            return (
              <div
                key={row.version_key}
                role="row"
                aria-selected={isSelected || undefined}
                className={cn(
                  'grid items-center gap-2.5 rounded-lg px-1.5 py-1.5 transition-colors',
                  rowGridCols,
                  isSelected
                    ? 'bg-surface-success/75 ring-1 ring-border-success'
                    : 'hover:bg-surface-subtle/70'
                )}
              >
                <div role="rowheader" className="min-w-0">
                  <div className="flex items-center gap-1 min-w-0">
                    <span
                      className="truncate text-xs font-semibold text-ink-primary"
                      title={row.version_key}
                    >
                      {row.release_group}
                    </span>
                    {!isLocalOnly && row.complete && (
                      <CheckCircle2
                        role="img"
                        className="w-3.5 h-3.5 shrink-0 text-ink-success"
                        aria-label="已齐集"
                      />
                    )}
                  </div>
                  <div className="mt-0.5 flex flex-wrap items-center gap-1 text-[10px] text-ink-muted">
                    {row.quality && (
                      <span className="rounded px-1 py-0.2 bg-surface-badge border border-border-badge text-ink-badge">
                        {row.quality}
                      </span>
                    )}
                    {row.language && (
                      <span className="rounded px-1 py-0.2 bg-surface-badge border border-border-badge text-ink-badge truncate max-w-[96px]">
                        {row.language}
                      </span>
                    )}
                  </div>
                </div>

                <div
                  className={cn('grid items-center', denseGrid ? 'gap-0.5' : 'gap-1')}
                  style={{
                    gridTemplateColumns: `repeat(${Math.max(epNumbers.length, 1)}, minmax(${cellMinPx}px, 1fr))`,
                  }}
                >
                  {visibleCells.map((cell, colIdx) => {
                    const isActiveCell = rowIdx === safeRow && colIdx === safeCol;
                    const tooltip = buildCellTooltip(cell);
                    return (
                      <div
                        key={cell.episode}
                        ref={(el) => {
                          const key = `${rowIdx}:${colIdx}`;
                          if (el) {
                            cellRefs.current.set(key, el);
                          } else {
                            cellRefs.current.delete(key);
                          }
                        }}
                        role="gridcell"
                        tabIndex={isActiveCell ? 0 : -1}
                        title={tooltip}
                        aria-label={`第 ${cell.episode} 集: ${cell.state}`}
                        onFocus={() => {
                          setActiveCoord({ row: rowIdx, col: colIdx });
                          setFocusedDetail(
                            `${row.release_group} · 第 ${cell.episode} 集（${formatCellStateLabel(cell.state)}）${cell.ep_title ? ` · ${cell.ep_title}` : ''}${cell.file_name ? ` · ${cell.file_name}` : ''}`
                          );
                        }}
                        onBlur={() => setFocusedDetail(null)}
                        onKeyDown={(e) => handleCellKeyDown(e, rowIdx, colIdx)}
                        className={cn(
                          'h-2.5 rounded-full transition-opacity duration-150 hover:opacity-80 focus:outline-none focus-visible:ring-2 focus-visible:ring-ink-primary focus-visible:ring-offset-1',
                          cell.state === 'present' && 'bg-indicator-good',
                          cell.state === 'aired_missing' &&
                            'border border-indicator-neutral/60 bg-indicator-neutral/25 dark:bg-indicator-neutral/35',
                          cell.state === 'unaired' &&
                            'border border-dashed border-control-border bg-transparent'
                        )}
                      />
                    );
                  })}
                </div>

                <div
                  role="gridcell"
                  className="text-right tabular-nums text-xs font-semibold whitespace-nowrap"
                >
                  <span
                    className={cn(
                      !isLocalOnly && row.complete ? 'text-ink-success' : 'text-ink-primary'
                    )}
                  >
                    {row.present_count}
                  </span>
                  <span className="text-ink-muted">/{row.expected_count}</span>
                </div>

                {showQuickMigrate && (
                  <div
                    role="gridcell"
                    className={cn(
                      'text-right',
                      stickyAction &&
                        'sticky right-0 pl-1.5 bg-surface-card group-hover:bg-surface-subtle'
                    )}
                  >
                    <button
                      type="button"
                      aria-pressed={isSelected}
                      onClick={() => onSelectVersionForMigrate?.(row.version_key)}
                      className={cn(
                        'inline-flex items-center gap-1 rounded-md border px-2 py-1 text-[11px] font-medium whitespace-nowrap shrink-0 transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ink-primary',
                        isSelected
                          ? 'sf-btn-primary border-transparent'
                          : 'border-border-default bg-surface-card text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary'
                      )}
                    >
                      <ArrowRightLeft className="w-2.5 h-2.5 shrink-0" aria-hidden="true" />
                      仅迁此版
                    </button>
                  </div>
                )}
              </div>
            );
          })}
        </div>
      </div>

      {focusedDetail && (
        <div
          aria-live="polite"
          className="border-t border-border-subtle bg-surface-subtle/40 px-3.5 py-1.5 text-[11px] text-ink-secondary truncate"
        >
          {focusedDetail}
        </div>
      )}
    </div>
  );
}
