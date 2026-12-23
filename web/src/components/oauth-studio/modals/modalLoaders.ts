import { createRetryableLazy } from '../../shell/retryableLazy';

export const OAUTH_MODAL_CONTEXT_DESCRIPTION = '当前账号列表与筛选状态已保留';

export const addAccountModalLoader = createRetryableLazy(() =>
  import('../../accounts/modals/AddAccountModal').then((m) => ({ default: m.AddAccountModal }))
);

export const editAccountModalLoader = createRetryableLazy(() =>
  import('../../accounts/modals/EditAccountModal').then((m) => ({ default: m.EditAccountModal }))
);

export const discoveredDrivesModalLoader = createRetryableLazy(() =>
  import('../../accounts/modals/DiscoveredDrivesModal').then((m) => ({
    default: m.DiscoveredDrivesModal,
  }))
);

export const invalidAccountAuditModalLoader = createRetryableLazy(() =>
  import('../../accounts/maintenance/InvalidAccountAuditModal').then((m) => ({
    default: m.InvalidAccountAuditModal,
  }))
);

export const directSaCleanupModalLoader = createRetryableLazy(() =>
  import('../../accounts/modals/DirectSaCleanupModal').then((m) => ({
    default: m.DirectSaCleanupModal,
  }))
);
