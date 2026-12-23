import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { MigrationRulesTab } from './MigrationRulesTab';
import { mediaCatalogApi } from '../../api/mediaCatalog';
import { resetMediaCatalogStore } from '../../stores/mediaCatalogStore';
import type { MediaMigrationRule } from '../../types/mediaCatalog';

vi.mock('../../stores/toastStore', () => ({
  notify: vi.fn(),
}));

const TASKS = [
  { id: 't1', name: '追新动漫' },
  { id: 't2', name: '完结动漫' },
] as never[];

const RULE: MediaMigrationRule = {
  id: 'rule-1',
  name: '完结新番归档',
  enabled: true,
  src_task_id: 't1',
  dst_task_id: 't2',
  dst_subpath: '',
  granularity: 'season',
  completion_scope: 'season_ended',
  version_policy: 'all_versions',
  preferred_groups: [],
  quiet_days: 7,
  conflict_policy: 'skip_existing',
  refresh_emby: true,
  refresh_rclone: true,
  execution_mode: 'approval',
  cron_expr: '0 4 * * *',
  last_run_at: null,
  last_summary: '上次命中 2 项',
};

describe('MigrationRulesTab', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    resetMediaCatalogStore(true);
    vi.spyOn(mediaCatalogApi, 'listRules').mockResolvedValue([RULE]);
    vi.spyOn(mediaCatalogApi, 'createRule').mockResolvedValue({
      ...RULE,
      id: 'rule-2',
      name: '新规则',
    });
    vi.spyOn(mediaCatalogApi, 'updateRule').mockResolvedValue({ ...RULE, enabled: false });
    vi.spyOn(mediaCatalogApi, 'deleteRule').mockResolvedValue({ deleted: true, id: 'rule-1' });
    vi.spyOn(mediaCatalogApi, 'runRule').mockResolvedValue({
      rule_id: 'rule-1',
      rule_name: '完结新番归档',
      dry_run: true,
      matched_count: 1,
      executed_count: 0,
      approval_batch_id: null,
      candidates: [
        {
          item_key: 'season:f1:1',
          folder_id: 'f1',
          title: '葬送的芙莉莲 · Season 1',
          granularity: 'season',
          season_number: 1,
          season_folder_id: 'sf1',
          season_folder_name: 'Season 1',
          summary: 'Season 1 完结',
        },
      ],
      errors: [],
    });
  });

  it('lists rules, runs dry-run preview, creates, toggles, and deletes rule', async () => {
    render(<MigrationRulesTab tasks={TASKS} />);
    expect(await screen.findByText('完结新番归档')).toBeInTheDocument();

    fireEvent.click(screen.getByText('模拟演练'));
    expect(await screen.findByText('葬送的芙莉莲 · Season 1')).toBeInTheDocument();
    fireEvent.click(screen.getByText('关闭'));

    fireEvent.click(screen.getByText('新建自动归档规则'));
    fireEvent.change(screen.getByPlaceholderText(/追新番单季完结/), {
      target: { value: '新规则' },
    });
    fireEvent.change(screen.getByLabelText('规则共享整体元数据策略'), {
      target: { value: 'skip' },
    });
    fireEvent.change(screen.getByLabelText('规则元数据冲突策略'), {
      target: { value: 'overwrite' },
    });
    fireEvent.click(screen.getByText('保存规则'));
    await waitFor(() =>
      expect(mediaCatalogApi.createRule).toHaveBeenCalledWith(
        expect.objectContaining({
          name: '新规则',
          shared_meta_mode: 'skip',
          conflict_policy: 'overwrite',
        })
      )
    );

    fireEvent.click(screen.getByLabelText('启用'));
    await waitFor(() => expect(mediaCatalogApi.updateRule).toHaveBeenCalled());

    fireEvent.click(screen.getByText('删除'));
    await waitFor(() => expect(mediaCatalogApi.deleteRule).toHaveBeenCalledWith('rule-1'));
  });
});
