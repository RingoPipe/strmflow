import { useEffect, useMemo, useRef, useState } from 'react';
import { Check, Copy, ExternalLink } from 'lucide-react';
import { btnSecondaryCls } from '../ui/styles';
import { notify } from '../../stores/toastStore';
import { copyToClipboard } from '../../utils/clipboard';

/**
 * Reusable 10-per-batch SA email copy panel (comma-separated for instant paste into groups.google.com).
 */
export function CopySaEmailsBox({ emails, groupEmail }: { emails: string[]; groupEmail?: string }) {
  const [copiedKey, setCopiedKey] = useState('');
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const mountedRef = useRef(true);
  const copySeqRef = useRef(0);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      copySeqRef.current += 1;
      if (timerRef.current !== null) {
        clearTimeout(timerRef.current);
        timerRef.current = null;
      }
    };
  }, []);

  const chunks = useMemo(() => {
    const out: string[][] = [];
    for (let i = 0; i < emails.length; i += 10) {
      out.push(emails.slice(i, i + 10));
    }
    return out;
  }, [emails]);

  const copyText = async (key: string, text: string, label: string) => {
    const seq = ++copySeqRef.current;
    let ok = false;
    try {
      ok = await copyToClipboard(text);
    } catch {
      ok = false;
    }
    if (!mountedRef.current || copySeqRef.current !== seq) return;
    if (ok) {
      if (timerRef.current !== null) {
        clearTimeout(timerRef.current);
      }
      setCopiedKey(key);
      notify('success', `已复制 ${label}`);
      timerRef.current = setTimeout(() => {
        timerRef.current = null;
        if (mountedRef.current && copySeqRef.current === seq) {
          setCopiedKey((cur) => (cur === key ? '' : cur));
        }
      }, 1800);
    } else {
      notify('error', '浏览器剪贴板写入失败，请手动选中文本框复制');
    }
  };

  if (emails.length === 0) {
    return <div className="text-xs text-ink-muted py-2">暂无可复制的 Service Account 邮箱。</div>;
  }

  return (
    <div className="space-y-2.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="text-xs text-ink-secondary">
          共 <span className="font-semibold text-ink-primary">{emails.length}</span> 个 SA
          邮箱，已按 Google 免费群组单次上限拆分为{' '}
          <span className="font-semibold text-ink-primary">{chunks.length}</span> 批（每批最多 10
          个，英文逗号分隔，可直接粘贴至添加成员框）。
        </div>
        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={() => void copyText('all', emails.join(', '), `全部 ${emails.length} 个邮箱`)}
            className={btnSecondaryCls}
          >
            {copiedKey === 'all' ? (
              <Check className="h-3.5 w-3.5 text-emerald-600" aria-hidden="true" />
            ) : (
              <Copy className="h-3.5 w-3.5" aria-hidden="true" />
            )}
            复制全部 ({emails.length})
          </button>
          <a
            href="https://groups.google.com"
            target="_blank"
            rel="noopener noreferrer"
            className={btnSecondaryCls}
          >
            <ExternalLink className="h-3.5 w-3.5" aria-hidden="true" />
            打开 Google Groups
          </a>
        </div>
      </div>

      {groupEmail && (
        <div className="rounded-lg border border-border-default bg-surface-subtle/70 px-3 py-2 text-xs text-ink-secondary flex flex-wrap items-center justify-between gap-2">
          <span>
            目标群组邮箱：<span className="font-mono font-semibold">{groupEmail}</span>
          </span>
          <button
            type="button"
            onClick={() => void copyText('group', groupEmail, '群组邮箱')}
            className="inline-flex items-center gap-1 rounded border border-control-border bg-surface-card px-2 py-0.5 text-[11px] font-medium text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary"
          >
            {copiedKey === 'group' ? (
              <Check className="h-3.5 w-3.5 text-emerald-600" aria-hidden="true" />
            ) : (
              <Copy className="h-3.5 w-3.5" aria-hidden="true" />
            )}
            复制群组邮箱
          </button>
        </div>
      )}

      <div className="grid grid-cols-1 md:grid-cols-2 gap-2.5">
        {chunks.map((chunk, idx) => {
          const key = `chunk-${idx}`;
          const start = idx * 10 + 1;
          const end = idx * 10 + chunk.length;
          const joined = chunk.join(', ');
          return (
            <div
              key={key}
              className="rounded-lg border border-border-subtle bg-surface-subtle/70 p-2.5 space-y-1.5"
            >
              <div className="flex items-center justify-between gap-2">
                <span className="text-[11px] font-semibold text-ink-primary">
                  第 {idx + 1} 批（#{start}～#{end}，共 {chunk.length} 个）
                </span>
                <button
                  type="button"
                  onClick={() =>
                    void copyText(key, joined, `第 ${idx + 1} 批 (${chunk.length} 个)`)
                  }
                  className="inline-flex items-center gap-1 rounded border border-border-default bg-surface-card px-2 py-0.5 text-[11px] font-medium text-ink-secondary hover:border-border-strong hover:text-ink-primary"
                >
                  {copiedKey === key ? (
                    <Check className="h-3 w-3 text-emerald-600" aria-hidden="true" />
                  ) : (
                    <Copy className="h-3 w-3" aria-hidden="true" />
                  )}
                  {copiedKey === key ? '已复制' : '一键复制本批'}
                </button>
              </div>
              <textarea
                aria-label={`第 ${idx + 1} 批 Service Account 邮箱（#${start}～#${end}）`}
                readOnly
                rows={3}
                value={joined}
                onFocus={(e) => e.currentTarget.select()}
                className="w-full rounded border border-control-border hover:border-control-border-hover bg-surface-canvas px-2 py-1.5 font-mono text-[11px] text-ink-secondary resize-none focus:border-ink-success"
              />
            </div>
          );
        })}
      </div>
    </div>
  );
}
