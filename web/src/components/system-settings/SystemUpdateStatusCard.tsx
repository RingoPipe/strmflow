import {
  AlertTriangle,
  ArrowUpCircle,
  CheckCircle2,
  Copy,
  ExternalLink,
  RefreshCw,
  ShieldCheck,
} from 'lucide-react';
import type { UpdateStatusSnapshot } from '../../types/config';
import { AlertBanner } from '../ui/AlertBanner';
import { MetaTag } from '../ui/PrecisionPrimitives';
import { ScrollableRegion } from '../ui/ScrollableRegion';
import { btnPrimaryCls, btnSecondaryCls } from '../ui/styles';
import { ReleaseNotesMarkdown } from './ReleaseNotesMarkdown';
import { formatApplyButtonLabel, formatCapabilityLabel } from './systemUpdateHelpers';

interface SystemUpdateStatusCardProps {
  status: UpdateStatusSnapshot | null;
  loading: boolean;
  checking: boolean;
  applying: boolean;
  restarting: boolean;
  confirmDrift: boolean;
  onCheck: () => void;
  onApply: (allowDrift: boolean) => void;
  onCancelDrift: () => void;
  onCopyCommand: () => void;
}

export function SystemUpdateStatusCard({
  status,
  loading,
  checking,
  applying,
  restarting,
  confirmDrift,
  onCheck,
  onApply,
  onCancelDrift,
  onCopyCommand,
}: SystemUpdateStatusCardProps) {
  const latest = status?.latest;
  const hasUpdate = Boolean(latest?.has_update);

  return (
    <div className="rounded-lg border border-border-subtle bg-surface-subtle/50 p-4 space-y-3">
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
            <ShieldCheck className="h-3.5 w-3.5 shrink-0 text-emerald-600 dark:text-emerald-400" />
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
            onClick={onCheck}
            className={btnSecondaryCls}
          >
            <RefreshCw className={`h-3.5 w-3.5 ${checking ? 'animate-spin' : ''}`} />
            {checking ? '检查中...' : '立即检查更新'}
          </button>
          {status?.can_self_update && (hasUpdate || Boolean(status.compose_drift_warning)) && (
            <button
              type="button"
              disabled={applying || restarting || checking}
              onClick={() => onApply(false)}
              className={btnPrimaryCls}
            >
              <ArrowUpCircle className="h-3.5 w-3.5" />
              {formatApplyButtonLabel({
                restarting,
                applying,
                latestVersion: latest?.latest_version,
              })}
            </button>
          )}
        </div>
      </div>

      <div className="!mt-0">
        <div role="status" aria-live="polite">
          {restarting && (
            <div className="mt-3 rounded-md border border-border-default bg-surface-card px-3 py-2 text-xs text-ink-primary">
              更新已下发，服务正在重启切换中，恢复健康后页面将自动刷新...
            </div>
          )}
        </div>

        <div
          className={
            status?.compose_drift_warning
              ? 'mt-3 rounded-md border border-border-warning bg-surface-warning/80 px-3 py-2.5 text-xs text-ink-warning space-y-2'
              : undefined
          }
        >
          <div role="status" aria-live="polite">
            {status?.compose_drift_warning && (
              <div className="flex items-start gap-2">
                <AlertTriangle
                  aria-hidden="true"
                  className="h-4 w-4 shrink-0 mt-0.5 text-amber-600 dark:text-amber-400"
                />
                <span>{status.compose_drift_warning}</span>
              </div>
            )}
          </div>
          {status?.compose_drift_warning && confirmDrift && (
            <div className="flex items-center justify-end gap-2 pt-1">
              <button type="button" onClick={onCancelDrift} className={btnSecondaryCls}>
                取消
              </button>
              <button
                type="button"
                disabled={applying}
                onClick={() => onApply(true)}
                className={btnPrimaryCls}
              >
                我已知晓，确认跨通道更新
              </button>
            </div>
          )}
        </div>

        <div role="status" aria-live="polite">
          {status?.pinned_tag_warning && (
            <div className="mt-3 rounded-md border border-border-warning/80 bg-surface-warning/60 px-3 py-2 text-xs text-ink-warning">
              {status.pinned_tag_warning}
            </div>
          )}
        </div>
      </div>

      {latest && (
        <div className="pt-3 border-t border-border-subtle space-y-2">
          <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
            <div className="flex items-center gap-1.5 font-medium text-ink-primary">
              {latest.has_update ? (
                <ArrowUpCircle className="h-3.5 w-3.5 text-ink-primary" />
              ) : (
                <CheckCircle2 className="h-3.5 w-3.5 text-ink-success" />
              )}
              <span>
                {latest.has_update
                  ? `发现新版本：${latest.latest_version}（${latest.channel}）`
                  : `已是最新：${latest.latest_version}（${latest.channel}）`}
              </span>
            </div>
            {latest.release_url && (
              <a
                href={latest.release_url}
                target="_blank"
                rel="noreferrer"
                className="inline-flex items-center gap-1 text-ink-secondary hover:text-ink-primary hover:underline"
              >
                查看发布页 <ExternalLink className="h-3 w-3" />
              </a>
            )}
          </div>
          {latest.release_notes && <ReleaseNotesMarkdown markdown={latest.release_notes} />}
        </div>
      )}

      {status?.capability === 'docker_manual' && status.manual_command && (
        <div className="pt-3 border-t border-border-subtle space-y-2">
          <div className="flex items-center justify-between gap-2 text-xs text-ink-secondary">
            <span>
              宿主机一键升级命令（或在 compose.yaml 挂载 /var/run/docker.sock 开启面板直更）：
            </span>
            <button type="button" onClick={onCopyCommand} className={btnSecondaryCls}>
              <Copy className="h-3 w-3" /> 复制命令
            </button>
          </div>
          <ScrollableRegion
            as="code"
            label="宿主机一键升级命令"
            className="block rounded-md border border-border-subtle bg-surface-card text-ink-primary px-3 py-2 text-[11px] font-mono overflow-x-auto"
          >
            {status.manual_command}
          </ScrollableRegion>
        </div>
      )}

      {status?.last_error && (
        <AlertBanner variant="danger" compact>
          最近一次检查/更新异常：{status.last_error}
        </AlertBanner>
      )}
    </div>
  );
}
