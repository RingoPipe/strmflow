import { ArrowUpCircle, RefreshCw, ShieldCheck } from 'lucide-react';
import type { UpdateStatusSnapshot } from '../../../types/config';
import { MetaTag } from '../../ui/PrecisionPrimitives';
import { btnPrimaryCls, btnSecondaryCls } from '../../ui/styles';
import { formatApplyButtonLabel, formatCapabilityLabel } from '../systemUpdateHelpers';

interface SystemUpdateHeaderProps {
  status: UpdateStatusSnapshot | null;
  loading: boolean;
  checking: boolean;
  applying: boolean;
  restarting: boolean;
  hasUpdate: boolean;
  onCheck: () => void;
  onApply: (allowDrift: boolean) => void;
}

export function SystemUpdateHeader({
  status,
  loading,
  checking,
  applying,
  restarting,
  hasUpdate,
  onCheck,
  onApply,
}: SystemUpdateHeaderProps) {
  return (
    <div className="flex flex-wrap items-start justify-between gap-3">
      <div className="space-y-1">
        <div className="flex flex-wrap items-center gap-2">
          <span className="text-sm font-semibold text-ink-primary">
            当前版本 v{status?.current_version ?? '0.2.1'}
          </span>
          {status?.current_commit && status.current_commit !== 'unknown' && (
            <MetaTag>{status.current_commit.slice(0, 7)}</MetaTag>
          )}
          <MetaTag>运行通道: {status?.current_channel ?? 'stable'}</MetaTag>
        </div>
        <div className="flex items-center gap-1.5 text-xs text-ink-muted">
          <ShieldCheck
            aria-hidden="true"
            className="h-3.5 w-3.5 shrink-0 text-emerald-600 dark:text-emerald-400"
          />
          <span>{formatCapabilityLabel(loading, status)}</span>
        </div>
        {status?.container_image && (
          <div className="text-[11px] font-mono text-ink-muted break-all">
            当前镜像：{status.container_image}
            {status.target_image && status.target_image !== status.container_image
              ? ` -> 目标镜像：${status.target_image}`
              : ''}
          </div>
        )}
      </div>

      <div className="flex flex-wrap items-center gap-2">
        <button
          type="button"
          disabled={checking || applying || restarting}
          aria-busy={checking || undefined}
          onClick={onCheck}
          className={btnSecondaryCls}
        >
          <RefreshCw
            aria-hidden="true"
            className={`h-3.5 w-3.5 ${checking ? 'animate-spin' : ''}`}
          />
          {checking ? '检查中...' : '立即检查更新'}
        </button>
        {status?.can_self_update && (hasUpdate || Boolean(status.compose_drift_warning)) && (
          <button
            type="button"
            disabled={applying || restarting || checking}
            aria-busy={applying || restarting || undefined}
            onClick={() => onApply(false)}
            className={btnPrimaryCls}
          >
            <ArrowUpCircle aria-hidden="true" className="h-3.5 w-3.5" />
            {formatApplyButtonLabel({
              restarting,
              applying,
              latestVersion: status.latest?.latest_version,
            })}
          </button>
        )}
      </div>
    </div>
  );
}
