import { Modal, UnderlineTabs, btnSecondaryCls } from '../UiPrimitives';
import { PoolAuthCleanupTab } from './PoolAuthCleanupTab';
import { PoolAuthGrantTab } from './PoolAuthGrantTab';
import type { AccountPoolsController } from './useAccountPools';

export function PoolAuthModal({ ctrl }: { ctrl: AccountPoolsController }) {
  const {
    authModalPool,
    setAuthModalPool,
    authModalTab,
    setAuthModalTab,
    authBusy,
    setCleanupReport,
  } = ctrl;

  if (!authModalPool) return null;

  return (
    <Modal
      title={`号池授权与全链路清理 · ${authModalPool.name}`}
      widthCls="max-w-5xl"
      onClose={() => !authBusy && setAuthModalPool(null)}
      footer={
        <button
          type="button"
          disabled={authBusy}
          onClick={() => setAuthModalPool(null)}
          className={btnSecondaryCls}
        >
          关闭
        </button>
      }
    >
      <div className="space-y-4">
        <UnderlineTabs
          active={authModalTab}
          onChange={(k) => {
            setAuthModalTab(k);
            setCleanupReport(null);
          }}
          tabs={[
            { key: 'grant', label: '批量授权（3 模式）' },
            { key: 'cleanup', label: '全链路安全清理（授权 / 群组 / SA / 本地）' },
          ]}
        />

        {authModalTab === 'grant' ? (
          <PoolAuthGrantTab ctrl={ctrl} />
        ) : (
          <PoolAuthCleanupTab ctrl={ctrl} />
        )}
      </div>
    </Modal>
  );
}
