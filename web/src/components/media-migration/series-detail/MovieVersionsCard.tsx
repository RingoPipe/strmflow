import { ArrowRightLeft, Layers } from 'lucide-react';
import type { MediaMigrationGranularity, VersionProgressRow } from '../../../types/mediaCatalog';
import { cn } from '../cn';

export interface MovieVersionsCardProps {
  versions: VersionProgressRow[];
  granularity: MediaMigrationGranularity;
  selectedVersionKey: string;
  onSelectVersionForMigrate: (versionKey: string) => void;
}

export function MovieVersionsCard({
  versions,
  granularity,
  selectedVersionKey,
  onSelectVersionForMigrate,
}: MovieVersionsCardProps) {
  return (
    <div className="rounded-xl border border-border-default surface-card overflow-hidden">
      <div className="flex items-center justify-between gap-2 border-b border-border-subtle bg-surface-subtle/60 px-3.5 py-2 text-xs font-medium text-ink-secondary">
        <span className="inline-flex items-center gap-1.5">
          <Layers className="w-3.5 h-3.5 text-ink-muted" aria-hidden="true" />
          电影版本文件（{versions.length} 个版本）
        </span>
      </div>
      <ul className="divide-y divide-border-subtle text-xs">
        {versions.map((v) => {
          const isSelected = granularity === 'version' && selectedVersionKey === v.version_key;
          return (
            <li
              key={v.version_key}
              className={cn(
                'flex flex-wrap items-center justify-between gap-2 px-3.5 py-2 transition-colors',
                isSelected ? 'bg-surface-success/75' : 'hover:bg-surface-subtle/60'
              )}
            >
              <div className="min-w-0 space-y-0.5">
                <div className="flex items-center gap-1.5 font-semibold text-ink-primary">
                  <span className="truncate">{v.release_group}</span>
                  {v.quality && (
                    <span className="rounded border border-border-badge bg-surface-badge px-1.5 py-0.2 text-[10px] font-medium text-ink-badge">
                      {v.quality}
                    </span>
                  )}
                  {v.language && (
                    <span className="rounded border border-border-badge bg-surface-badge px-1.5 py-0.2 text-[10px] font-medium text-ink-badge">
                      {v.language}
                    </span>
                  )}
                </div>
                {v.cells[0]?.file_name && (
                  <div className="truncate text-[11px] text-ink-muted">{v.cells[0].file_name}</div>
                )}
              </div>
              <button
                type="button"
                aria-pressed={isSelected}
                onClick={() => onSelectVersionForMigrate(v.version_key)}
                className={cn(
                  'inline-flex items-center gap-1 rounded-md border px-2.5 py-1 text-[11px] font-medium whitespace-nowrap shrink-0 transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ink-primary',
                  isSelected
                    ? 'sf-btn-primary border-transparent'
                    : 'border-border-default bg-surface-card text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary'
                )}
              >
                <ArrowRightLeft className="w-2.5 h-2.5 shrink-0" aria-hidden="true" />
                仅迁此版
              </button>
            </li>
          );
        })}
      </ul>
    </div>
  );
}
