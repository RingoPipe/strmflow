import React from 'react';
import type { SaCleanupReport } from '../../../types/accounts';
import { CleanupStepRows } from '../../CleanupStageList';
import { PoolCleanupAccessTables } from './PoolCleanupAccessTables';
import { PoolCleanupReportHeader } from './PoolCleanupReportHeader';
import { PoolCleanupSaTables } from './PoolCleanupSaTables';

export function PoolCleanupDetailedReport({
  report,
  resultRef,
}: {
  report: SaCleanupReport;
  resultRef: React.RefObject<HTMLDivElement>;
}) {
  const isDone = !report.dry_run;
  const allCleanOk = isDone && report.errors.length === 0;

  return (
    <div
      ref={resultRef}
      className={`rounded-lg border overflow-hidden space-y-3 p-3.5 text-xs ${
        allCleanOk
          ? 'border-border-success bg-surface-success/70'
          : isDone
            ? 'border-border-warning bg-surface-warning/70'
            : 'border-border-default bg-surface-subtle/60'
      }`}
    >
      <PoolCleanupReportHeader report={report} isDone={isDone} allCleanOk={allCleanOk} />
      <PoolCleanupAccessTables
        driveItems={report.drive_items}
        orgGroupMembers={report.org_group_members}
      />
      <PoolCleanupSaTables gcpSas={report.gcp_sas} localSas={report.local_sas} />
      <CleanupStepRows steps={report.steps} errors={report.errors} />
    </div>
  );
}
