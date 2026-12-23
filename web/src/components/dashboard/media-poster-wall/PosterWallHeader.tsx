import { ExternalLink } from 'lucide-react';
import { ToggleButton, ToggleButtonGroup } from '../../ui/ToggleButtonGroup';

interface PosterWallHeaderProps {
  embyConnected: boolean;
  publicHost?: string;
  allLibraries: string[];
  activeLib: string;
  onSelectLib: (lib: string) => void;
  visibleCount: number;
  canExpand: boolean;
  isExpanded: boolean;
  onToggleExpand: () => void;
}

const filterButtonBaseCls =
  'inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 rounded-md px-2.5 py-1 font-medium transition-colors duration-150';

function getFilterButtonCls(active: boolean) {
  return `${filterButtonBaseCls} ${
    active
      ? 'bg-surface-card dark:bg-surface-elevated text-ink-primary border border-border-default'
      : 'border border-transparent text-ink-muted hover:text-ink-primary'
  }`;
}

export function PosterWallHeader({
  embyConnected,
  publicHost,
  allLibraries,
  activeLib,
  onSelectLib,
  visibleCount,
  canExpand,
  isExpanded,
  onToggleExpand,
}: PosterWallHeaderProps) {
  const expandButton = canExpand ? (
    <button
      type="button"
      aria-expanded={isExpanded}
      onClick={onToggleExpand}
      className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 lg:h-7 rounded-md border border-border-default bg-surface-card px-2.5 py-1 text-xs font-medium text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary transition-colors tabular-nums shrink-0"
    >
      {isExpanded ? '收起为单行' : `展开全部 (${visibleCount})`}
    </button>
  ) : null;

  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex items-center gap-2">
          <h2 className="text-[15.5px] font-semibold tracking-[-0.015em] text-ink-primary">
            媒体库海报墙
          </h2>
          {embyConnected && (
            <span className="min-w-[26px] text-center rounded-full bg-surface-subtle px-2 py-0.5 font-mono text-[11px] font-normal text-ink-secondary tabular-nums">
              {visibleCount}
            </span>
          )}
        </div>

        <div className="flex items-center gap-3 shrink-0">
          {allLibraries.length <= 1 && expandButton}

          {publicHost && (
            <a
              href={publicHost}
              target="_blank"
              rel="noreferrer"
              className="inline-flex items-center gap-1 text-xs font-medium text-ink-secondary hover:text-ink-primary transition-colors shrink-0"
            >
              <span>打开 Emby</span>
              <ExternalLink className="h-3 w-3" aria-hidden="true" />
            </a>
          )}
        </div>
      </div>

      {allLibraries.length > 1 && (
        <div
          data-testid="poster-wall-toolbar"
          className="flex flex-wrap items-center justify-between gap-2 min-h-[34px]"
        >
          <ToggleButtonGroup
            ariaLabel="按媒体库筛选"
            className="inline-flex flex-wrap items-center rounded-lg border border-border-default bg-surface-subtle p-0.5 text-xs"
          >
            <ToggleButton
              pressed={activeLib === 'ALL'}
              onClick={() => onSelectLib('ALL')}
              className={getFilterButtonCls(activeLib === 'ALL')}
            >
              全部
            </ToggleButton>
            {allLibraries.map((lib) => (
              <ToggleButton
                key={lib}
                pressed={activeLib === lib}
                onClick={() => onSelectLib(lib)}
                className={getFilterButtonCls(activeLib === lib)}
              >
                {lib}
              </ToggleButton>
            ))}
          </ToggleButtonGroup>

          <div className="shrink-0">{expandButton}</div>
        </div>
      )}
    </>
  );
}
