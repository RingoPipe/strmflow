import { ArrowRightLeft, CheckCircle2, Layers } from 'lucide-react';
import type { SeasonCatalogDetail } from '../../../types/mediaCatalog';
import { cn } from '../cn';
import { buildCellTooltip, type MatrixLayoutMetrics } from './episodeMatrixUtils';

export interface EpisodeMatrixGridProps {
  season: SeasonCatalogDetail;
  layout: MatrixLayoutMetrics;
  selectedVersionKey?: string;
  showQuickMigrate: boolean;
  onSelectVersionForMigrate?: (versionKey: string) => void;
}

export function EpisodeMatrixGrid({
  season,
  layout,
  selectedVersionKey,
  showQuickMigrate,
  onSelectVersionForMigrate,
}: EpisodeMatrixGridProps) {
  const { epNumbers, cellMinPx, denseGrid, stickyAction, rowGridCols } = layout;

  return (
    <div className="rounded-xl border border-border-default surface-card overflow-hidden">
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border-subtle px-3.5 py-2.5 bg-surface-subtle/60">
        <div className="flex items-center gap-2 text-xs font-medium text-ink-secondary">
          <Layers className="w-3.5 h-3.5 text-ink-muted" />
          <span>多版本发布进度</span>
          <span className="tabular-nums text-ink-muted">
            {season.versions.length} 个版本 · {season.aired_episodes}/{season.expected_episodes}{' '}
            集已播
          </span>
        </div>
        <div className="flex items-center gap-3 text-[11px] text-ink-muted">
          <span className="inline-flex items-center gap-1.5">
            <span className="h-2 w-4 rounded-full bg-indicator-good" />
            已入库
          </span>
          <span className="inline-flex items-center gap-1.5">
            <span className="h-2 w-4 rounded-full bg-indicator-neutral/30 dark:bg-indicator-neutral/35" />
            已播缺集
          </span>
          <span className="inline-flex items-center gap-1.5">
            <span className="h-2 w-4 rounded-full border border-dashed border-control-border" />
            未播出
          </span>
        </div>
      </div>

      <div className="overflow-x-auto">
        <div className={cn('min-w-full px-3.5 py-3 space-y-2', stickyAction && 'w-max')}>
          <div
            className={cn(
              'grid items-center gap-2.5 text-[11px] text-ink-muted font-medium',
              rowGridCols
            )}
          >
            <span>制作组 / 规格</span>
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
                <span key={ep} className="select-none">
                  {ep}
                </span>
              ))}
            </div>
            <span className="text-right whitespace-nowrap">已入库</span>
            {showQuickMigrate && (
              <span
                className={cn(
                  'text-right whitespace-nowrap',
                  stickyAction && 'sticky right-0 bg-surface-card pl-1.5'
                )}
              >
                单版迁移
              </span>
            )}
          </div>

          {season.versions.map((row) => {
            const isSelected = selectedVersionKey === row.version_key;
            return (
              <div
                key={row.version_key}
                className={cn(
                  'grid items-center gap-2.5 rounded-lg px-1.5 py-1.5 transition-colors',
                  rowGridCols,
                  isSelected
                    ? 'bg-surface-success/75 ring-1 ring-border-success'
                    : 'hover:bg-surface-subtle/70'
                )}
              >
                <div className="min-w-0">
                  <div className="flex items-center gap-1 min-w-0">
                    <span
                      className="truncate text-xs font-semibold text-ink-primary"
                      title={row.version_key}
                    >
                      {row.release_group}
                    </span>
                    {row.complete && (
                      <CheckCircle2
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
                  {row.cells.map((cell) => (
                    <div
                      key={cell.episode}
                      title={buildCellTooltip(cell)}
                      aria-label={`第 ${cell.episode} 集: ${cell.state}`}
                      className={cn(
                        'h-2.5 rounded-full transition-opacity duration-150 hover:opacity-80',
                        cell.state === 'present' && 'bg-indicator-good',
                        cell.state === 'aired_missing' &&
                          'bg-indicator-neutral/30 dark:bg-indicator-neutral/35',
                        cell.state === 'unaired' &&
                          'border border-dashed border-control-border bg-transparent'
                      )}
                    />
                  ))}
                </div>

                <div className="text-right tabular-nums text-xs font-semibold whitespace-nowrap">
                  <span className={cn(row.complete ? 'text-ink-success' : 'text-ink-primary')}>
                    {row.present_count}
                  </span>
                  <span className="text-ink-muted">/{row.expected_count}</span>
                </div>

                {showQuickMigrate && (
                  <div
                    className={cn(
                      'text-right',
                      stickyAction &&
                        'sticky right-0 pl-1.5 bg-surface-card group-hover:bg-surface-subtle'
                    )}
                  >
                    <button
                      type="button"
                      onClick={() => onSelectVersionForMigrate?.(row.version_key)}
                      className={cn(
                        'inline-flex items-center gap-1 rounded-md border px-2 py-1 text-[11px] font-medium whitespace-nowrap shrink-0 transition-colors',
                        isSelected
                          ? 'sf-btn-primary border-transparent'
                          : 'border-border-default bg-surface-card text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary'
                      )}
                    >
                      <ArrowRightLeft className="w-2.5 h-2.5 shrink-0" />
                      仅迁此版
                    </button>
                  </div>
                )}
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}
