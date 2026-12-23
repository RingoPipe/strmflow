import { CheckCircle2, Layers } from 'lucide-react';
import type { SeasonCatalogDetail, VersionEpisodeCell } from '../../types/mediaCatalog';
import { cn } from './cn';

function formatBytesShort(bytes: number): string {
  if (!bytes || bytes <= 0) return '';
  if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(2)} GB`;
  if (bytes >= 1024 ** 2) return `${(bytes / 1024 ** 2).toFixed(0)} MB`;
  return `${Math.round(bytes / 1024)} KB`;
}

function buildCellTooltip(cell: VersionEpisodeCell): string {
  const parts = [`第 ${cell.episode} 集`];
  if (cell.ep_title) parts.push(cell.ep_title);
  if (cell.air_date) parts.push(`播出: ${cell.air_date}`);
  if (cell.state === 'present') {
    const size = formatBytesShort(cell.file_size);
    parts.push(`已入库${cell.file_name ? ` · ${cell.file_name}` : ''}${size ? ` (${size})` : ''}`);
  } else if (cell.state === 'aired_missing') {
    parts.push('官方已播出 · 本版本未入库');
  } else {
    parts.push('官方尚未播出');
  }
  return parts.join('\n');
}

interface EpisodeProgressMatrixProps {
  season: SeasonCatalogDetail;
}

export function EpisodeProgressMatrix({ season }: EpisodeProgressMatrixProps) {
  const epCount = Math.max(
    season.expected_episodes,
    ...season.versions.map((v) => v.cells.length),
    0
  );
  const epNumbers = Array.from({ length: epCount }, (_, idx) => idx + 1);
  const compact = epCount > 16;

  if (season.versions.length === 0) {
    return (
      <div className="rounded-xl border border-dashed border-border-default bg-surface-subtle/50 px-4 py-8 text-center text-sm text-ink-muted">
        当前季尚未解析到可识别集号的视频文件
      </div>
    );
  }

  return (
    <div className="rounded-xl border border-border-default bg-surface-card overflow-hidden">
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border-subtle px-4 py-2.5 bg-surface-subtle/50">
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
            <span className="h-2 w-4 rounded-full bg-border-strong/75 dark:bg-white/15" />
            已播缺集
          </span>
          <span className="inline-flex items-center gap-1.5">
            <span className="h-2 w-4 rounded-full border border-dashed border-border-strong" />
            未播出
          </span>
        </div>
      </div>

      <div className="overflow-x-auto sf-no-scrollbar">
        <div className={cn('min-w-[520px] px-4 py-3 space-y-2.5', compact && 'min-w-[680px]')}>
          <div className="grid grid-cols-[minmax(140px,190px)_1fr_76px] items-center gap-3 text-[11px] text-ink-muted font-medium">
            <span>制作组 / 规格</span>
            <div
              className="grid gap-1 text-center tabular-nums"
              style={{
                gridTemplateColumns: `repeat(${Math.max(epNumbers.length, 1)}, minmax(${compact ? '18px' : '22px'}, 1fr))`,
              }}
            >
              {epNumbers.map((ep) => (
                <span key={ep} className="select-none">
                  {ep}
                </span>
              ))}
            </div>
            <span className="text-right">已入库</span>
          </div>

          {season.versions.map((row) => (
            <div
              key={row.version_key}
              className="grid grid-cols-[minmax(140px,190px)_1fr_76px] items-center gap-3 rounded-lg px-1.5 py-1.5 transition-colors hover:bg-surface-hover/60"
            >
              <div className="min-w-0">
                <div className="flex items-center gap-1.5 min-w-0">
                  <span
                    className="truncate text-xs font-semibold text-ink-primary"
                    title={row.version_key}
                  >
                    {row.release_group}
                  </span>
                  {row.complete && (
                    <CheckCircle2
                      className="w-3.5 h-3.5 shrink-0 text-emerald-500"
                      aria-label="已齐集"
                    />
                  )}
                </div>
                <div className="mt-0.5 flex flex-wrap items-center gap-1 text-[10px] text-ink-muted">
                  {row.quality && (
                    <span className="rounded px-1 py-0.2 bg-surface-subtle border border-border-subtle">
                      {row.quality}
                    </span>
                  )}
                  {row.language && (
                    <span className="rounded px-1 py-0.2 bg-surface-subtle border border-border-subtle truncate max-w-[110px]">
                      {row.language}
                    </span>
                  )}
                </div>
              </div>

              <div
                className="grid gap-1 items-center"
                style={{
                  gridTemplateColumns: `repeat(${Math.max(epNumbers.length, 1)}, minmax(${compact ? '18px' : '22px'}, 1fr))`,
                }}
              >
                {row.cells.map((cell) => (
                  <div
                    key={cell.episode}
                    title={buildCellTooltip(cell)}
                    aria-label={`第 ${cell.episode} 集: ${cell.state}`}
                    className={cn(
                      'h-2.5 rounded-full transition-transform duration-150 hover:scale-y-125',
                      cell.state === 'present' &&
                        'bg-indicator-good shadow-[0_1px_4px_rgba(16,185,129,0.28)]',
                      cell.state === 'aired_missing' && 'bg-border-strong/70 dark:bg-white/15',
                      cell.state === 'unaired' &&
                        'border border-dashed border-border-strong/70 bg-transparent'
                    )}
                  />
                ))}
              </div>

              <div className="text-right tabular-nums text-xs font-semibold">
                <span className={cn(row.complete ? 'text-ink-success' : 'text-ink-primary')}>
                  {row.present_count}
                </span>
                <span className="text-ink-muted"> / {row.expected_count}</span>
              </div>
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}
