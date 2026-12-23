import { Skeleton } from '../../ui/Status';

export function ConfigTabLoadingFallback() {
  return (
    <div className="space-y-3 py-3" role="status" aria-busy="true" aria-label="加载中">
      <Skeleton className="h-8 w-48" />
      <Skeleton className="h-24 w-full" />
      <Skeleton className="h-24 w-full" />
    </div>
  );
}
