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
  granularity,
  selectedVersionKey,
  onSelectSeason,
  onSelectVersionForMigrate,
  onMergeCluster,
}: SeasonProgressSectionProps) {
  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center gap-2">
        {seasons.map((s) => (
          <button
            key={s.season_number}
            type="button"
            aria-pressed={activeSeason === s.season_number}
            onClick={() => onSelectSeason(s.season_number)}
            className={cn(
              'inline-flex items-center gap-1.5 rounded-lg border px-3 py-1.5 text-xs font-medium transition-colors',
              activeSeason === s.season_number
                ? 'border-border-success bg-surface-success text-ink-success'
                : 'border-border-default bg-surface-card text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary'
            )}
          >
            <span>{s.season_name}</span>
            {s.season_ended && <CheckCircle2 className="w-3 h-3 text-ink-success" />}
          </button>
        ))}
      </div>
      {currentSeason && (
        <EpisodeProgressMatrix
          season={currentSeason}
          selectedVersionKey={granularity === 'version' ? selectedVersionKey : ''}
          onSelectVersionForMigrate={onSelectVersionForMigrate}
          onMergeCluster={onMergeCluster}
        />
      )}
    </div>
  );
}
