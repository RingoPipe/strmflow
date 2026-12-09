import { useEffect, useRef, useState } from 'react';
import { AlertTriangle, Check, Copy, Eye, EyeOff, X } from 'lucide-react';
import { copyToClipboard } from '../../utils/clipboard';
import { useFormField } from './FormControls';
import { inputCls } from './styles';

export function SecretInput({
  value,
  onChange,
  placeholder,
  id,
  ariaLabel,
}: {
  value: string;
  onChange: (v: string) => void;
  placeholder?: string;
  id?: string;
  ariaLabel?: string;
}) {
  const [visible, setVisible] = useState(false);
  const [copyStatus, setCopyStatus] = useState<'idle' | 'copied' | 'error'>('idle');
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const mountedRef = useRef(true);
  const field = useFormField();
  const resolvedId = id ?? (field && !field.group ? field.controlId : undefined);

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
    const ok = await copyToClipboard(value);
    if (!mountedRef.current) return;
    if (timerRef.current !== null) {
      clearTimeout(timerRef.current);
    }
    setCopyStatus(ok ? 'copied' : 'error');
    timerRef.current = setTimeout(
      () => {
        timerRef.current = null;
        if (mountedRef.current) {
          setCopyStatus('idle');
        }
      },
      ok ? 1200 : 2000
    );
  };

  const copyLabel =
    copyStatus === 'copied' ? '已复制' : copyStatus === 'error' ? '复制失败' : '复制';

  return (
    <div className="relative flex items-center">
      <input
        id={resolvedId}
        type={visible ? 'text' : 'password'}
        value={value}
        onChange={(e) => onChange(e.target.value)}
        placeholder={placeholder}
        aria-label={ariaLabel}
        aria-describedby={field?.hintId}
        aria-required={field && !field.group && field.required ? true : undefined}
        className={`${inputCls} ${value ? 'pr-36 lg:pr-24' : 'pr-12 lg:pr-10'} font-mono text-xs`}
      />
      <div className="absolute right-0 lg:right-1 flex items-center gap-0.5">
        <button
          type="button"
          title={visible ? '隐藏' : '显示'}
          aria-label={visible ? '隐藏' : '显示'}
          aria-pressed={visible}
          onClick={() => setVisible((v) => !v)}
          className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 rounded lg:p-1 text-ink-muted hover:text-ink-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/50"
        >
          {visible ? <EyeOff className="h-3.5 w-3.5" /> : <Eye className="h-3.5 w-3.5" />}
        </button>
        {value && (
          <button
            type="button"
            title={copyLabel}
            aria-label={copyLabel}
            onClick={() => void handleCopy()}
            className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 rounded lg:p-1 text-ink-muted hover:text-ink-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/50"
          >
            {copyStatus === 'copied' ? (
              <Check className="h-3.5 w-3.5 text-emerald-500" aria-hidden="true" />
            ) : copyStatus === 'error' ? (
              <AlertTriangle className="h-3.5 w-3.5 text-red-500" aria-hidden="true" />
            ) : (
              <Copy className="h-3.5 w-3.5" aria-hidden="true" />
            )}
          </button>
        )}
        {value && (
          <button
            type="button"
            title="清空"
            aria-label="清空"
            onClick={() => onChange('')}
            className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 rounded lg:p-1 text-ink-muted hover:text-red-600 dark:hover:text-red-400 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/50"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        )}
      </div>
    </div>
  );
}
