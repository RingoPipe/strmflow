import { Loader2 } from 'lucide-react';
import { MetaTag, StatusDotLabel, tableTdCls } from '../../UiPrimitives';
import { DriveAccountCell } from './DriveAccountCell';
import { formatCursorToken, getDriveTypeLabel, getWatchStatusLabel } from './driveListHelpers';
import type { DriveRowActionHandlers, DriveRowViewModel } from './driveListTypes';
import { DriveRowActions } from './DriveRowActions';
import { DriveSyncProgressCell } from './DriveSyncProgressCell';

export function DriveListRow({
  row,
  jobsFetchedAt,
  actions,
}: {
  row: DriveRowViewModel;
  jobsFetchedAt: number;
  actions: DriveRowActionHandlers;
}) {
  const { drive, hasWatch, activeJob, pendingJob, isBusy, busyLabel, progress, carrierMeta } = row;

  return (
    <tr
      className={`group/row transition-colors duration-100 ${
        isBusy ? 'sf-row-selected' : 'hover:bg-surface-subtle/55'
      }`}
    >
      <td className={`${tableTdCls} border-b-0 whitespace-nowrap`}>
        <div className="flex items-center gap-2">
          <span className="font-semibold text-ink-primary">{drive.drive_name}</span>
          <MetaTag>{getDriveTypeLabel(drive.is_team_drive)}</MetaTag>
          {isBusy && (
            <MetaTag className="text-ink-success">
              <Loader2 className="h-2.5 w-2.5 animate-spin" aria-hidden="true" />
              {busyLabel}
            </MetaTag>
          )}
        </div>
        <div className="mt-0.5 font-mono text-[11px] text-ink-muted">{drive.drive_id}</div>
      </td>
      <DriveAccountCell carrierMeta={carrierMeta} />
      <DriveSyncProgressCell
        totalNodes={drive.total_nodes}
        activeJob={activeJob}
        pendingJob={pendingJob}
        progress={progress}
        jobsFetchedAt={jobsFetchedAt}
      />
      <td className={`${tableTdCls} border-b-0`}>
        <div className="flex items-center gap-2">
          <StatusDotLabel
            tone={hasWatch ? 'good' : 'neutral'}
            pulse={hasWatch}
            label={getWatchStatusLabel(hasWatch)}
          />
          <span className="font-mono text-[11px] text-ink-muted">
            {formatCursorToken(drive.start_page_token)}
          </span>
        </div>
      </td>
      <td className={`${tableTdCls} border-b-0 text-xs text-ink-muted`}>
        <button
          type="button"
          onClick={() => actions.onEditDrive(drive)}
          className="hover:text-ink-primary hover:underline"
        >
          {drive.remark || '添加备注'}
        </button>
      </td>
      <DriveRowActions row={row} actions={actions} />
    </tr>
  );
}
