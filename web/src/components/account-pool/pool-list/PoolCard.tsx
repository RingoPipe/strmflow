import { useId, useMemo } from 'react';
import type { AccountPool } from '../../../types/accounts';
import { Panel } from '../../ui/Layout';
import type { AccountPoolsController } from '../useAccountPools';
import { PoolCardActions } from './PoolCardActions';
import { PoolCardTitle } from './PoolCardTitle';
import {
  computeRoleBreakdown,
  countHealthyMembers,
  resolvePoolDrives,
  resolvePoolMembers,
} from './poolListHelpers';
import { PoolMemberTable } from './PoolMemberTable';
import { PoolRoleSummaryBar } from './PoolRoleSummaryBar';
import { PoolTestReportBanner } from './PoolTestReportBanner';

interface PoolCardProps {
  pool: AccountPool;
  ctrl: AccountPoolsController;
}

export function PoolCard({ pool, ctrl }: PoolCardProps) {
  const {
    drives,
    healthMap,
    roleMap,
    accountMap,
    testingPoolId,
    setAuditingPool,
    probingRolesPoolId,
    resettingPoolId,
    selectedRoleDriveByPool,
    setSelectedRoleDriveByPool,
    collapsedPools,
    togglePoolCollapsed,
    loadingCopyPoolId,
    setEditingPool,
    setDeletingPool,
    setDeletePoolIncludeLocalSas,
    handleOpenCopyEmails,
    handleOpenAuthModal,
    testReports,
    handleTestPool,
    handleResetPoolHealth,
    handleProbePoolRoles,
  } = ctrl;

  const members = resolvePoolMembers(pool, accountMap);
  const report = testReports[pool.id];
  const {
    boundDrives,
    selectableDrives,
    activeRoleDriveId,
    activeRoleDrive,
    maxBoundNodes,
    poolRec,
  } = resolvePoolDrives(pool, drives, selectedRoleDriveByPool[pool.id]);
  const healthyCount = countHealthyMembers(members, healthMap, activeRoleDriveId);
  const driveNamesById = useMemo(
    () => new Map(drives.map((d) => [d.drive_id, d.drive_name])),
    [drives]
  );
  const roleBreakdown = computeRoleBreakdown(members, activeRoleDriveId, roleMap);
  const bodyId = useId();
  const isCollapsed = Boolean(collapsedPools[pool.id]);

  return (
    <Panel
      noPad
      headingLevel="h3"
      collapsed={isCollapsed}
      title={
        <PoolCardTitle
          pool={pool}
          isCollapsed={isCollapsed}
          bodyId={bodyId}
          healthyCount={healthyCount}
          memberCount={members.length}
          boundDrivesCount={boundDrives.length}
          maxBoundNodes={maxBoundNodes}
          poolRec={poolRec}
          onToggleCollapsed={togglePoolCollapsed}
        />
      }
      right={
        <PoolCardActions
          pool={pool}
          memberCount={members.length}
          drivesCount={drives.length}
          probingRoles={probingRolesPoolId === pool.id}
          loadingCopy={loadingCopyPoolId === pool.id}
          testing={testingPoolId === pool.id}
          resettingHealth={resettingPoolId === pool.id}
          onProbeRoles={handleProbePoolRoles}
          onOpenAuthModal={handleOpenAuthModal}
          onOpenCopyEmails={handleOpenCopyEmails}
          onTestPool={handleTestPool}
          onAuditPool={setAuditingPool}
          onResetHealth={handleResetPoolHealth}
          onEditPool={setEditingPool}
          onDeletePool={(target) => {
            setDeletingPool(target);
            setDeletePoolIncludeLocalSas(false);
          }}
        />
      }
    >
      <div id={bodyId}>
        {selectableDrives.length > 0 && members.length > 0 && (
          <PoolRoleSummaryBar
            selectableDrives={selectableDrives}
            activeRoleDriveId={activeRoleDriveId}
            activeRoleDrive={activeRoleDrive}
            roleBreakdown={roleBreakdown}
            onSelectDrive={(driveId) =>
              setSelectedRoleDriveByPool((prev) => ({
                ...prev,
                [pool.id]: driveId,
              }))
            }
          />
        )}

        {report && <PoolTestReportBanner report={report} />}

        <PoolMemberTable
          members={members}
          activeRoleDriveId={activeRoleDriveId}
          activeRoleDrive={activeRoleDrive}
          driveNamesById={driveNamesById}
          healthMap={healthMap}
          roleMap={roleMap}
        />
      </div>
    </Panel>
  );
}
