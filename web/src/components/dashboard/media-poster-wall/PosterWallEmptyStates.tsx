import type { ModuleTabKey } from '../../../types/common';
import { Skeleton } from '../../ui/Status';
import { btnSecondaryCls } from '../../ui/styles';

const SKELETON_SLOTS = [0, 1, 2, 3, 4, 5, 6, 7];

export function PosterWallLoadingSkeleton() {
  return (
    <div role="status" aria-busy="true" className="flex gap-3.5 overflow-hidden pb-1.5">
      <span className="sr-only">加载媒体库海报墙...</span>
      {SKELETON_SLOTS.map((idx) => (
        <div key={idx} className="w-[116px] shrink-0 space-y-2">
          <Skeleton className="aspect-[2/3] w-full rounded-lg" />
          <Skeleton className="h-3 w-4/5" />
          <Skeleton className="h-2.5 w-1/2" />
        </div>
      ))}
    </div>
  );
}

export function PosterWallDisconnectedState({
  onNavigate,
}: {
  onNavigate: (tab: ModuleTabKey) => void;
}) {
  return (
    <div
      aria-live="polite"
      className="min-h-[214px] flex flex-col items-center justify-center text-center space-y-2.5"
    >
      <div className="text-sm text-ink-muted">暂未连接到 Emby 媒体服务器</div>
      <button type="button" onClick={() => onNavigate('emby')} className={btnSecondaryCls}>
        前往配置 Emby
      </button>
    </div>
  );
}

export function PosterWallEmptyLibraryState() {
  return (
    <div
      aria-live="polite"
      className="min-h-[214px] flex items-center justify-center text-center text-sm text-ink-muted"
    >
      该媒体库暂无入库项目
    </div>
  );
}
