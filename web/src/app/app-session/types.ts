import type { ModuleTabKey } from '../../types/common';

export interface UseAppSessionOptions {
  activeTab: ModuleTabKey;
  hasConfig: boolean;
  hasUnsavedChanges: boolean;
  confirmLeave: () => Promise<boolean>;
  onResetUiState: () => void;
}
