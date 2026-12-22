import type { ActiveJob } from '../../types/common';

export type OAuthStudioSectionTab = 'accounts' | 'pools' | 'auto_sa' | 'import_sa';

export type AccountTypeFilter = 'all' | 'oauth' | 'sa';

export type AccountPageItem = number | 'ellipsis';

export interface OAuthStudioPanelProps {
  activeJobs?: ActiveJob[];
}
