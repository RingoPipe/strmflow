import { Loader2 } from 'lucide-react';
import { StatusDot, tableTdCls } from '../../UiPrimitives';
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
      className={`group/row transition-colors ${
        isBusy
          ? 'bg-blue-50/40 dark:bg-blue-950/20 hover:bg-blue-50/70 dark:hover:bg-blue-950/30'
          : 'hover:bg-slate-50 dark:hover:bg-zinc-800'
      }`}
    >
      <td className={`${tableTdCls} whitespace-nowrap`}>
        <div className="flex items-center gap-2">
          <span className="font-semibold text-slate-900 dark:text-zinc-100">
            {drive.drive_name}
          </span>
          <span className="rounded bg-slate-100 dark:bg-zinc-800 px-1.5 py-0.5 text-[11px] text-ink-muted">
            {getDriveTypeLabel(drive.is_team_drive)}
          </span>
          {isBusy && (
            <span className="inline-flex items-center gap-1 rounded bg-blue-100 dark:bg-blue-900/70 px-1.5 py-0.5 text-[10px] font-medium text-blue-700 dark:text-blue-200">
              <Loader2 className="h-2.5 w-2.5 animate-spin" />
              {busyLabel}
            </span>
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
      <td className={tableTdCls}>
        <div className="flex items-center gap-2">
          <StatusDot on={hasWatch} label={getWatchStatusLabel(hasWatch)} />
          <span className="font-mono text-[11px] text-ink-muted">
            {formatCursorToken(drive.start_page_token)}
          </span>
        </div>
      </td>
      <td className={`${tableTdCls} text-xs text-ink-muted`}>
        <button
          type="button"
          onClick={() => actions.onEditDrive(drive)}
          className="hover:text-blue-600 hover:underline"
        >
          {drive.remark || '添加备注'}
        </button>
      </td>
      <DriveRowActions row={row} actions={actions} />
    </tr>
  );
}
