import { createRetryableLazy } from '../components/shell/retryableLazy';

export const loginGateLoader = createRetryableLazy(() =>
  import('../components/shell/LoginGate').then((m) => ({ default: m.LoginGate }))
);

export const commandPaletteLoader = createRetryableLazy(() =>
  import('../components/shell/CommandPalette').then((m) => ({ default: m.CommandPalette }))
);

export const deleteApprovalsModalLoader = createRetryableLazy(() =>
  import('../components/shell/DeleteApprovalsModal').then((m) => ({
    default: m.DeleteApprovalsModal,
  }))
);
