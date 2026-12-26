import { useRef, type KeyboardEvent } from 'react';
import { CheckCircle2 } from 'lucide-react';
import type {
  MediaMigrationGranularity,
  MergeableVersionCluster,
  SeasonCatalogDetail,
} from '../../../types/mediaCatalog';
import { cn } from '../cn';
import { EpisodeProgressMatrix } from '../EpisodeProgressMatrix';

export interface SeasonProgressSectionProps {
  seasons: SeasonCatalogDetail[];
  activeSeason: number;
  currentSeason: SeasonCatalogDetail | null;
  groupingMode?: string;
  granularity: MediaMigrationGranularity;
  selectedVersionKey: string;
  onSelectSeason: (seasonNumber: number) => void;
  onSelectVersionForMigrate: (versionKey: string) => void;
  onMergeCluster: (cluster: MergeableVersionCluster, targetGroup: string) => Promise<void>;
}

export function SeasonProgressSection({
  seasons,
  activeSeason,
  currentSeason,
  groupingMode,
  granularity,
  selectedVersionKey,
  onSelectSeason,
  onSelectVersionForMigrate,
  onMergeCluster,
}: SeasonProgressSectionProps) {
  const buttonRefs = useRef<Array<HTMLButtonElement | null>>([]);

  const handleSeasonKeyDown = (e: KeyboardEvent<HTMLButtonElement>, index: number) => {
    if (seasons.length <= 1) return;
    let nextIndex: number | null = null;
    if (e.key === 'ArrowRight') {
      nextIndex = (index + 1) % seasons.length;
    } else if (e.key === 'ArrowLeft') {
      nextIndex = (index - 1 + seasons.length) % seasons.length;
    } else if (e.key === 'Home') {
      nextIndex = 0;
    } else if (e.key === 'End') {
      nextIndex = seasons.length - 1;
    }
    if (nextIndex !== null) {
      e.preventDefault();
      onSelectSeason(seasons[nextIndex].season_number);
      buttonRefs.current[nextIndex]?.focus();
    }
  };

  return (
    <div className="space-y-3">
      <div role="group" aria-label="选择剧季" className="flex flex-wrap items-center gap-2">
        {seasons.map((s, idx) => (
          <button
            key={s.season_number}
            ref={(el) => {
              buttonRefs.current[idx] = el;
            }}
            type="button"
            aria-pressed={activeSeason === s.season_number}
            title={s.season_ended ? '本季已完结' : undefined}
            onClick={() => onSelectSeason(s.season_number)}
            onKeyDown={(e) => handleSeasonKeyDown(e, idx)}
            className={cn(
              'inline-flex items-center gap-1.5 rounded-lg border px-3 py-1.5 text-xs font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ink-primary',
              activeSeason === s.season_number
                ? 'border-border-success bg-surface-success text-ink-success'
                : 'border-border-default bg-surface-card text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary'
            )}
          >
            <span>{s.season_name}</span>
            {s.season_ended && (
              <CheckCircle2 className="w-3 h-3 text-ink-success" aria-hidden="true" />
            )}
          </button>
        ))}
      </div>
      {currentSeason && (
        <EpisodeProgressMatrix
          season={currentSeason}
          groupingMode={groupingMode}
          selectedVersionKey={granularity === 'version' ? selectedVersionKey : ''}
          onSelectVersionForMigrate={onSelectVersionForMigrate}
          onMergeCluster={onMergeCluster}
        />
      )}
    </div>
  );
}
