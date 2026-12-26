import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { MediaMigrationRule } from '../../../types/mediaCatalog';
import type { SyncTask } from '../../../types/tasks';
import { RuleEditorModal } from './RuleEditorModal';
import { emptyDraft } from './ruleHelpers';

const TASKS = [
  { id: 't1', name: '追新动漫' },
  { id: 't2', name: '完结动漫' },
] as SyncTask[];

describe('RuleEditorModal', () => {
  it('renders edit title and conditional preferred_groups and quiet_days fields', () => {
    const onDraftChange = vi.fn();
    const onGroupsTextChange = vi.fn();
    const onClose = vi.fn();
    const onSave = vi.fn();

    const preferredDraft: MediaMigrationRule = {
      ...emptyDraft(TASKS),
      id: 'rule-1',
      name: '编辑规则',
      version_policy: 'preferred_groups',
    };

    const { rerender } = render(
      <RuleEditorModal
        open={true}
        draft={preferredDraft}
        groupsText="LoliHouse"
        saving={false}
        tasks={TASKS}
        onDraftChange={onDraftChange}
        onGroupsTextChange={onGroupsTextChange}
        onClose={onClose}
        onSave={onSave}
      />
    );

    expect(screen.getByText('编辑自动归档规则')).toBeInTheDocument();
    fireEvent.change(screen.getByPlaceholderText(/LoliHouse/), {
      target: { value: 'LoliHouse, ANi' },
    });
    expect(onGroupsTextChange).toHaveBeenCalledWith('LoliHouse, ANi');

    const quietDraft: MediaMigrationRule = {
      ...preferredDraft,
      version_policy: 'any_version_quiet_days',
      quiet_days: 5,
    };

    rerender(
      <RuleEditorModal
        open={true}
        draft={quietDraft}
        groupsText=""
        saving={true}
        tasks={TASKS}
        onDraftChange={onDraftChange}
        onGroupsTextChange={onGroupsTextChange}
        onClose={onClose}
        onSave={onSave}
      />
    );

    fireEvent.change(screen.getByDisplayValue('5'), { target: { value: '10' } });
    expect(onDraftChange).toHaveBeenCalledWith(expect.objectContaining({ quiet_days: 10 }));
    fireEvent.change(screen.getByDisplayValue('5'), { target: { value: '' } });
    expect(onDraftChange).toHaveBeenCalledWith(expect.objectContaining({ quiet_days: 0 }));
    expect(screen.getByText('保存规则').closest('button')).toBeDisabled();
  });

  it('handles create mode validation and all form field updates', () => {
    const onDraftChange = vi.fn();
    const onClose = vi.fn();
    const onSave = vi.fn();
    const createDraft: MediaMigrationRule = {
      ...emptyDraft(TASKS),
      name: '   ',
    };

    const { rerender } = render(
      <RuleEditorModal
        open={true}
        draft={createDraft}
        groupsText=""
        saving={false}
        tasks={TASKS}
        onDraftChange={onDraftChange}
        onGroupsTextChange={vi.fn()}
        onClose={onClose}
        onSave={onSave}
      />
    );

    expect(screen.getByText('新建自动归档规则')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '保存规则' })).toBeDisabled();

    fireEvent.change(screen.getByLabelText('规则名称'), { target: { value: '季番归档' } });
    expect(onDraftChange).toHaveBeenCalledWith(expect.objectContaining({ name: '季番归档' }));

    fireEvent.change(screen.getByLabelText('源同步任务'), { target: { value: 't2' } });
    expect(onDraftChange).toHaveBeenCalledWith(expect.objectContaining({ src_task_id: 't2' }));

    fireEvent.change(screen.getByLabelText('目标同步任务'), { target: { value: 't1' } });
    expect(onDraftChange).toHaveBeenCalledWith(expect.objectContaining({ dst_task_id: 't1' }));

    fireEvent.change(screen.getByLabelText('迁移粒度'), { target: { value: 'version' } });
    expect(onDraftChange).toHaveBeenCalledWith(expect.objectContaining({ granularity: 'version' }));

    fireEvent.change(screen.getByLabelText('完结判定条件'), { target: { value: 'series_ended' } });
    expect(onDraftChange).toHaveBeenCalledWith(
      expect.objectContaining({ completion_scope: 'series_ended' })
    );

    fireEvent.change(screen.getByLabelText('多版本齐集策略'), {
      target: { value: 'preferred_groups' },
    });
    expect(onDraftChange).toHaveBeenCalledWith(
      expect.objectContaining({ version_policy: 'preferred_groups' })
    );

    fireEvent.change(screen.getByLabelText('执行方式'), { target: { value: 'auto' } });
    expect(onDraftChange).toHaveBeenCalledWith(expect.objectContaining({ execution_mode: 'auto' }));

    fireEvent.change(screen.getByLabelText('同源版本连接词冲突处理'), {
      target: { value: 'auto_merge' },
    });
    expect(onDraftChange).toHaveBeenCalledWith(
      expect.objectContaining({ connector_cluster_policy: 'auto_merge' })
    );

    fireEvent.change(screen.getByLabelText('规则共享整体元数据策略'), {
      target: { value: 'skip' },
    });
    expect(onDraftChange).toHaveBeenCalledWith(
      expect.objectContaining({ shared_meta_mode: 'skip' })
    );

    fireEvent.change(screen.getByLabelText('规则元数据冲突策略'), {
      target: { value: 'keep_newer' },
    });
    expect(onDraftChange).toHaveBeenCalledWith(
      expect.objectContaining({ conflict_policy: 'keep_newer' })
    );

    fireEvent.change(screen.getByPlaceholderText('0 4 * * *'), {
      target: { value: '30 3 * * *' },
    });
    expect(onDraftChange).toHaveBeenCalledWith(
      expect.objectContaining({ cron_expr: '30 3 * * *' })
    );

    fireEvent.change(screen.getByPlaceholderText('留空则直接放入目标任务根目录'), {
      target: { value: '2026Q1' },
    });
    expect(onDraftChange).toHaveBeenCalledWith(expect.objectContaining({ dst_subpath: '2026Q1' }));

    fireEvent.click(screen.getByRole('button', { name: '取消' }));
    expect(onClose).toHaveBeenCalledTimes(1);

    rerender(
      <RuleEditorModal
        open={true}
        draft={{ ...createDraft, name: '有效规则' }}
        groupsText=""
        saving={false}
        tasks={TASKS}
        onDraftChange={onDraftChange}
        onGroupsTextChange={vi.fn()}
        onClose={onClose}
        onSave={onSave}
      />
    );

    const saveBtn = screen.getByRole('button', { name: '保存规则' });
    expect(saveBtn).not.toBeDisabled();
    fireEvent.click(saveBtn);
    expect(onSave).toHaveBeenCalledTimes(1);
  });

  it('validates identical src/dst tasks, clamps malformed quiet_days, disables cancel while saving, and submits on Enter', () => {
    const onDraftChange = vi.fn();
    const onClose = vi.fn();
    const onSave = vi.fn();
    const sameTaskDraft: MediaMigrationRule = {
      ...emptyDraft(TASKS),
      name: '无效规则',
      src_task_id: 't1',
      dst_task_id: 't1',
      version_policy: 'any_version_quiet_days',
      quiet_days: 7,
    };

    const { rerender } = render(
      <RuleEditorModal
        open={true}
        draft={sameTaskDraft}
        groupsText=""
        saving={false}
        tasks={TASKS}
        onDraftChange={onDraftChange}
        onGroupsTextChange={vi.fn()}
        onClose={onClose}
        onSave={onSave}
      />
    );

    expect(screen.getByRole('alert')).toHaveTextContent('源同步任务与目标同步任务不能相同');
    expect(screen.getByLabelText('源同步任务')).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByLabelText('目标同步任务')).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByRole('button', { name: '保存规则' })).toBeDisabled();

    const quietInput = screen.getByDisplayValue('7');
    fireEvent.change(quietInput, { target: { value: '-5' } });
    expect(onDraftChange).toHaveBeenCalledWith(expect.objectContaining({ quiet_days: 0 }));
    fireEvent.change(quietInput, { target: { value: '180' } });
    expect(onDraftChange).toHaveBeenCalledWith(expect.objectContaining({ quiet_days: 90 }));

    fireEvent.submit(screen.getByLabelText('规则名称').closest('form')!);
    expect(onSave).not.toHaveBeenCalled();

    rerender(
      <RuleEditorModal
        open={true}
        draft={{ ...sameTaskDraft, dst_task_id: 't2' }}
        groupsText=""
        saving={false}
        tasks={TASKS}
        onDraftChange={onDraftChange}
        onGroupsTextChange={vi.fn()}
        onClose={onClose}
        onSave={onSave}
      />
    );

    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    fireEvent.submit(screen.getByLabelText('规则名称').closest('form')!);
    expect(onSave).toHaveBeenCalledTimes(1);

    rerender(
      <RuleEditorModal
        open={true}
        draft={{ ...sameTaskDraft, dst_task_id: 't2' }}
        groupsText=""
        saving={true}
        tasks={TASKS}
        onDraftChange={onDraftChange}
        onGroupsTextChange={vi.fn()}
        onClose={onClose}
        onSave={onSave}
      />
    );

    expect(screen.getByRole('button', { name: '取消' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '保存规则' })).toHaveAttribute('aria-busy', 'true');
  });

  it('surfaces inline alerts for invalid cron_expr and dst_subpath and renders fallback when tasks list is empty', () => {
    const invalidCronDraft: MediaMigrationRule = {
      ...emptyDraft(TASKS),
      name: '定时规则',
      cron_expr: '0 4 *',
      dst_subpath: '../escape',
    };

    render(
      <RuleEditorModal
        open={true}
        draft={invalidCronDraft}
        groupsText=""
        saving={false}
        tasks={[]}
        onDraftChange={vi.fn()}
        onGroupsTextChange={vi.fn()}
        onClose={vi.fn()}
        onSave={vi.fn()}
      />
    );

    expect(screen.getByPlaceholderText('0 4 * * *')).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByPlaceholderText('留空则直接放入目标任务根目录')).toHaveAttribute(
      'aria-invalid',
      'true'
    );
    const alerts = screen.getAllByRole('alert');
    expect(alerts.some((el) => el.textContent?.includes('Cron 表达式需为 5 段或 6 段'))).toBe(true);
    expect(
      alerts.some((el) => el.textContent?.includes('目标子目录不能包含上级路径遍历（..）'))
    ).toBe(true);
    expect(screen.getAllByText('暂无可用同步任务')).toHaveLength(2);
    expect(screen.getByRole('button', { name: '保存规则' })).toBeDisabled();
  });
});
