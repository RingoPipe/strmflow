import { memo, useId, useMemo } from 'react';
import { ArrowRight, ShieldCheck } from 'lucide-react';
import type { ModuleTabKey } from '../../../types/common';
import type { AppConfig } from '../../../types/config';
import type { OverviewResp } from '../../../types/dashboard';

export interface MountProbeWidgetProps {
  variant: string;
  config: AppConfig;
  failedMounts: OverviewResp['failed_mounts'];
  onNavigate: (tab: ModuleTabKey) => void;
}

export const MountProbeWidget = memo(function MountProbeWidget({
  variant,
  config,
  failedMounts,
  onNavigate,
}: MountProbeWidgetProps) {
  const headingId = useId();
  const mountChecks = useMemo(
    () => (Array.isArray(config.mount_checks) ? config.mount_checks : []),
    [config.mount_checks]
  );

  const failedById = useMemo(() => {
    const map = new Map<string, string>();
    if (Array.isArray(failedMounts)) {
      for (const m of failedMounts) {
        if (m?.rule_id) {
          map.set(m.rule_id, m.error || '探测失败');
        }
      }
    }
    return map;
  }, [failedMounts]);

  const serviceSummary = useMemo(() => {
    const rcloneCount = (config.rclone_targets ?? []).filter((t) => t?.enabled).length;
    const alistCount = (config.alist_targets ?? []).filter((t) => t?.enabled).length;
    const embyCount = (config.emby_servers ?? []).filter((s) => s?.enabled).length;
    const webhookCount = (config.outbound_webhooks ?? []).filter((w) => w?.enabled).length;
    return [
      { key: 'rclone', label: 'Rclone', count: rcloneCount },
      { key: 'alist', label: 'Alist', count: alistCount },
      { key: 'emby', label: 'Emby', count: embyCount },
      { key: 'webhook', label: 'Webhook', count: webhookCount },
    ];
  }, [config.alist_targets, config.emby_servers, config.outbound_webhooks, config.rclone_targets]);

  const failedCount = Array.isArray(failedMounts) ? failedMounts.length : 0;

  return (
    <section
      aria-labelledby={headingId}
      className="surface-card rounded-2xl border border-border-default overflow-hidden h-full flex flex-col"
    >
      <div className="px-4 py-3 border-b border-border-subtle flex items-center justify-between gap-2">
        <div className="flex items-center gap-2 min-w-0">
          <h2 id={headingId} className="text-[12.5px] font-medium text-ink-secondary truncate">
            挂载与服务探针
          </h2>
          <span
            className={`text-[11px] font-medium ${
              failedCount > 0 ? 'text-ink-danger' : 'text-ink-success'
            }`}
          >
            {failedCount > 0 ? `${failedCount} 项异常` : '全部正常'}
          </span>
        </div>
        <button
          type="button"
          onClick={() => onNavigate('storage')}
          className="inline-flex items-center gap-1 min-h-6 text-xs font-medium text-ink-secondary hover:text-ink-primary transition-colors"
        >
          <span>挂载配置</span>
          <ArrowRight className="h-3.5 w-3.5" aria-hidden="true" />
        </button>
      </div>

      <div className="p-3.5 flex-1 flex flex-col justify-between gap-3">
        {mountChecks.length === 0 ? (
          <div className="py-4 flex flex-col items-center justify-center text-center gap-1 text-xs">
            <ShieldCheck className="h-4 w-4 text-ink-muted" aria-hidden="true" />
            <span className="font-medium text-ink-primary">未配置本地挂载探测规则</span>
            <span className="text-[11px] text-ink-muted">可在存储挂载页添加防掉盘哨兵文件</span>
          </div>
        ) : variant === 'grid' ? (
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
            {mountChecks.slice(0, 6).map((rule) => {
              const err = failedById.get(rule.id);
              const isHealthy = !err;
              return (
                <button
                  key={rule.id}
                  type="button"
                  onClick={() => onNavigate('storage')}
                  className="rounded-xl border border-border-subtle bg-surface-subtle/50 hover:bg-surface-subtle px-3 py-2 text-left transition-colors"
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-xs font-medium text-ink-primary truncate">
                      {rule.name || rule.id}
                    </span>
                    <span
                      aria-hidden="true"
                      className={`h-1.5 w-1.5 rounded-full shrink-0 ${
                        isHealthy ? 'bg-surface-success-solid' : 'bg-surface-danger-solid'
                      }`}
                    />
                  </div>
                  <div className="mt-0.5 text-[11px] text-ink-muted truncate">
                    {isHealthy ? '挂载就绪' : err}
                  </div>
                </button>
              );
            })}
          </div>
        ) : (
          <ul className="space-y-1.5">
            {mountChecks.slice(0, 5).map((rule) => {
              const err = failedById.get(rule.id);
              const isHealthy = !err;
              return (
                <li
                  key={rule.id}
                  className="flex items-center justify-between gap-2 rounded-lg bg-surface-subtle/40 px-3 py-1.5 text-xs"
                >
                  <span className="min-w-0 flex items-center gap-2">
                    <span
                      aria-hidden="true"
                      className={`h-1.5 w-1.5 rounded-full shrink-0 ${
                        isHealthy ? 'bg-surface-success-solid' : 'bg-surface-danger-solid'
                      }`}
                    />
                    <span className="font-medium text-ink-primary truncate">
                      {rule.name || rule.id}
                    </span>
                  </span>
                  <span
                    className={`shrink-0 text-[11px] ${
                      isHealthy ? 'text-ink-muted' : 'text-ink-danger'
                    }`}
                  >
                    {isHealthy ? '正常' : '掉盘'}
                  </span>
                </li>
              );
            })}
          </ul>
        )}

        <div className="pt-2.5 border-t border-border-subtle grid grid-cols-4 gap-1.5 text-center">
          {serviceSummary.map((srv) => (
            <div key={srv.key} className="rounded-lg bg-surface-subtle/50 py-1.5 px-1">
              <div className="text-[10.5px] text-ink-muted truncate">{srv.label}</div>
              <div className="font-mono text-xs font-semibold text-ink-primary tabular-nums">
                {srv.count}
              </div>
            </div>
          ))}
        </div>
      </div>
    </section>
  );
});
