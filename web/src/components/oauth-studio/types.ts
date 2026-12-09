import type {
  AccountDriveRole,
  AccountHealthSnapshot,
  AccountPool,
  ActiveJob,
  AppConfig,
  DriveRecord,
  GoogleAccount,
} from '../../types';

export type OAuthStudioSectionTab = 'accounts' | 'pools' | 'auto_sa' | 'import_sa';

export type AccountTypeFilter = 'all' | 'oauth' | 'sa';

export type AccountPageItem = number | 'ellipsis';

export type NotifyFn = (type: 'success' | 'error' | 'info', msg: string) => void;

export interface OAuthStudioPanelProps {
  config: AppConfig;
  accounts: GoogleAccount[];
  pools: AccountPool[];
  accountHealth: AccountHealthSnapshot[];
  accountDriveRoles?: AccountDriveRole[];
  drives: DriveRecord[];
  activeJobs?: ActiveJob[];
  onTriggerJobPoll?: () => void;
  onSaveConfig: (next: AppConfig) => Promise<void>;
  onRefreshAll: () => Promise<void>;
  notify: NotifyFn;
}
