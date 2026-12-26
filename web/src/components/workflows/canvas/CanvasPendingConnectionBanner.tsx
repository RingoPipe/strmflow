import { memo } from 'react';

interface CanvasPendingConnectionBannerProps {
  sourceLabel: string;
  sourcePort: string;
  onCancel: () => void;
}

export const CanvasPendingConnectionBanner = memo(function CanvasPendingConnectionBanner({
  sourceLabel,
  sourcePort,
  onCancel,
}: CanvasPendingConnectionBannerProps) {
  const branchSuffix =
    sourcePort === 'true' ? ' (True 分支)' : sourcePort === 'false' ? ' (False 分支)' : '';

  return (
    <div
      role="region"
      aria-label="连线模式提示"
      onPointerDown={(e) => e.stopPropagation()}
      className="absolute bottom-3 left-3 sm:bottom-auto sm:top-14 z-20 max-w-[calc(100%-1.5rem)] flex flex-wrap items-center gap-2 rounded-lg border border-border-default bg-surface-card/95 px-3 py-1.5 text-xs text-ink-primary shadow-sm backdrop-blur-sm"
    >
      <span
        aria-hidden="true"
        className="h-2 w-2 rounded-full bg-indicator-good animate-pulse shrink-0"
      />
      <span>
        正在从「{sourceLabel}」{branchSuffix}连线 · 请点击目标节点左侧端口或按 Esc 取消
      </span>
      <button
        type="button"
        onClick={onCancel}
        className="inline-flex items-center justify-center min-h-6 min-w-6 rounded border border-border-default bg-surface-subtle px-2 py-0.5 text-[11px] font-medium text-ink-secondary hover:text-ink-primary"
      >
        取消
      </button>
    </div>
  );
});
