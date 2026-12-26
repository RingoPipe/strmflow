import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { MigrationRulesTab } from './MigrationRulesTab';
import { mediaCatalogApi } from '../../api/mediaCatalog';
import { resetMediaCatalogStore } from '../../stores/mediaCatalogStore';
import { notify } from '../../stores/toastStore';
import type { MediaMigrationRule } from '../../types/mediaCatalog';
import type { SyncTask } from '../../types/tasks';

vi.mock('../../stores/toastStore', () => ({
  notify: vi.fn(),
}));

const TASKS = [
  { id: 't1', name: '追新动漫' },
  { id: 't2', name: '完结动漫' },
] as SyncTask[];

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

  it('shows loading state while fetching and renders empty state when no rules exist', async () => {
    let resolveList: (rules: MediaMigrationRule[]) => void = () => {};
    vi.spyOn(mediaCatalogApi, 'listRules').mockImplementation(
      () =>
        new Promise<MediaMigrationRule[]>((resolve) => {
          resolveList = resolve;
        })
    );

    render(<MigrationRulesTab tasks={TASKS} />);
    expect(screen.getByText('加载自动归档规则...')).toBeInTheDocument();

    resolveList([]);
    expect(await screen.findByText('暂无自动归档规则')).toBeInTheDocument();
  });

  it('edits an existing rule and handles immediate execution for approval and auto runs', async () => {
    vi.mocked(notify).mockClear();
    render(<MigrationRulesTab tasks={TASKS} />);
    expect(await screen.findByText('完结新番归档')).toBeInTheDocument();

    fireEvent.click(screen.getByText('编辑'));
    expect(screen.getByText('编辑自动归档规则')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('规则名称'), {
      target: { value: '完结新番归档 v2' },
    });
    fireEvent.click(screen.getByText('保存规则'));
    await waitFor(() =>
      expect(mediaCatalogApi.updateRule).toHaveBeenCalledWith(
        'rule-1',
        expect.objectContaining({ name: '完结新番归档 v2' })
      )
    );
    expect(notify).toHaveBeenCalledWith('success', '已更新自动归档规则');

    vi.spyOn(mediaCatalogApi, 'runRule').mockResolvedValueOnce({
      rule_id: 'rule-1',
      rule_name: '完结新番归档',
      dry_run: false,
      matched_count: 2,
      executed_count: 0,
      approval_batch_id: 'batch-1',
      candidates: [],
      errors: [],
    });
    fireEvent.click(screen.getByText('立即执行'));
    await waitFor(() =>
      expect(notify).toHaveBeenCalledWith('success', '命中 2 项，已生成待办审批')
    );

    vi.spyOn(mediaCatalogApi, 'runRule').mockResolvedValueOnce({
      rule_id: 'rule-1',
      rule_name: '完结新番归档',
      dry_run: false,
      matched_count: 3,
      executed_count: 3,
      approval_batch_id: null,
      candidates: [],
      errors: [],
    });
    fireEvent.click(screen.getByText('立即执行'));
    await waitFor(() =>
      expect(notify).toHaveBeenCalledWith('success', '命中 3 项，已自动迁移 3 项')
    );
  });

  it('notifies errors when saving, toggling, deleting, or running rules fails', async () => {
    vi.mocked(notify).mockClear();
    vi.spyOn(mediaCatalogApi, 'createRule').mockRejectedValueOnce(new Error('save failed'));
    vi.spyOn(mediaCatalogApi, 'updateRule').mockRejectedValueOnce('toggle failed');
    vi.spyOn(mediaCatalogApi, 'deleteRule').mockRejectedValueOnce(new Error('delete failed'));
    vi.spyOn(mediaCatalogApi, 'runRule').mockRejectedValueOnce(new Error('run failed'));

    render(<MigrationRulesTab tasks={TASKS} />);
    expect(await screen.findByText('完结新番归档')).toBeInTheDocument();

    fireEvent.click(screen.getByText('新建自动归档规则'));
    fireEvent.change(screen.getByLabelText('规则名称'), { target: { value: '失败规则' } });
    fireEvent.click(screen.getByText('保存规则'));
    await waitFor(() => expect(notify).toHaveBeenCalledWith('error', 'save failed'));
    fireEvent.click(screen.getByText('取消'));

    fireEvent.click(screen.getByLabelText('启用'));
    await waitFor(() => expect(notify).toHaveBeenCalledWith('error', '切换启用状态失败'));

    fireEvent.click(screen.getByText('删除'));
    await waitFor(() => expect(notify).toHaveBeenCalledWith('error', 'delete failed'));

    fireEvent.click(screen.getByText('模拟演练'));
    await waitFor(() => expect(notify).toHaveBeenCalledWith('error', 'run failed'));
  });

  it('ignores stale dry-run responses when unmounted before completion', async () => {
    let resolveRun: (value: Awaited<ReturnType<typeof mediaCatalogApi.runRule>>) => void = () => {};
    vi.spyOn(mediaCatalogApi, 'runRule').mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveRun = resolve;
        })
    );

    const { unmount } = render(<MigrationRulesTab tasks={TASKS} />);
    expect(await screen.findByText('完结新番归档')).toBeInTheDocument();

    fireEvent.click(screen.getByText('模拟演练'));
    unmount();

    resolveRun({
      rule_id: 'rule-1',
      rule_name: '完结新番归档',
      dry_run: true,
      matched_count: 1,
      executed_count: 0,
      approval_batch_id: null,
      candidates: [],
      errors: [],
    });
    await Promise.resolve();
  });

  it('guards duplicate save/toggle/delete/run submissions while requests are in flight', async () => {
    let resolveToggle: (value: MediaMigrationRule) => void = () => {};
    const updateSpy = vi.spyOn(mediaCatalogApi, 'updateRule').mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveToggle = resolve;
        })
    );

    let resolveRun: (value: Awaited<ReturnType<typeof mediaCatalogApi.runRule>>) => void = () => {};
    const runSpy = vi.spyOn(mediaCatalogApi, 'runRule').mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveRun = resolve;
        })
    );

    let resolveDelete: (value: { deleted: boolean; id: string }) => void = () => {};
    const deleteSpy = vi.spyOn(mediaCatalogApi, 'deleteRule').mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveDelete = resolve;
        })
    );

    render(<MigrationRulesTab tasks={TASKS} />);
    expect(await screen.findByText('完结新番归档')).toBeInTheDocument();

    const toggleCheckbox = screen.getByLabelText('启用');
    fireEvent.click(toggleCheckbox);
    fireEvent.click(toggleCheckbox);
    expect(updateSpy).toHaveBeenCalledTimes(1);
    expect(toggleCheckbox).toBeDisabled();

    resolveToggle({ ...RULE, enabled: false });
    await waitFor(() => expect(toggleCheckbox).not.toBeDisabled());

    const dryRunBtn = screen.getByRole('button', { name: '模拟演练' });
    fireEvent.click(dryRunBtn);
    fireEvent.click(dryRunBtn);
    expect(runSpy).toHaveBeenCalledTimes(1);
    expect(dryRunBtn).toBeDisabled();

    resolveRun({
      rule_id: 'rule-1',
      rule_name: '完结新番归档',
      dry_run: true,
      matched_count: 0,
      executed_count: 0,
      approval_batch_id: null,
      candidates: [],
      errors: [],
    });
    expect(await screen.findByText(/模拟演练结果/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: '关闭' }));

    const deleteBtn = screen.getByRole('button', { name: '删除' });
    fireEvent.click(deleteBtn);
    fireEvent.click(deleteBtn);
    expect(deleteSpy).toHaveBeenCalledTimes(1);
    expect(deleteBtn).toBeDisabled();

    resolveDelete({ deleted: true, id: 'rule-1' });
    await waitFor(() => expect(screen.queryByText('完结新番归档')).not.toBeInTheDocument());
  });

  it('tracks in-flight runs per rule so running Rule B preserves Rule A lock and completion toast', async () => {
    vi.mocked(notify).mockClear();
    const RULE_B: MediaMigrationRule = {
      ...RULE,
      id: 'rule-2',
      name: '次要归档规则',
    };
    vi.spyOn(mediaCatalogApi, 'listRules').mockResolvedValue([RULE, RULE_B]);

    let resolveRuleA: (
      value: Awaited<ReturnType<typeof mediaCatalogApi.runRule>>
    ) => void = () => {};
    let resolveRuleB: (
      value: Awaited<ReturnType<typeof mediaCatalogApi.runRule>>
    ) => void = () => {};
    const runSpy = vi
      .spyOn(mediaCatalogApi, 'runRule')
      .mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            resolveRuleA = resolve;
          })
      )
      .mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            resolveRuleB = resolve;
          })
      );

    render(<MigrationRulesTab tasks={TASKS} />);
    expect(await screen.findByText('完结新番归档')).toBeInTheDocument();
    expect(screen.getByText('次要归档规则')).toBeInTheDocument();

    const runNowButtons = screen.getAllByRole('button', { name: '立即执行' });
    const dryRunButtons = screen.getAllByRole('button', { name: '模拟演练' });

    fireEvent.click(runNowButtons[0]);
    expect(runNowButtons[0]).toBeDisabled();
    expect(dryRunButtons[1]).not.toBeDisabled();

    fireEvent.click(dryRunButtons[1]);
    expect(runNowButtons[0]).toBeDisabled();
    expect(dryRunButtons[1]).toBeDisabled();

    fireEvent.click(runNowButtons[0]);
    expect(runSpy).toHaveBeenCalledTimes(2);

    resolveRuleA({
      rule_id: 'rule-1',
      rule_name: '完结新番归档',
      dry_run: false,
      matched_count: 1,
      executed_count: 1,
      approval_batch_id: null,
      candidates: [],
      errors: [],
    });
    await waitFor(() =>
      expect(notify).toHaveBeenCalledWith('success', '命中 1 项，已自动迁移 1 项')
    );
    expect(runNowButtons[0]).not.toBeDisabled();
    expect(dryRunButtons[1]).toBeDisabled();

    resolveRuleB({
      rule_id: 'rule-2',
      rule_name: '次要归档规则',
      dry_run: true,
      matched_count: 0,
      executed_count: 0,
      approval_batch_id: null,
      candidates: [],
      errors: [],
    });
    expect(await screen.findByText(/模拟演练结果/)).toBeInTheDocument();
    expect(dryRunButtons[1]).not.toBeDisabled();
  });
});
