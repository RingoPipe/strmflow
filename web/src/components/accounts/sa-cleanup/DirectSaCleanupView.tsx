import { CleanupStageList } from '../../CleanupStageList';
import { selectCls } from '../../ui/styles';
import { DirectDriveRevokeStage } from './DirectDriveRevokeStage';
import { DirectGroupCleanupStage } from './DirectGroupCleanupStage';
import { DirectSaCleanupReport } from './DirectSaCleanupReport';
import { DirectSaExecutionProgress } from './DirectSaExecutionProgress';
import { DirectSaTargetSummary } from './DirectSaTargetSummary';
import type { SaCleanupController } from './useSaCleanupState';

export function DirectSaCleanupView({ ctrl }: { ctrl: SaCleanupController }) {
  const {
    selectedSas,
    oauthAccounts,
    sharedDrives,
    affectedPools,
    revokeDrive,
    setRevokeDrive,
    driveAdminId,
    setDriveAdminId,
    selectedDriveIds,
    setSelectedDriveIds,
    removeOrgMembers,
    setRemoveOrgMembers,
    groupEmail,
    setGroupEmail,
    orgGroupAdminId,
    setOrgGroupAdminId,
    freeGroups,
    freeGroupsError,
    deleteGcpSas,
    setDeleteGcpSas,
    gcpAccountId,
    setGcpAccountId,
    deleteLocalSas,
    setDeleteLocalSas,
    busy,
    report,
    setReport,
    activeJob,
    isFreeGroupEmailInput,
    saEmailsText,
  } = ctrl;

  const resetReport = () => setReport(null);

  return (
    <div className="space-y-3 text-xs">
      <DirectSaTargetSummary
        selectedSas={selectedSas}
        affectedPools={affectedPools}
        saEmailsText={saEmailsText}
      />

      <CleanupStageList
        stages={[
          {
            id: 'stage-1',
            title: '收回共享盘直加权限',
            description: '仅收回所选 SA 的个人直加记录，不会把任何群组踢出共享盘。',
            checked: revokeDrive,
            onToggle: (checked) => {
              setRevokeDrive(checked);
              resetReport();
            },
            children: revokeDrive ? (
              <DirectDriveRevokeStage
                oauthAccounts={oauthAccounts}
                sharedDrives={sharedDrives}
                driveAdminId={driveAdminId}
                selectedDriveIds={selectedDriveIds}
                onDriveAdminChange={setDriveAdminId}
                onSelectedDriveIdsChange={setSelectedDriveIds}
                onResetReport={resetReport}
              />
            ) : undefined,
          },
          {
            id: 'stage-2',
            title: '从群组移出所选 SA',
            description:
              '域名组织群组支持 API 自动移出；免费 @googlegroups.com 群组提供直达管理页手动勾选移除。',
            checked: removeOrgMembers,
            onToggle: (checked) => {
              setRemoveOrgMembers(checked);
              resetReport();
            },
            children: removeOrgMembers ? (
              <DirectGroupCleanupStage
                oauthAccounts={oauthAccounts}
                groupEmail={groupEmail}
                orgGroupAdminId={orgGroupAdminId}
                freeGroups={freeGroups}
                freeGroupsError={freeGroupsError}
                isFreeGroupEmailInput={isFreeGroupEmailInput}
                onGroupEmailChange={setGroupEmail}
                onOrgGroupAdminChange={setOrgGroupAdminId}
                onResetReport={resetReport}
              />
            ) : undefined,
          },
          {
            id: 'stage-3',
            title: '删除 GCP 云端 SA（保留项目）',
            description: `仅永久删除所选的 ${selectedSas.length} 个云端 Service Account，不影响 GCP 项目与其他 SA。`,
            checked: deleteGcpSas,
            onToggle: (checked) => {
              setDeleteGcpSas(checked);
              resetReport();
            },
            children: deleteGcpSas ? (
              <select
                aria-label="GCP 建号账号"
                value={gcpAccountId}
                onChange={(e) => {
                  setGcpAccountId(e.target.value);
                  resetReport();
                }}
                className={`${selectCls} lg:h-8 text-xs`}
              >
                <option value="">-- 选择带 cloud-platform 权限的 GCP 建号账号 --</option>
                {oauthAccounts.map((a) => (
                  <option key={a.id} value={a.id}>
                    {a.name} ({a.email})
                  </option>
                ))}
              </select>
            ) : undefined,
          },
          {
            id: 'stage-4',
            title: '删除本地 SA 并自动移出所有所属号池',
            description: '删除本地凭证与角色缓存并移出号池，保护主账号与 Watch 账号，不删号池。',
            checked: deleteLocalSas,
            onToggle: (checked) => {
              setDeleteLocalSas(checked);
              resetReport();
            },
          },
        ]}
      />

      {busy === 'execute' && <DirectSaExecutionProgress activeJob={activeJob} />}

      {report && <DirectSaCleanupReport report={report} />}
    </div>
  );
}
