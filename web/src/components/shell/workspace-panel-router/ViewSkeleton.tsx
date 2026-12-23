import { Skeleton } from '../../ui/Status';

export function ViewSkeleton() {
  return (
    <div
      className="space-y-5 animate-view-enter"
      role="status"
      aria-busy="true"
      aria-label="加载中"
    >
      <div className="grid grid-cols-1 sm:grid-cols-2 xl:grid-cols-4 gap-4">
        {[0, 1, 2, 3].map((idx) => (
          <div
            key={idx}
            className="rounded-xl border border-border-default surface-card p-5 space-y-3"
          >
            <div className="flex items-center justify-between">
              <Skeleton className="h-3.5 w-24" />
              <Skeleton className="h-8 w-8 rounded-lg" />
            </div>
            <Skeleton className="h-7 w-28" />
            <Skeleton className="h-3 w-36" />
          </div>
        ))}
      </div>
      <div className="rounded-xl border border-border-default surface-card p-5 space-y-3.5">
        <Skeleton className="h-4 w-44" />
        <div className="space-y-2.5 pt-1">
          <Skeleton className="h-10 w-full rounded-lg" />
          <Skeleton className="h-10 w-full rounded-lg" />
          <Skeleton className="h-10 w-4/5 rounded-lg" />
        </div>
      </div>
    </div>
  );
}
