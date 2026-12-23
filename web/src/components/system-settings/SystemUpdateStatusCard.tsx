import type { UpdateStatusSnapshot } from '../../types/config';
import { AlertBanner } from '../ui/AlertBanner';
import { SystemUpdateHeader } from './system-update-status/SystemUpdateHeader';
import { SystemUpdateManualCommand } from './system-update-status/SystemUpdateManualCommand';
import { SystemUpdateReleasePanel } from './system-update-status/SystemUpdateReleasePanel';
import { SystemUpdateStatusBanners } from './system-update-status/SystemUpdateStatusBanners';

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
      <SystemUpdateHeader
        status={status}
        loading={loading}
        checking={checking}
        applying={applying}
        restarting={restarting}
        hasUpdate={hasUpdate}
        onCheck={onCheck}
        onApply={onApply}
      />

      <SystemUpdateStatusBanners
        restarting={restarting}
        composeDriftWarning={status?.compose_drift_warning}
        pinnedTagWarning={status?.pinned_tag_warning}
        confirmDrift={confirmDrift}
        applying={applying}
        onApply={onApply}
        onCancelDrift={onCancelDrift}
      />

      {latest && <SystemUpdateReleasePanel latest={latest} />}

      {status?.capability === 'docker_manual' && status.manual_command && (
        <SystemUpdateManualCommand
          manualCommand={status.manual_command}
          onCopyCommand={onCopyCommand}
        />
      )}

      {status?.last_error && (
        <AlertBanner variant="danger" compact>
          最近一次检查/更新异常：{status.last_error}
        </AlertBanner>
      )}
    </div>
  );
}
