import { Suspense, lazy } from 'react';
import {
  ChevronsDownUp,
  ChevronsUpDown,
  Plus,
  RefreshCw,
} from 'lucide-react';
import type {
  AccountDriveRole,
  AccountHealthSnapshot,
  AccountPool,
  ActiveJob,
  DriveRecord,
  GoogleAccount,
} from '../types';
import { Toolbar, btnPrimaryCls, btnSecondaryCls } from './UiPrimitives';
import { PoolListSection } from './account-pool/PoolListSection';
import { useAccountPools } from './account-pool/useAccountPools';
import { PoolDeleteModal } from './accounts/modals/PoolDeleteModal';
import {
  PoolCopySaEmailsModal,
  PoolEditorModal,
} from './accounts/modals/PoolEditorModal';

const PoolAuthAndCleanupModal = lazy(() =>
  import('./accounts/modals/PoolAuthAndCleanupModal').then((m) => ({
    default: m.PoolAuthAndCleanupModal,
  }))
);
const InvalidAccountAuditModal = lazy(() =>
  import('./AccountMaintenanceModals').then((m) => ({
    default: m.InvalidAccountAuditModal,
  }))
);

export {
  DriveRoleBadge,
  HealthBadge,
  POOL_SCALE_PRESETS,
  driveRoleMeta,
  formatNodeScale,
  recommendPoolSizing,
  strategyLabel,
} from './account-pool/poolScalePresets';
export type { PoolScalePreset } from './account-pool/poolScalePresets';

export function AccountPoolTab({
  accounts,
  pools,
  healthList,
  driveRoles = [],
  drives = [],
  activeJobs = [],
  onTriggerJobPoll,
  onRefreshAll,
  notify,
}: {
  accounts: GoogleAccount[];
  pools: AccountPool[];
  healthList: AccountHealthSnapshot[];
  driveRoles?: AccountDriveRole[];
  drives?: DriveRecord[];
  activeJobs?: ActiveJob[];
  onTriggerJobPoll?: () => void;
  onRefreshAll: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  const ctrl = useAccountPools({
    accounts,
    pools,
    healthList,
    driveRoles,
    drives,
    onRefreshAll,
    notify,
  });

  return (
    <div className="space-y-4">
      <Toolbar
        left={
          <span className="text-xs text-ink-muted">
            已创建 <b>{pools.length}</b> 个号池分组 ·
            号池仅管理账号与调度策略，拉树并发按各网盘在「网盘与目录树」中自动探顶锁定或手动配置
          </span>
        }
        right={
          <div className="flex items-center gap-2">
            {pools.length > 0 && (
              <button
                type="button"
                onClick={ctrl.toggleAllPoolsCollapsed}
                className={btnSecondaryCls}
                title={ctrl.allCollapsed ? '展开全部号池分组' : '折叠全部号池分组'}
              >
                {ctrl.allCollapsed ? (
                  <>
                    <ChevronsUpDown className="h-3.5 w-3.5" /> 全部展开
                  </>
                ) : (
                  <>
                    <ChevronsDownUp className="h-3.5 w-3.5" /> 全部折叠
                  </>
                )}
              </button>
            )}
            <button
              type="button"
              onClick={() => void onRefreshAll()}
              className={btnSecondaryCls}
            >
              <RefreshCw className="h-3.5 w-3.5" /> 刷新状态
            </button>
            <button type="button" onClick={ctrl.openNewPool} className={btnPrimaryCls}>
              <Plus className="h-3.5 w-3.5" /> 新建号池
            </button>
          </div>
        }
      />

      <PoolListSection ctrl={ctrl} />

      {ctrl.editingPool && (
        <PoolEditorModal
          editingPool={ctrl.editingPool}
          accounts={accounts}
          saving={ctrl.saving}
          onChange={ctrl.setEditingPool}
          onToggleMember={ctrl.toggleMember}
          onSave={ctrl.handleSavePool}
          onClose={() => ctrl.setEditingPool(null)}
        />
      )}

      {ctrl.copyEmailsModal && (
        <PoolCopySaEmailsModal
          poolName={ctrl.copyEmailsModal.poolName}
          emails={ctrl.copyEmailsModal.emails}
          onClose={() => ctrl.setCopyEmailsModal(null)}
          notify={notify}
        />
      )}

      {ctrl.deletingPool && (
        <PoolDeleteModal
          pool={ctrl.deletingPool}
          includeLocalSas={ctrl.deletePoolIncludeLocalSas}
          busy={ctrl.deletingPoolBusy}
          onIncludeLocalSasChange={ctrl.setDeletePoolIncludeLocalSas}
          onConfirm={ctrl.handleConfirmDeletePool}
          onOpenFullCleanup={(pool) => ctrl.handleOpenAuthModal(pool, 'cleanup')}
          onClose={() => ctrl.setDeletingPool(null)}
        />
      )}

      <Suspense fallback={null}>
        {ctrl.authModalState && (
          <PoolAuthAndCleanupModal
            key={`${ctrl.authModalState.pool.id}-${ctrl.authModalState.initialTab}`}
            pool={ctrl.authModalState.pool}
            initialTab={ctrl.authModalState.initialTab}
            accounts={accounts}
            drives={drives}
            activeJobs={activeJobs}
            onTriggerJobPoll={onTriggerJobPoll}
            onClose={() => ctrl.setAuthModalState(null)}
            onRefreshAll={onRefreshAll}
            notify={notify}
          />
        )}

        {/* 号池无效账号巡检与清理弹窗 */}
        {ctrl.auditingPool && (
          <InvalidAccountAuditModal
            poolId={ctrl.auditingPool.id}
            poolName={ctrl.auditingPool.name}
            onClose={() => ctrl.setAuditingPool(null)}
            onCleaned={onRefreshAll}
            notify={notify}
          />
        )}
      </Suspense>
    </div>
  );
}
