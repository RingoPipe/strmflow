import { SearchField } from '../../ui/FormControls';
import { Toolbar } from '../../ui/Layout';
import { ToggleButton, ToggleButtonGroup } from '../../ui/ToggleButtonGroup';
import type { MediaKindFilter } from '../logsCenterTypes';
import { MEDIA_KIND_OPTIONS } from './mediaActivityMeta';

interface MediaActivitiesToolbarProps {
  count: number;
  mediaKindFilter: MediaKindFilter;
  mediaSearch: string;
  onMediaKindFilterChange: (kind: MediaKindFilter) => void;
  onMediaSearchChange: (value: string) => void;
}

export function MediaActivitiesToolbar({
  count,
  mediaKindFilter,
  mediaSearch,
  onMediaKindFilterChange,
  onMediaSearchChange,
}: MediaActivitiesToolbarProps) {
  return (
    <Toolbar
      title="媒体增删动态"
      count={count}
      left={
        <div className="flex flex-col sm:flex-row sm:flex-wrap sm:items-center gap-2.5 w-full sm:w-auto">
          <ToggleButtonGroup
            ariaLabel="按媒体动态类型筛选"
            className="inline-flex flex-wrap w-full sm:w-auto rounded-lg border border-border-default bg-surface-subtle p-0.5"
          >
            {MEDIA_KIND_OPTIONS.map(([k, lbl]) => (
              <ToggleButton
                key={k}
                pressed={mediaKindFilter === k}
                onClick={() => onMediaKindFilterChange(k)}
                className={`flex-1 sm:flex-initial rounded-[6px] px-2.5 sm:px-3 max-lg:min-h-[44px] lg:min-h-0 py-1 text-xs font-medium transition-[color,background-color,box-shadow] duration-150 ${
                  mediaKindFilter === k
                    ? 'bg-surface-card dark:bg-surface-elevated text-ink-primary shadow-card'
                    : 'text-ink-secondary hover:text-ink-primary'
                }`}
              >
                {lbl}
              </ToggleButton>
            ))}
          </ToggleButtonGroup>
          <SearchField
            value={mediaSearch}
            onChange={onMediaSearchChange}
            label="按剧名、文件名或任务搜索"
            placeholder="按剧名、文件名或任务搜索..."
            className="w-full sm:w-64"
          />
        </div>
      }
    />
  );
}
