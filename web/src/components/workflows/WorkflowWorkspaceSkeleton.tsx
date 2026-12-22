import { Skeleton, SkeletonListRows } from '../ui/Status';

export function WorkflowWorkspaceSkeleton() {
  return (
    <div
      role="status"
      aria-busy="true"
      aria-label="加载工作流"
      className="flex-1 min-w-0 flex flex-col rounded-xl border border-border-default surface-card overflow-hidden"
    >
      <div
        aria-hidden="true"
        className="px-4 py-2.5 border-b border-border-default flex flex-wrap items-center justify-between gap-3"
      >
        <div className="flex items-center gap-3 min-w-0">
          <Skeleton className="h-6 w-32 sm:w-44 rounded-full" />
          <Skeleton className="h-5 w-16 rounded-full shrink-0" />
        </div>
        <div className="flex items-center gap-2 shrink-0">
          <Skeleton className="h-7 w-20 rounded-lg" />
          <Skeleton className="h-7 w-20 rounded-lg" />
          <Skeleton className="h-7 w-7 rounded-lg" />
        </div>
      </div>

      <div
        aria-hidden="true"
        className="flex-1 min-h-0 flex flex-col xl:flex-row xl:overflow-hidden rounded-b-xl"
      >
        <div
          className="h-[380px] sm:h-[420px] xl:h-auto xl:flex-1 xl:min-h-0 relative flex items-center justify-center p-6 overflow-hidden sf-workflow-canvas"
          style={{
            backgroundImage: 'radial-gradient(rgba(16, 185, 129, 0.22) 1.05px, transparent 1.05px)',
            backgroundSize: '20px 20px',
          }}
        >
          <div className="relative flex flex-wrap md:flex-nowrap items-center justify-center md:justify-between gap-4 w-full max-w-2xl">
            <svg
              className="hidden md:block absolute inset-0 w-full h-full pointer-events-none"
              fill="none"
              preserveAspectRatio="none"
              viewBox="0 0 672 160"
            >
              <path
                d="M 184 80 C 208 80, 220 80, 244 80"
                stroke="currentColor"
                className="text-slate-300 dark:text-zinc-700"
                strokeDasharray="6 6"
                strokeLinecap="round"
                strokeWidth="2"
              />
              <path
                d="M 428 80 C 452 80, 464 80, 488 80"
                stroke="currentColor"
                className="text-slate-300 dark:text-zinc-700"
                strokeDasharray="6 6"
                strokeLinecap="round"
                strokeWidth="2"
              />
            </svg>
            {[0, 1, 2].map((idx) => (
              <div
                key={idx}
                className="relative z-10 w-44 rounded-xl border border-border-subtle surface-card p-3.5 space-y-3"
              >
                <div className="flex items-center gap-2.5">
                  <Skeleton className="h-7 w-7 rounded-lg shrink-0" />
                  <Skeleton className="h-3.5 w-24" />
                </div>
                <div className="space-y-2">
                  <Skeleton className="h-2.5 w-full" />
                  <Skeleton className="h-2.5 w-4/5" />
                </div>
                <div className="pt-1.5 border-t border-border-subtle flex items-center justify-between">
                  <Skeleton className="h-4 w-12 rounded-full" />
                  <Skeleton className="h-2 w-2 rounded-full" />
                </div>
              </div>
            ))}
          </div>
        </div>

        <div className="w-full xl:w-80 xl:shrink-0 xl:min-h-0 border-t xl:border-t-0 xl:border-l border-border-default bg-surface-sidebar flex flex-col">
          <div className="px-3 py-2.5 border-b border-border-default flex items-center justify-between">
            <div className="flex items-center gap-2">
              <Skeleton className="h-5 w-16 rounded" />
              <Skeleton className="h-5 w-20 rounded" />
            </div>
            <Skeleton className="h-6 w-6 rounded" />
          </div>
          <div className="p-3.5 flex-1">
            <SkeletonListRows
              rows={4}
              variant="card"
              withAvatar
              avatarClassName="h-5 w-5 rounded-full shrink-0"
              label="加载检查器..."
            />
          </div>
        </div>
      </div>
    </div>
  );
}
