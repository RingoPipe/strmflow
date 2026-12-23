import type { EmbyServerConfig, EmbyTestResult } from '../../../types/config';
import type { SyncTask } from '../../../types/tasks';
import type { ConfigArrayModalState } from '../../../hooks/useConfigArrayModal';

export interface EmbyServerModalProps {
  open?: boolean;
  editing: ConfigArrayModalState<EmbyServerConfig>;
  dirty?: boolean;
  saving?: boolean;
  testing?: boolean;
  fieldErrors?: Record<string, string>;
  tasks: SyncTask[];
  testInfo: EmbyTestResult | null;
  onChangeItem: (next: EmbyServerConfig) => void;
  onTestConnection: () => Promise<void>;
  onSave: () => Promise<void>;
  onClose: () => void;
  onSelectLibraryLocation: (serverId: string, location: string) => void;
}
