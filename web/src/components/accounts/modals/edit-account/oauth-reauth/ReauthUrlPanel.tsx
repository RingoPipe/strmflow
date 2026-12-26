import { ExternalLink } from 'lucide-react';
import { sanitizeOAuthAuthUrl } from '../../../../oauth-studio/oauthSessionSecurity';
import { CopyButton } from '../../../../ui/CopyButton';
import { toSafeHttpUrl } from '../../../gcpApiHelpers';

interface ReauthUrlPanelProps {
  reauthUrl: string;
  accountLabel: string;
}

export function ReauthUrlPanel({ reauthUrl, accountLabel }: ReauthUrlPanelProps) {
  const safeReauthUrl = sanitizeOAuthAuthUrl(toSafeHttpUrl(reauthUrl));
  if (!safeReauthUrl) {
    return null;
  }
  return (
    <div className="rounded-lg border border-border-default bg-surface-subtle/70 p-3 space-y-2.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="text-xs font-semibold text-slate-800 dark:text-zinc-100">
          重新授权链接已生成（完成后将自动原位更新当前账号）
        </span>
        <div className="inline-flex items-center gap-1.5">
          <a
            href={safeReauthUrl}
            target="_blank"
            rel="noopener noreferrer"
            className="inline-flex h-7 items-center gap-1 rounded-md bg-surface-accent hover:opacity-90 px-2.5 text-xs font-medium text-ink-accent transition-opacity"
          >
            <ExternalLink className="h-3.5 w-3.5" aria-hidden="true" />
            打开 Google 授权页
          </a>
          <CopyButton text={safeReauthUrl} label="复制链接" />
        </div>
      </div>
      <div className="truncate rounded bg-surface-card border border-border-default px-2 py-1 font-mono text-[11px] text-slate-600 dark:text-zinc-300">
        {safeReauthUrl}
      </div>
      <div className="text-[11px] text-ink-muted">
        打开后确认选中 <b>{accountLabel}</b> 并同意权限；网页回调成功后页面会自动刷新生效。如提示{' '}
        <code className="font-mono">redirect_uri_mismatch</code> 或不方便公网回调，可展开下方切为{' '}
        <code className="font-mono">http://127.0.0.1</code> 手动粘贴回调地址栏完成授权。
      </div>
    </div>
  );
}
