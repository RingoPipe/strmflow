import { CleanupStageList } from '../../CleanupStageList';
import { PoolCleanupActionsBar } from './PoolCleanupActionsBar';
import { PoolCleanupDetailedReport } from './PoolCleanupDetailedReport';
import { PoolCleanupProgressPanel } from './PoolCleanupProgressPanel';
import { PoolDriveRevokeStage } from './PoolDriveRevokeStage';
import { PoolGcpCleanupStage } from './PoolGcpCleanupStage';
import { PoolGroupCleanupStage } from './PoolGroupCleanupStage';
import { PoolLocalCleanupStage } from './PoolLocalCleanupStage';
import type { SaCleanupController } from './useSaCleanupState';

export function PoolCleanupView({ ctrl }: { ctrl: SaCleanupController }) {
  const {
    oauthAccounts,
    sharedDrives,
    revokeDrive,
    setRevokeDrive,
    driveAdminId,
    setDriveAdminId,
    selectedDriveIds,
    setSelectedDriveIds,
    removeOrgMembers,
    setRemoveOrgMembers,
    deleteOrgGroup,
    setDeleteOrgGroup,
    groupEmail,
    setGroupEmail,
    orgGroupAdminId,
    handleOrgGroupAdminChange,
    orgGroups,
    loadingOrgGroups,
    deleteGcpSas,
    setDeleteGcpSas,
    gcpAccountId,
    setGcpAccountId,
    deleteLocalSas,
    setDeleteLocalSas,
    deletePool,
    setDeletePool,
    busy,
    report,
    setReport,
    resultRef,
    activeJob,
    elapsedSec,
    isFreeGroupEmailInput,
    freeGroupManageUrl,
    fieldErrors,
    handleLoadOrgGroups,
    handlePreview,
    handleConfirmPoolExecute,
  } = ctrl;

  const resetReport = () => setReport(null);

  return (
    <div className="space-y-3">
      <p className="text-xs text-ink-muted">
        需先执行 Dry-Run 预览核对清单，不删个人管理员或 GCP 项目。
      </p>

      <CleanupStageList
        stages={[
          {
            id: 'stage-1',
            title: '收回共享盘权限（直加 SA、域名群组与免费群组）',
            badge: 'Drive API · 免人机',
            checked: revokeDrive,
            onToggle: (checked) => {
              setRevokeDrive(checked);
              resetReport();
            },
            children: revokeDrive ? (
              <PoolDriveRevokeStage
                oauthAccounts={oauthAccounts}
                sharedDrives={sharedDrives}
                driveAdminId={driveAdminId}
                selectedDriveIds={selectedDriveIds}
                driveAdminError={fieldErrors.driveAdminId}
                selectedDriveIdsError={fieldErrors.selectedDriveIds}
                onDriveAdminChange={setDriveAdminId}
                onSelectedDriveIdsChange={setSelectedDriveIds}
                onResetReport={resetReport}
              />
            ) : undefined,
          },
          {
            id: 'stage-2',
            title: '群组清理（可选填关联群组邮箱）',
            children: (
              <PoolGroupCleanupStage
                oauthAccounts={oauthAccounts}
                orgGroupAdminId={orgGroupAdminId}
                orgGroups={orgGroups}
                loadingOrgGroups={loadingOrgGroups}
                groupEmail={groupEmail}
                isFreeGroupEmailInput={isFreeGroupEmailInput}
                freeGroupManageUrl={freeGroupManageUrl}
                removeOrgMembers={removeOrgMembers}
                deleteOrgGroup={deleteOrgGroup}
                orgGroupAdminError={fieldErrors.orgGroupAdminId}
                groupEmailError={fieldErrors.groupEmail}
                onOrgGroupAdminChange={handleOrgGroupAdminChange}
                onLoadOrgGroups={handleLoadOrgGroups}
                onGroupEmailChange={setGroupEmail}
                onRemoveOrgMembersChange={setRemoveOrgMembers}
                onDeleteOrgGroupChange={setDeleteOrgGroup}
                onResetReport={resetReport}
              />
            ),
          },
          {
            id: 'stage-3',
            title: '删除 GCP 云端 Service Account（保留 GCP 项目本身）',
            badge: 'IAM API · 仅删用户自建 SA',
            checked: deleteGcpSas,
            onToggle: (checked) => {
              setDeleteGcpSas(checked);
              resetReport();
            },
            children: deleteGcpSas ? (
              <PoolGcpCleanupStage
                oauthAccounts={oauthAccounts}
                gcpAccountId={gcpAccountId}
                gcpAccountError={fieldErrors.gcpAccountId}
                onGcpAccountChange={setGcpAccountId}
                onResetReport={resetReport}
              />
            ) : undefined,
          },
          {
            id: 'stage-4',
            title: 'StrmFlow 本地记录清理（可选）',
            children: (
              <PoolLocalCleanupStage
                deleteLocalSas={deleteLocalSas}
                deletePool={deletePool}
                onDeleteLocalSasChange={setDeleteLocalSas}
                onDeletePoolChange={setDeletePool}
                onResetReport={resetReport}
              />
            ),
          },
        ]}
      />

      <PoolCleanupActionsBar
        busy={busy}
        elapsedSec={elapsedSec}
        report={report}
        onPreview={handlePreview}
        onConfirmExecute={handleConfirmPoolExecute}
      />

      {busy && (
        <PoolCleanupProgressPanel busy={busy} elapsedSec={elapsedSec} activeJob={activeJob} />
      )}

      {report && <PoolCleanupDetailedReport report={report} resultRef={resultRef} />}
    </div>
  );
}
