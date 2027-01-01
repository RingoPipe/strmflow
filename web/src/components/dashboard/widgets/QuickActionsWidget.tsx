import { memo, useId } from 'react';
import { FolderTree, RefreshCw, ScrollText, ShieldAlert, Shuffle } from 'lucide-react';
import type { ModuleTabKey } from '../../../types/common';
import { useSyncAllIncremental } from '../../tasks-panel/useSyncAllIncremental';
import { toSafeNonNegativeInt } from '../dashboardHelpers';

export interface QuickActionsWidgetProps {
  variant: string;
  pendingApprovals: number;
  onOpenApprovalsModal?: () => void;
  onNavigate: (tab: ModuleTabKey) => void;
}

export const QuickActionsWidget = memo(function QuickActionsWidget({
  variant,
  pendingApprovals,
  onOpenApprovalsModal,
  onNavigate,
}: QuickActionsWidgetProps) {
  const headingId = useId();
  const { syncingAll, handleSyncAllIncremental } = useSyncAllIncremental();
  const safeApprovals = toSafeNonNegativeInt(pendingApprovals);

  const actions = [
    {
      key: 'sync-all',
      label: syncingAll ? '同步触发中…' : '全盘增量同步',
      sub: '拉取变更并刷新 STRM',
      icon: RefreshCw,
      accent: true,
      disabled: syncingAll,
      onClick: () => void handleSyncAllIncremental(),
    },
    {
      key: 'approvals',
      label: safeApprovals > 0 ? `待办审批 (${safeApprovals})` : '待办审批',
      sub: safeApprovals > 0 ? '处理熔断或超大元数据' : '当前无待审批批次',
      icon: ShieldAlert,
      accent: false,
      disabled: false,
      onClick: () => {
        if (onOpenApprovalsModal) {
          onOpenApprovalsModal();
        } else {
          onNavigate('records');
        }
      },
    },
    {
      key: 'migrate',
      label: '媒体迁移整理',
      sub: '重命名与目录编排',
      icon: Shuffle,
      accent: false,
      disabled: false,
      onClick: () => onNavigate('media-migrate'),
    },
    {
      key: 'files',
      label: '本地文件管理',
      sub: '浏览 STRM 与元数据',
      icon: FolderTree,
      accent: false,
      disabled: false,
      onClick: () => onNavigate('files'),
    },
    {
      key: 'logs',
      label: '实时系统日志',
      sub: '排查同步与通道事件',
      icon: ScrollText,
      accent: false,
      disabled: false,
      onClick: () => onNavigate('logs'),
    },
  ];

  return (
    <section
      aria-labelledby={headingId}
      className="surface-card rounded-2xl border border-border-default overflow-hidden h-full flex flex-col"
    >
      <div className="px-4 py-3 border-b border-border-subtle flex items-center justify-between gap-2">
        <h2 id={headingId} className="text-[12.5px] font-medium text-ink-secondary">
          快捷运维入口
        </h2>
        <span className="text-[11px] text-ink-muted">高频直达</span>
      </div>

      {variant === 'inline' ? (
        <div className="p-3.5 flex flex-wrap items-center gap-2 flex-1 content-center">
          {actions.map((item) => {
            const Icon = item.icon;
            return (
              <button
                key={item.key}
                type="button"
                disabled={item.disabled}
                onClick={item.onClick}
                className={`inline-flex items-center gap-1.5 rounded-lg border px-3 py-2 max-lg:min-h-[44px] text-xs font-medium transition-colors disabled:opacity-50 ${
                  item.accent
                    ? 'border-border-success bg-surface-success text-ink-success hover:bg-surface-success-hover'
                    : 'border-control-border bg-surface-card text-ink-primary hover:bg-surface-subtle hover:border-control-border-hover'
                }`}
              >
                <Icon
                  className={`h-3.5 w-3.5 shrink-0 ${
                    item.key === 'sync-all' && syncingAll ? 'animate-spin' : ''
                  }`}
                  aria-hidden="true"
                />
                <span>{item.label}</span>
              </button>
            );
          })}
        </div>
      ) : (
        <div className="p-3.5 sf-quickops-grid flex-1 content-start">
          {actions.slice(0, 4).map((item) => {
            const Icon = item.icon;
            return (
              <button
                key={item.key}
                type="button"
                disabled={item.disabled}
                onClick={item.onClick}
                className={`rounded-xl border p-3 text-left transition-colors disabled:opacity-50 flex items-start gap-2.5 ${
                  item.accent
                    ? 'border-border-success bg-surface-success/60 hover:bg-surface-success text-ink-primary'
                    : 'border-border-subtle bg-surface-subtle/40 hover:bg-surface-subtle hover:border-border-strong text-ink-primary'
                }`}
              >
                <span
                  className={`inline-flex h-7 w-7 shrink-0 items-center justify-center rounded-lg border ${
                    item.accent
                      ? 'border-border-success bg-surface-card text-ink-success'
                      : 'border-border-default bg-surface-card text-ink-secondary'
                  }`}
                >
                  <Icon
                    className={`h-3.5 w-3.5 ${
                      item.key === 'sync-all' && syncingAll ? 'animate-spin' : ''
                    }`}
                    aria-hidden="true"
                  />
                </span>
                <span className="min-w-0">
                  <span className="block text-xs font-medium text-ink-primary truncate">
                    {item.label}
                  </span>
                  <span className="mt-0.5 block text-[11px] text-ink-muted truncate">
                    {item.sub}
                  </span>
                </span>
              </button>
            );
          })}
        </div>
      )}
    </section>
  );
});
