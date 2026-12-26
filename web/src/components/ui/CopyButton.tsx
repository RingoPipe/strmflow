import { useEffect, useRef, useState } from 'react';
import { AlertTriangle, Check, Copy } from 'lucide-react';
import { copyToClipboard } from '../../utils/clipboard';

export function CopyButton({ text, label = '复制' }: { text: string; label?: string }) {
  const [status, setStatus] = useState<'idle' | 'copied' | 'error'>('idle');
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const copyRequestIdRef = useRef(0);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      copyRequestIdRef.current += 1;
      if (timerRef.current !== null) {
        clearTimeout(timerRef.current);
        timerRef.current = null;
      }
    };
  }, []);

  const handleCopy = async () => {
    const requestId = ++copyRequestIdRef.current;
    let ok = false;
    try {
      ok = await copyToClipboard(text || '');
    } catch {
      ok = false;
    }
    if (!mountedRef.current || requestId !== copyRequestIdRef.current) return;
    if (timerRef.current !== null) {
      clearTimeout(timerRef.current);
    }
    setStatus(ok ? 'copied' : 'error');
    timerRef.current = setTimeout(
      () => {
        timerRef.current = null;
        if (mountedRef.current) {
          setStatus('idle');
        }
      },
      ok ? 1200 : 2000
    );
  };

  const stateCls =
    status === 'copied'
      ? 'border-border-success bg-surface-success text-ink-success'
      : status === 'error'
        ? 'border-border-danger bg-surface-danger text-ink-danger'
        : 'border-control-border bg-surface-subtle hover:bg-surface-card dark:hover:bg-surface-elevated hover:border-control-border-hover text-ink-secondary hover:text-ink-primary';

  return (
    <span className="inline-flex shrink-0">
      <button
        type="button"
        onClick={() => void handleCopy()}
        className={`inline-flex items-center justify-center gap-1 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 lg:h-8 rounded-md border px-2.5 text-xs transition-colors duration-150 shrink-0 ${stateCls}`}
      >
        {status === 'copied' ? (
          <Check className="h-3.5 w-3.5 text-ink-success" aria-hidden="true" />
        ) : status === 'error' ? (
          <AlertTriangle className="h-3.5 w-3.5 text-ink-danger" aria-hidden="true" />
        ) : (
          <Copy className="h-3.5 w-3.5" aria-hidden="true" />
        )}
        <span>{status === 'copied' ? '已复制' : status === 'error' ? '复制失败' : label}</span>
      </button>
      <span
        role={status === 'error' ? 'alert' : 'status'}
        aria-live={status === 'error' ? 'assertive' : 'polite'}
        aria-atomic="true"
        className="sr-only"
      >
        {status === 'copied' ? '已复制到剪贴板' : status === 'error' ? '复制失败，请手动复制' : ''}
      </span>
    </span>
  );
}
