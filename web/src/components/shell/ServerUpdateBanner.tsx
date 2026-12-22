import { memo, useRef } from 'react';
import { RefreshCw } from 'lucide-react';
import { useAnimatedPresence } from '../../hooks/useAnimatedPresence';
import { useInert } from '../../hooks/useInert';

export interface ServerUpdateBannerProps {
  pendingServerBuild: string | null;
  hasUnsavedChanges: boolean;
  onReload: () => void;
}

export const ServerUpdateBanner = memo(function ServerUpdateBanner({
  pendingServerBuild,
  hasUnsavedChanges,
  onReload,
}: ServerUpdateBannerProps) {
  const hasUpdate = Boolean(pendingServerBuild);
  const { mounted, state, onAnimationEnd } = useAnimatedPresence(hasUpdate);
  const sectionRef = useRef<HTMLElement | null>(null);
  const message = hasUnsavedChanges
    ? '服务端已更新至新版本，当前存在未保存的修改；请先保存或放弃修改后再刷新页面。'
    : '服务端已更新至新版本，点击立即刷新以加载最新界面。';
  const lastMessageRef = useRef(message);
  if (hasUpdate) {
    lastMessageRef.current = message;
  }

  const isClosing = state === 'closed';
  useInert(sectionRef, mounted && isClosing);

  if (!mounted) {
    return null;
  }

  const renderedMessage = hasUpdate ? message : lastMessageRef.current;

  return (
    <section
      ref={sectionRef}
      role="status"
      aria-live="polite"
      aria-label="版本更新提示"
      aria-hidden={isClosing || undefined}
      data-state={state}
      onAnimationEnd={onAnimationEnd}
      className={`shrink-0 border-b border-border-warning bg-surface-warning/90 px-4 sm:px-6 py-2 data-[state=open]:animate-banner-in data-[state=closed]:animate-banner-out ${
        isClosing ? 'pointer-events-none' : ''
      }`.trim()}
    >
      <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-ink-warning">
        <div className="inline-flex items-center gap-2 min-w-0">
          <RefreshCw className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          <span className="leading-snug">{renderedMessage}</span>
        </div>
        <button
          type="button"
          disabled={isClosing}
          onClick={onReload}
          className="inline-flex items-center justify-center gap-1.5 min-h-[44px] lg:min-h-7 rounded-md border border-border-warning bg-surface-card px-2.5 py-1 text-xs font-medium text-ink-warning hover:bg-surface-warning-hover active:scale-[0.98] transition-colors shrink-0"
        >
          <RefreshCw className="h-3 w-3" aria-hidden="true" />
          立即刷新
        </button>
      </div>
    </section>
  );
});
