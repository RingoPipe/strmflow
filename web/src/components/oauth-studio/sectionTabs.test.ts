import { describe, expect, it } from 'vitest';
import { OAUTH_STUDIO_SECTION_TAB_LABELS, buildOAuthStudioTabs } from './sectionTabs';

describe('sectionTabs', () => {
  it('defines labels for all four OAuth Studio section tabs', () => {
    expect(OAUTH_STUDIO_SECTION_TAB_LABELS).toEqual({
      accounts: '账号列表',
      pools: '号池与调度',
      auto_sa: '全自动 SA 向导',
      import_sa: '批量导入 SA',
    });
  });

  it('builds tab definitions with counts on accounts and pools tabs only', () => {
    expect(buildOAuthStudioTabs(14, 3)).toEqual([
      { key: 'accounts', label: '账号列表', count: 14 },
      { key: 'pools', label: '号池与调度', count: 3 },
      { key: 'auto_sa', label: '全自动 SA 向导' },
      { key: 'import_sa', label: '批量导入 SA' },
    ]);
  });
});
