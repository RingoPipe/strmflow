import type { MediaActivityRecord } from '../../types/dashboard';
import { LiveStatus, SkeletonListRows } from '../ui/Status';
import { TabPanel } from '../ui/UnderlineTabs';
import type { MediaKindFilter } from './logsCenterTypes';
import { MediaActivitiesToolbar } from './media-activities/MediaActivitiesToolbar';
import { MediaActivityRow } from './media-activities/MediaActivityRow';
import { getMediaActivitiesStatusMessage } from './media-activities/mediaActivityMeta';

interface MediaActivitiesTabProps {
  panelId: string;
  labelledBy: string;
  loading?: boolean;
  activities: MediaActivityRecord[];
  mediaKindFilter: MediaKindFilter;
  mediaSearch: string;
  onMediaKindFilterChange: (kind: MediaKindFilter) => void;
  onMediaSearchChange: (value: string) => void;
}

export function MediaActivitiesTab({
  panelId,
  labelledBy,
  loading = false,
  activities,
  mediaKindFilter,
  mediaSearch,
  onMediaKindFilterChange,
  onMediaSearchChange,
}: MediaActivitiesTabProps) {
  const statusMessage = getMediaActivitiesStatusMessage(loading, activities.length);

  return (
    <TabPanel id={panelId} labelledBy={labelledBy} className="relative space-y-4">
      <MediaActivitiesToolbar
        count={activities.length}
        mediaKindFilter={mediaKindFilter}
        mediaSearch={mediaSearch}
        onMediaKindFilterChange={onMediaKindFilterChange}
        onMediaSearchChange={onMediaSearchChange}
      />

      <div className="rounded-[14px] border border-border-default surface-card overflow-hidden">
        <div className="inset-divider-list">
          {loading ? (
            <SkeletonListRows
              rows={5}
              withAvatar
              avatarClassName="h-14 w-10 rounded-md shrink-0"
              label="加载媒体动态..."
            />
          ) : activities.length === 0 ? (
            <div className="py-12 text-center text-sm text-ink-muted">暂无匹配的媒体增删记录</div>
          ) : (
            activities.map((rec) => <MediaActivityRow key={rec.id} record={rec} />)
          )}
        </div>
      </div>
      <LiveStatus visuallyHidden ready={!loading} debounceMs={250} message={statusMessage} />
    </TabPanel>
  );
}
