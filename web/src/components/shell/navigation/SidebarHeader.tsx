import { memo, useEffect, useRef, useState } from 'react';
import * as Dialog from '@radix-ui/react-dialog';
import { X } from 'lucide-react';
import { authApi } from '../../../api/auth';
import type { ModuleTabKey } from '../../../types/common';
import type { UpdateStatusSnapshot } from '../../../types/config';
import { BrandLogo } from '../BrandLogo';

const SidebarVersionBadge = memo(function SidebarVersionBadge({
  onOpenUpdateSettings,
}: {
  onOpenUpdateSettings: () => void;
}) {
  const [status, setStatus] = useState<UpdateStatusSnapshot | null>(null);

  useEffect(() => {
    let active = true;
    const controller = new AbortController();
    authApi
      .getUpdateStatus({ signal: controller.signal })
      .then((snap) => {
        if (active) setStatus(snap);
      })
      .catch(() => {
        // Ignore transient or unmocked update-status errors in background probe.
      });
    return () => {
      active = false;
      controller.abort();
    };
  }, []);

  const versionLabel = `v${status?.current_version ?? '0.3.3'}`;
  const hasUpdate = Boolean(status?.latest?.has_update);

  return (
    <button
      type="button"
      onClick={onOpenUpdateSettings}
      title={
        hasUpdate && status?.latest
          ? `发现新版本 ${status.latest.latest_version}，点击前往版本与系统更新`
          : '查看版本与系统更新'
      }
      className="relative inline-flex items-center gap-1.5 rounded-md bg-black/[0.045] dark:bg-white/[0.06] min-h-6 px-2 py-1 font-mono text-[11px] leading-tight text-ink-secondary hover:bg-black/[0.08] dark:hover:bg-white/[0.1] hover:text-ink-primary transition-colors"
    >
      <span>{versionLabel}</span>
      {hasUpdate && (
        <span
          role="img"
          aria-label="有可用更新"
          className="h-1.5 w-1.5 rounded-full bg-indicator-good ring-2 ring-indicator-good/30"
        />
      )}
    </button>
  );
});

export interface SidebarHeaderProps {
  onNavigate: (tab: ModuleTabKey) => void;
  onSelectTab?: () => void;
}

export const SidebarHeader = memo(function SidebarHeader({
  onNavigate,
  onSelectTab,
}: SidebarHeaderProps) {
  const openSettingsTimerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (openSettingsTimerRef.current !== null) {
        window.clearTimeout(openSettingsTimerRef.current);
        openSettingsTimerRef.current = null;
      }
    };
  }, []);

  return (
    <div className="h-[50px] shrink-0 px-4 border-b border-border-subtle flex items-center justify-between">
      <div className="flex items-center gap-2.5">
        <BrandLogo className="h-7 w-7" />
        <span className="text-[14.5px] font-semibold leading-none tracking-[-0.02em] text-ink-primary">
          StrmFlow
        </span>
      </div>
      <div className="flex items-center gap-2">
        <SidebarVersionBadge
          onOpenUpdateSettings={() => {
            onNavigate('settings');
            if (openSettingsTimerRef.current !== null) {
              window.clearTimeout(openSettingsTimerRef.current);
            }
            openSettingsTimerRef.current = window.setTimeout(() => {
              openSettingsTimerRef.current = null;
              window.dispatchEvent(
                new CustomEvent('strmflow:open-settings-section', { detail: 'update' })
              );
            }, 0);
            onSelectTab?.();
          }}
        />
        {onSelectTab && (
          <Dialog.Close asChild>
            <button
              type="button"
              aria-label="关闭导航菜单"
              className="inline-flex items-center justify-center h-11 w-11 lg:h-7 lg:w-7 rounded-lg text-ink-muted hover:bg-black/[0.05] dark:hover:bg-white/[0.08] hover:text-ink-primary active:scale-95 transition-colors duration-150"
            >
              <X className="h-4 w-4" aria-hidden="true" />
            </button>
          </Dialog.Close>
        )}
      </div>
    </div>
  );
});
