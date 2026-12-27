import { useId } from 'react';
import { AlertCircle, RefreshCw } from 'lucide-react';
import { btnPrimaryCls } from '../../ui/styles';

interface BootstrapErrorCardProps {
  error: string;
  bootstrapping: boolean;
  onRetry: () => void;
}

export function BootstrapErrorCard({ error, bootstrapping, onRetry }: BootstrapErrorCardProps) {
  const titleId = useId();
  const normalizedError = error?.trim() || '未能从后端获取应用配置，请稍后重试';

  return (
    <section
      role="alert"
      aria-labelledby={titleId}
      className="mx-auto my-12 max-w-md rounded-xl border border-red-200/90 dark:border-red-900/60 surface-elevated p-6 shadow-modal space-y-4 animate-view-enter"
    >
      <div className="flex items-start gap-3">
        <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-surface-danger text-ink-danger">
          <AlertCircle className="h-5 w-5" aria-hidden="true" />
        </div>
        <div className="min-w-0">
          <h2 id={titleId} className="text-sm font-semibold text-ink-primary">
            初始化加载失败
          </h2>
          <p className="mt-1 text-xs text-ink-muted leading-relaxed">
            未能从后端获取应用配置，可能是服务正在重启、反向代理异常或网络连接中断。
          </p>
        </div>
      </div>
      <div className="rounded-lg border border-border-danger/70 bg-surface-danger/70 px-3 py-2 text-xs font-mono text-ink-danger break-words">
        {normalizedError}
      </div>
      <div className="flex items-center justify-end gap-2">
        <button
          type="button"
          disabled={bootstrapping}
          aria-busy={bootstrapping || undefined}
          onClick={onRetry}
          className={btnPrimaryCls}
        >
          <RefreshCw
            className={`h-3.5 w-3.5 ${bootstrapping ? 'animate-spin' : ''}`}
            aria-hidden="true"
          />
          {bootstrapping ? '重试中...' : '重试'}
        </button>
      </div>
    </section>
  );
}
