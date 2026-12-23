import { AlertTriangle } from 'lucide-react';
import { btnPrimaryCls, btnSecondaryCls } from '../../ui/styles';

interface SystemUpdateStatusBannersProps {
  restarting: boolean;
  composeDriftWarning: string | null | undefined;
  pinnedTagWarning: string | null | undefined;
  confirmDrift: boolean;
  applying: boolean;
  onApply: (allowDrift: boolean) => void;
  onCancelDrift: () => void;
}

export function SystemUpdateStatusBanners({
  restarting,
  composeDriftWarning,
  pinnedTagWarning,
  confirmDrift,
  applying,
  onApply,
  onCancelDrift,
}: SystemUpdateStatusBannersProps) {
  return (
    <div className="!mt-0">
      <div role="status" aria-live="polite">
        {restarting && (
          <div className="mt-3 rounded-md border border-border-default bg-surface-card px-3 py-2 text-xs text-ink-primary">
            更新已下发，服务正在重启切换中，恢复健康后页面将自动刷新...
          </div>
        )}
      </div>

      <div
        className={
          composeDriftWarning
            ? 'mt-3 rounded-md border border-border-warning bg-surface-warning/80 px-3 py-2.5 text-xs text-ink-warning space-y-2'
            : undefined
        }
      >
        <div role="status" aria-live="polite">
          {composeDriftWarning && (
            <div className="flex items-start gap-2">
              <AlertTriangle
                aria-hidden="true"
                className="h-4 w-4 shrink-0 mt-0.5 text-amber-600 dark:text-amber-400"
              />
              <span>{composeDriftWarning}</span>
            </div>
          )}
        </div>
        {composeDriftWarning && confirmDrift && (
          <div className="flex items-center justify-end gap-2 pt-1">
            <button type="button" onClick={onCancelDrift} className={btnSecondaryCls}>
              取消
            </button>
            <button
              type="button"
              disabled={applying}
              onClick={() => onApply(true)}
              className={btnPrimaryCls}
            >
              我已知晓，确认跨通道更新
            </button>
          </div>
        )}
      </div>

      <div role="status" aria-live="polite">
        {pinnedTagWarning && (
          <div className="mt-3 rounded-md border border-border-warning/80 bg-surface-warning/60 px-3 py-2 text-xs text-ink-warning">
            {pinnedTagWarning}
          </div>
        )}
      </div>
    </div>
  );
}
