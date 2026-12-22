import { AlertTriangle } from 'lucide-react';

interface LiveLogsDisconnectedBannerProps {
  onReconnect: () => void;
}

export function LiveLogsDisconnectedBanner({ onReconnect }: LiveLogsDisconnectedBannerProps) {
  return (
    <div
      role="alert"
      className="flex flex-wrap items-center justify-between gap-2.5 rounded-lg border border-border-warning bg-surface-warning px-3.5 py-2 text-xs text-ink-warning shrink-0"
    >
      <div className="flex items-center gap-2 font-medium">
        <AlertTriangle className="h-4 w-4 shrink-0" aria-hidden="true" />
        <span>实时日志流已断开，新日志暂不会自动推送。</span>
      </div>
      <button
        type="button"
        onClick={onReconnect}
        className="inline-flex items-center justify-center rounded-md border border-border-warning bg-surface-card hover:bg-surface-warning-hover px-2.5 py-1 max-lg:min-h-[44px] max-lg:min-w-[44px] text-xs font-semibold text-ink-warning transition-colors duration-150 shrink-0"
      >
        立即重连
      </button>
    </div>
  );
}
