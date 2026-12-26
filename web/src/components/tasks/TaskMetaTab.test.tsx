import { useState } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { SyncTask } from '../../types/tasks';
import { makeAccount, makeDrive, makePool, makeTask } from '../../test/fixtures';
import { TaskMetaTab } from './TaskMetaTab';

function Harness({
  initialTask,
  onChangeSpy,
}: {
  initialTask: SyncTask;
  onChangeSpy?: (next: SyncTask) => void;
}) {
  const [editing, setEditing] = useState(initialTask);

  return (
    <TaskMetaTab
      editing={editing}
      drives={[makeDrive({ drive_id: 'drv-1', account_id: 'acc-1' })]}
      pools={[makePool()]}
      accounts={[makeAccount({ id: 'acc-1' })]}
      onChange={(next) => {
        setEditing(next);
        onChangeSpy?.(next);
      }}
    />
  );
}

describe('TaskMetaTab', () => {
  it('applies all four quick presets accurately', async () => {
    const user = userEvent.setup();
    const onChangeSpy = vi.fn();

    render(<Harness initialTask={makeTask()} onChangeSpy={onChangeSpy} />);

    await user.click(screen.getByRole('button', { name: '对齐网盘' }));
    expect(screen.getByRole('button', { name: '对齐网盘' })).toHaveAttribute(
      'aria-pressed',
      'true'
    );
    expect(screen.getByRole('button', { name: '双向回传' })).toHaveAttribute(
      'aria-pressed',
      'false'
    );
    expect(onChangeSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({
        download_missing_meta: true,
        conflict_policy: 'cloud_overwrite',
        local_only_policy: 'delete_local',
      })
    );

    await user.click(screen.getByRole('button', { name: '双向回传' }));
    expect(onChangeSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({
        download_missing_meta: true,
        conflict_policy: 'local_upload',
        local_only_policy: 'upload_to_cloud',
      })
    );

    await user.click(screen.getByRole('button', { name: '仅 STRM (不拉元数据)' }));
    expect(onChangeSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({
        download_missing_meta: false,
        conflict_policy: 'keep_local',
        local_only_policy: 'keep_local',
      })
    );
    expect(screen.queryByRole('group', { name: '元数据下载流' })).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '本地优先 (默认)' }));
    expect(onChangeSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({
        download_missing_meta: true,
        conflict_policy: 'keep_local',
        local_only_policy: 'keep_local',
      })
    );
    expect(screen.getByRole('group', { name: '元数据下载流' })).toBeInTheDocument();
  });

  it('toggles download source, hides stream policy when off, and updates policy selects and extension inputs', async () => {
    const user = userEvent.setup();
    const onChangeSpy = vi.fn();

    render(
      <Harness
        initialTask={makeTask({
          download_missing_meta: true,
          meta_download_source: 'drive_api',
          conflict_policy: 'keep_local',
          local_only_policy: 'keep_local',
          meta_exts: '.nfo;.jpg',
          upload_meta_whitelist: '.nfo',
        })}
        onChangeSpy={onChangeSpy}
      />
    );

    const downloadSourceSelect = screen.getByLabelText(/缺失补齐方式/, { selector: 'select' });
    expect(downloadSourceSelect).toHaveValue('drive_api');
    expect(screen.getByRole('group', { name: '元数据下载流' })).toBeInTheDocument();

    // Switch to off hides StreamPolicyField
    await user.selectOptions(downloadSourceSelect, 'off');
    expect(downloadSourceSelect).toHaveValue('off');
    expect(screen.queryByRole('group', { name: '元数据下载流' })).not.toBeInTheDocument();

    // Switch to local_mount re-enables download_missing_meta and shows StreamPolicyField
    await user.selectOptions(downloadSourceSelect, 'local_mount');
    expect(downloadSourceSelect).toHaveValue('local_mount');
    expect(screen.getByRole('group', { name: '元数据下载流' })).toBeInTheDocument();

    await user.selectOptions(
      screen.getByLabelText(/差异冲突处理/, { selector: 'select' }),
      'newer_wins'
    );
    await user.selectOptions(
      screen.getByLabelText(/本地独有元数据/, { selector: 'select' }),
      'keep_unless_cloud_deleted'
    );

    const metaExtsInput = screen.getByLabelText(/元数据扩展名/, { selector: 'input' });
    await user.clear(metaExtsInput);
    await user.type(metaExtsInput, '.nfo;.srt');

    const whitelistInput = screen.getByLabelText(/允许上传后缀/, { selector: 'input' });
    await user.clear(whitelistInput);
    await user.type(whitelistInput, '.srt');

    const lastTask = onChangeSpy.mock.calls[onChangeSpy.mock.calls.length - 1]?.[0] as SyncTask;
    expect(lastTask.download_missing_meta).toBe(true);
    expect(lastTask.meta_download_source).toBe('local_mount');
    expect(lastTask.conflict_policy).toBe('newer_wins');
    expect(lastTask.local_only_policy).toBe('keep_unless_cloud_deleted');
    expect(lastTask.meta_exts).toBe('.nfo;.srt');
    expect(lastTask.upload_meta_whitelist).toBe('.srt');
  });

  it('updates max_meta_size_mb and toggles oversized_meta_approval_enabled switch', async () => {
    const user = userEvent.setup();
    const onChangeSpy = vi.fn();

    render(
      <Harness
        initialTask={makeTask({
          download_missing_meta: true,
          max_meta_size_mb: 100,
          oversized_meta_approval_enabled: true,
        })}
        onChangeSpy={onChangeSpy}
      />
    );

    const limitInput = screen.getByLabelText(/元数据单文件上限/, { selector: 'input' });
    await user.clear(limitInput);
    await user.type(limitInput, '250');
    expect(onChangeSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({ max_meta_size_mb: 250 })
    );

    const approvalSwitch = screen.getByRole('switch', { name: /超大元数据待办提醒/ });
    await user.click(approvalSwitch);
    expect(onChangeSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({ oversized_meta_approval_enabled: false })
    );

    // Setting limit to 0 hides the approval toggle
    await user.clear(limitInput);
    expect(screen.queryByRole('switch', { name: /超大元数据待办提醒/ })).not.toBeInTheDocument();
  });

  it('shows max_meta_size_mb and oversized_meta_approval_enabled when download_missing_meta is false under cloud_overwrite or newer_wins', async () => {
    const user = userEvent.setup();

    render(
      <Harness
        initialTask={makeTask({
          download_missing_meta: false,
          conflict_policy: 'keep_local',
          max_meta_size_mb: 100,
          oversized_meta_approval_enabled: true,
        })}
      />
    );

    expect(screen.queryByLabelText(/元数据单文件上限/)).not.toBeInTheDocument();
    expect(screen.queryByRole('switch', { name: /超大元数据待办提醒/ })).not.toBeInTheDocument();

    const conflictSelect = screen.getByLabelText(/差异冲突处理/, { selector: 'select' });
    await user.selectOptions(conflictSelect, 'cloud_overwrite');
    expect(screen.getByLabelText(/元数据单文件上限/, { selector: 'input' })).toBeInTheDocument();
    expect(screen.getByRole('switch', { name: /超大元数据待办提醒/ })).toBeInTheDocument();
    expect(screen.queryByRole('group', { name: '元数据下载流' })).not.toBeInTheDocument();

    await user.selectOptions(conflictSelect, 'newer_wins');
    expect(screen.getByLabelText(/元数据单文件上限/, { selector: 'input' })).toBeInTheDocument();
    expect(screen.getByRole('switch', { name: /超大元数据待办提醒/ })).toBeInTheDocument();

    await user.selectOptions(conflictSelect, 'local_upload');
    expect(screen.queryByLabelText(/元数据单文件上限/)).not.toBeInTheDocument();
    expect(screen.queryByRole('switch', { name: /超大元数据待办提醒/ })).not.toBeInTheDocument();
  });

  it('updates num_threads and meta_download_cap via TaskMetaDownloadSection stream controls', async () => {
    const user = userEvent.setup();
    const onChangeSpy = vi.fn();

    render(
      <Harness
        initialTask={makeTask({
          download_missing_meta: true,
          num_threads: 0,
          meta_download_cap: 6,
        })}
        onChangeSpy={onChangeSpy}
      />
    );

    const capInput = screen.getByRole('spinbutton', { name: '自定义下载流上限' });
    await user.clear(capInput);
    await user.type(capInput, '8');
    expect(onChangeSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({ meta_download_cap: 18 })
    );

    await user.click(screen.getByRole('button', { name: '手动指定' }));
    const afterManual = onChangeSpy.mock.calls[onChangeSpy.mock.calls.length - 1]?.[0] as SyncTask;
    expect(afterManual.num_threads).toBeGreaterThan(0);
  });
});
