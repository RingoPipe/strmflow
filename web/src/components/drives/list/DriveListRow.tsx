import { Loader2 } from 'lucide-react';
import { isOpenListDrive } from '../../../types/drives';
import { MetaTag, StatusDotLabel } from '../../ui/PrecisionPrimitives';
import { tableTdCls } from '../../ui/styles';
import { DriveAccountCell } from './DriveAccountCell';
import { toSafeNonNegativeInt } from '../driveHelpers';
import { formatCursorToken, getDriveTypeLabel, getWatchStatusLabel } from './driveListHelpers';
import type { DriveRowActionHandlers, DriveRowViewModel } from './driveListTypes';
import { DriveRowActionButtons, DriveRowActions } from './DriveRowActions';
import { DriveSyncProgressCell, DriveSyncProgressContent } from './DriveSyncProgressCell';

export function DriveMobileCard({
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
    <div
      className={`p-3.5 space-y-2.5 ${isBusy ? 'sf-row-selected' : ''}`}
      data-testid={`drive-mobile-card-${drive.drive_id}`}
    >
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="min-w-[150px] flex-1">
          <div className="flex flex-wrap items-center gap-1.5">
            <span className="font-semibold text-sm text-ink-primary break-words">
              {drive.drive_name}
            </span>
            <MetaTag>{getDriveTypeLabel(drive.is_team_drive, drive.provider_type)}</MetaTag>
            {isBusy && (
              <MetaTag className="text-ink-success">
                <Loader2 className="h-2.5 w-2.5 animate-spin" aria-hidden="true" />
                {busyLabel}
              </MetaTag>
            )}
          </div>
          <div className="mt-0.5 font-mono text-[11px] text-ink-muted break-all">
            {drive.drive_id}
          </div>
        </div>
        <div className="ml-auto shrink-0">
          <DriveRowActionButtons row={row} actions={actions} />
        </div>
      </div>

      {(activeJob || pendingJob) && (
        <div className="rounded-lg bg-surface-subtle/50 border border-border-subtle px-2.5 py-2 text-xs">
          <DriveSyncProgressContent
            totalNodes={drive.total_nodes}
            activeJob={activeJob}
            pendingJob={pendingJob}
            progress={progress}
            jobsFetchedAt={jobsFetchedAt}
          />
        </div>
      )}

      <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5 text-xs text-ink-secondary">
        <StatusDotLabel
          tone={hasWatch ? 'good' : 'neutral'}
          pulse={hasWatch}
          label={isOpenListDrive(drive) ? 'OpenList 轮询/手动' : getWatchStatusLabel(hasWatch)}
        />
        <span className="font-mono tabular-nums text-ink-primary">
          {toSafeNonNegativeInt(drive.total_nodes).toLocaleString()} 节点
        </span>
        {!isOpenListDrive(drive) && (
          <span className="font-mono text-[11px] text-ink-muted">
            游标 {formatCursorToken(drive.start_page_token)}
          </span>
        )}
        {carrierMeta.accountName && (
          <span className="text-ink-muted truncate max-w-full">{carrierMeta.accountName}</span>
        )}
        {carrierMeta.watchAccountName && (
          <MetaTag title="专用 Webhook / 增量通知监听账号">
            Push：{carrierMeta.watchAccountName}
          </MetaTag>
        )}
        {carrierMeta.carrierBadge && (
          <MetaTag title={carrierMeta.carrierBadge.title}>{carrierMeta.carrierBadge.label}</MetaTag>
        )}
      </div>

      {drive.remark && (
        <button
          type="button"
          onClick={() => actions.onEditDrive(drive)}
          className="text-xs text-ink-muted hover:text-ink-primary underline-offset-2 hover:underline text-left"
        >
          备注：{drive.remark}
        </button>
      )}
    </div>
  );
}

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
          <MetaTag>{getDriveTypeLabel(drive.is_team_drive, drive.provider_type)}</MetaTag>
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
            label={isOpenListDrive(drive) ? 'OpenList 轮询/手动' : getWatchStatusLabel(hasWatch)}
          />
          {!isOpenListDrive(drive) && (
            <span className="font-mono text-[11px] text-ink-muted">
              {formatCursorToken(drive.start_page_token)}
            </span>
          )}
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
