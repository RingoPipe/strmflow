import type { AccountPool, GoogleAccount } from '../../../types/accounts';
import { formatNodeScale } from '../../../utils/format';
import { resolveCarrierSummary } from '../../../utils/streamCalibration';
import { StreamPolicyField } from '../../stream-policy/StreamPolicyFieldView';
import type { EditDriveDraft } from './editDriveForm';

interface EditDriveStreamPolicySectionProps {
  editDrive: EditDriveDraft;
  accounts: GoogleAccount[];
  pools: AccountPool[];
  busy: boolean;
  onChange: (next: EditDriveDraft) => void;
  onContinueCalibrate: () => Promise<void>;
  onRecalibrate: () => Promise<void>;
}

export function EditDriveStreamPolicySection({
  editDrive,
  accounts,
  pools,
  busy,
  onChange,
  onContinueCalibrate,
  onRecalibrate,
}: EditDriveStreamPolicySectionProps) {
  if (!editDrive.original.is_team_drive || editDrive.original.drive_id === 'root') {
    return null;
  }

  return (
    <StreamPolicyField
      mode="tree_pull"
      label="目录树拉取流策略"
      tip="按载体设定流上限，支持自动探顶或手动流数"
      carrier={resolveCarrierSummary(editDrive.pool_id, editDrive.account_id, pools, accounts)}
      concurrencyMode={editDrive.pull_concurrency_mode}
      concurrency={editDrive.pull_concurrency || 0}
      streamCap={editDrive.pull_stream_cap || 0}
      calibratedAt={editDrive.original.pull_calibrated_at}
      totalNodesLabel={
        editDrive.original.total_nodes ? formatNodeScale(editDrive.original.total_nodes) : undefined
      }
      busy={busy}
      onModeChange={(nextMode, recommendedManual) => {
        if (nextMode === 'auto') {
          onChange({
            ...editDrive,
            pull_concurrency_mode: 'auto',
            pull_concurrency:
              editDrive.original.pull_concurrency_mode === 'manual'
                ? 0
                : editDrive.original.pull_concurrency || 0,
          });
        } else {
          onChange({
            ...editDrive,
            pull_concurrency_mode: 'manual',
            pull_concurrency: recommendedManual,
          });
        }
      }}
      onConcurrencyChange={(next) =>
        onChange({
          ...editDrive,
          pull_concurrency: next,
        })
      }
      onStreamCapChange={(next) =>
        onChange({
          ...editDrive,
          pull_stream_cap: next,
        })
      }
      onResetLock={() =>
        onChange({
          ...editDrive,
          pull_concurrency: 0,
        })
      }
      onContinueCalibrate={onContinueCalibrate}
      onRecalibrate={onRecalibrate}
    />
  );
}
