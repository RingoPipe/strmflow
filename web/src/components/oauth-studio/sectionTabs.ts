import type { OAuthStudioSectionTab } from './types';

export const OAUTH_STUDIO_SECTION_TAB_LABELS: Record<OAuthStudioSectionTab, string> = {
  accounts: '账号列表',
  pools: '号池与调度',
  auto_sa: '全自动 SA 向导',
  import_sa: '批量导入 SA',
};

export function buildOAuthStudioTabs(accountsCount: number, poolsCount: number) {
  return [
    {
      key: 'accounts' as const,
      label: OAUTH_STUDIO_SECTION_TAB_LABELS.accounts,
      count: accountsCount,
    },
    { key: 'pools' as const, label: OAUTH_STUDIO_SECTION_TAB_LABELS.pools, count: poolsCount },
    { key: 'auto_sa' as const, label: OAUTH_STUDIO_SECTION_TAB_LABELS.auto_sa },
    { key: 'import_sa' as const, label: OAUTH_STUDIO_SECTION_TAB_LABELS.import_sa },
  ];
}
