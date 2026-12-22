import { ChevronsDownUp, ChevronsUpDown, Plus, RefreshCw } from 'lucide-react';
import type {
  AccountDriveRole,
  AccountHealthSnapshot,
  AccountPool,
  ActiveJob,
  DriveRecord,
  GoogleAccount,
} from '../types';
import { LazyModalPresence } from './ui/LazyModalPresence';
import { Toolbar } from './ui/Layout';
import { btnPrimaryCls, btnSecondaryCls } from './ui/styles';
import { PoolListSection } from './account-pool/PoolListSection';
import { useAccountPools } from './account-pool/useAccountPools';
import { PoolDeleteModal } from './accounts/modals/PoolDeleteModal';
import { PoolCopySaEmailsModal, PoolEditorModal } from './accounts/modals/PoolEditorModal';
import { createRetryableLazy } from './shell/retryableLazy';
import { LazyModalSlot } from './ui/LazyModalSlot';

const poolAuthAndCleanupModalLoader = createRetryableLazy(() =>
  import('./accounts/modals/PoolAuthAndCleanupModal').then((m) => ({
    default: m.PoolAuthAndCleanupModal,
  }))
);
const invalidAccountAuditModalLoader = createRetryableLazy(() =>
  import('./accounts/maintenance/InvalidAccountAuditModal').then((m) => ({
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
        title="号池分组"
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
            <button type="button" onClick={() => void onRefreshAll()} className={btnSecondaryCls}>
              <RefreshCw className="h-3.5 w-3.5" /> 刷新状态
            </button>
            <button type="button" onClick={ctrl.openNewPool} className={btnPrimaryCls}>
              <Plus className="h-3.5 w-3.5" /> 新建号池
            </button>
          </div>
        }
      />

      <PoolListSection ctrl={ctrl} />

      <LazyModalPresence data={ctrl.editingPool}>
        {(editingPool, open) => (
          <PoolEditorModal
            open={open}
            editingPool={editingPool}
            accounts={accounts}
            dirty={ctrl.isEditingPoolDirty}
            saving={ctrl.saving}
            fieldErrors={ctrl.poolFieldErrors}
            onChange={ctrl.setEditingPool}
            onToggleMember={ctrl.toggleMember}
            onSave={ctrl.handleSavePool}
            onClose={() => ctrl.setEditingPool(null)}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence data={ctrl.copyEmailsModal}>
        {(copyEmailsModal, open) => (
          <PoolCopySaEmailsModal
            open={open}
            poolName={copyEmailsModal.poolName}
            emails={copyEmailsModal.emails}
            onClose={() => ctrl.setCopyEmailsModal(null)}
            notify={notify}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence data={ctrl.deletingPool}>
        {(deletingPool, open) => (
          <PoolDeleteModal
            open={open}
            pool={deletingPool}
            includeLocalSas={ctrl.deletePoolIncludeLocalSas}
            busy={ctrl.deletingPoolBusy}
            onIncludeLocalSasChange={ctrl.setDeletePoolIncludeLocalSas}
            onConfirm={ctrl.handleConfirmDeletePool}
            onOpenFullCleanup={(pool) => ctrl.handleOpenAuthModal(pool, 'cleanup')}
            onClose={() => ctrl.setDeletingPool(null)}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence data={ctrl.authModalState}>
        {(authModalState, open) => (
          <LazyModalSlot
            loader={poolAuthAndCleanupModalLoader}
            open={open}
            label="号池授权与全链路清理"
            contextDescription="当前号池列表状态已保留"
            onClose={() => ctrl.setAuthModalState(null)}
            render={(PoolAuthAndCleanupModal) => (
              <PoolAuthAndCleanupModal
                key={`${authModalState.pool.id}-${authModalState.initialTab}`}
                open={open}
                pool={authModalState.pool}
                initialTab={authModalState.initialTab}
                accounts={accounts}
                drives={drives}
                activeJobs={activeJobs}
                onTriggerJobPoll={onTriggerJobPoll}
                onClose={() => ctrl.setAuthModalState(null)}
                onRefreshAll={onRefreshAll}
                notify={notify}
              />
            )}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence data={ctrl.auditingPool}>
        {(auditingPool, open) => (
          <LazyModalSlot
            loader={invalidAccountAuditModalLoader}
            open={open}
            label="无效账号巡检与清理"
            contextDescription="当前号池列表状态已保留"
            onClose={() => ctrl.setAuditingPool(null)}
            render={(InvalidAccountAuditModal) => (
              <InvalidAccountAuditModal
                open={open}
                poolId={auditingPool.id}
                poolName={auditingPool.name}
                onClose={() => ctrl.setAuditingPool(null)}
                onCleaned={onRefreshAll}
                notify={notify}
              />
            )}
          />
        )}
      </LazyModalPresence>
    </div>
  );
}
