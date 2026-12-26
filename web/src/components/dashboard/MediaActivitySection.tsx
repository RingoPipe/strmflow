import { memo, useCallback } from 'react';
import type { ModuleTabKey } from '../../types/common';
import type { DashboardMediaResp } from '../../types/dashboard';
import { MediaActivityFeedPanel } from './MediaActivityFeedPanel';

interface MediaActivitySectionProps {
  mediaData: DashboardMediaResp | null;
  loadingMedia: boolean;
  onNavigate: (tab: ModuleTabKey) => void;
}

export const MediaActivitySection = memo(function MediaActivitySection({
  mediaData,
  loadingMedia,
  onNavigate,
}: MediaActivitySectionProps) {
  const isInitialLoading = loadingMedia && !mediaData;
  const navigateRecords = useCallback(() => onNavigate('records'), [onNavigate]);

  return (
    <div className="grid grid-cols-1 lg:grid-cols-2 gap-6 items-start">
      <MediaActivityFeedPanel
        title="最近新增与洗版"
        actionLabel="同步记录"
        emptyLabel="暂无新增入库动态"
        kind="added"
        records={mediaData?.recent_added}
        isLoading={isInitialLoading}
        onNavigateRecords={navigateRecords}
      />

      <MediaActivityFeedPanel
        title="最近删除与清理"
        actionLabel="全部记录"
        emptyLabel="暂无删除与回收记录"
        kind="deleted"
        records={mediaData?.recent_deleted}
        isLoading={isInitialLoading}
        onNavigateRecords={navigateRecords}
      />
    </div>
  );
});
