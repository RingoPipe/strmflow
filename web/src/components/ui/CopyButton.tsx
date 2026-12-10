import { useEffect, useRef, useState } from 'react';
import { AlertTriangle, Check, Copy } from 'lucide-react';
import { copyToClipboard } from '../../utils/clipboard';

export function CopyButton({ text, label = '复制' }: { text: string; label?: string }) {
  const [status, setStatus] = useState<'idle' | 'copied' | 'error'>('idle');
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (timerRef.current !== null) {
        clearTimeout(timerRef.current);
        timerRef.current = null;
      }
    };
  }, []);

  const handleCopy = async () => {
    const ok = await copyToClipboard(text || '');
    if (!mountedRef.current) return;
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
      ? 'border-emerald-500/80 dark:border-emerald-600/80 bg-emerald-50 dark:bg-emerald-950/50 text-emerald-700 dark:text-emerald-300'
      : status === 'error'
        ? 'border-red-300 dark:border-red-800 bg-red-50 dark:bg-red-950/50 text-red-600 dark:text-red-400'
        : 'border-slate-300 dark:border-zinc-700 bg-slate-50 dark:bg-zinc-800 hover:bg-slate-100 dark:hover:bg-zinc-700 text-slate-600 dark:text-zinc-300';

  return (
    <span className="inline-flex shrink-0">
      <button
        type="button"
        onClick={() => void handleCopy()}
        className={`inline-flex items-center justify-center gap-1 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 lg:h-8 rounded-md border px-2.5 text-xs transition-colors duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/50 shrink-0 ${stateCls}`}
      >
        {status === 'copied' ? (
          <Check
            className="h-3.5 w-3.5 text-emerald-600 dark:text-emerald-400"
            aria-hidden="true"
          />
        ) : status === 'error' ? (
          <AlertTriangle
            className="h-3.5 w-3.5 text-red-600 dark:text-red-400"
            aria-hidden="true"
          />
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
