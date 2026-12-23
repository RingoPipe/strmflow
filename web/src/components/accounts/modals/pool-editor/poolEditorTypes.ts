import type { GoogleAccount, PoolScheduleStrategy } from '../../../../types/accounts';

export interface EditingPoolDraft {
  id?: string;
  name: string;
  description: string;
  account_ids: string[];
  strategy: PoolScheduleStrategy;
  cooldown_base_secs: number;
}

export interface PoolEditorModalProps {
  open?: boolean;
  editingPool: EditingPoolDraft;
  accounts: GoogleAccount[];
  dirty?: boolean;
  saving: boolean;
  fieldErrors?: Record<string, string>;
  onChange: (next: EditingPoolDraft) => void;
  onToggleMember: (aid: string) => void;
  onSave: () => Promise<void>;
  onClose: () => void;
}

export interface PoolCopySaEmailsModalProps {
  open?: boolean;
  poolName: string;
  emails: string[];
  onClose: () => void;
}
