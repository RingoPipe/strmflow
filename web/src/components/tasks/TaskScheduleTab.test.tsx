import { useState } from 'react';
import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { SyncTask } from '../../types/tasks';
import { makeAccount, makeDrive, makePool, makeTask } from '../../test/fixtures';
import { TaskScheduleTab } from './TaskScheduleTab';
import type { TaskFieldErrors } from './taskValidation';

function Harness({
  initialTask,
  fieldErrors,
  onChangeSpy,
}: {
  initialTask: SyncTask;
  fieldErrors?: TaskFieldErrors;
  onChangeSpy?: (next: SyncTask) => void;
}) {
  const [editing, setEditing] = useState(initialTask);

  return (
    <TaskScheduleTab
      editing={editing}
      drives={[makeDrive({ drive_id: 'drv-1', pool_id: 'pool-1', account_id: 'acc-1' })]}
      pools={[makePool({ id: 'pool-1', account_ids: ['acc-1', 'acc-2'] })]}
      accounts={[
        makeAccount({ id: 'acc-1', enabled: true, read_only_lock: false }),
        makeAccount({ id: 'acc-2', enabled: true, read_only_lock: false }),
      ]}
      fieldErrors={fieldErrors}
      onChange={(next) => {
        setEditing(next);
        onChangeSpy?.(next);
      }}
    />
  );
}

describe('TaskScheduleTab', () => {
  it('toggles realtime webhook switch and updates polling and full sync intervals', async () => {
    const user = userEvent.setup();
    const onChangeSpy = vi.fn();

    render(
      <Harness
        initialTask={makeTask({
          realtime_webhook_enabled: true,
          poll_interval_seconds: 300,
          full_sync_interval_hours: 0,
        })}
        onChangeSpy={onChangeSpy}
      />
    );

    const webhookSwitch = screen.getByRole('switch');
    expect(webhookSwitch).toHaveAttribute('aria-checked', 'true');
    await user.click(webhookSwitch);
    expect(webhookSwitch).toHaveAttribute('aria-checked', 'false');

    const pollInput = screen.getByLabelText(/增量轮询间隔/, { selector: 'input' });
    await user.clear(pollInput);
    await user.type(pollInput, '600');
    expect(pollInput).toHaveValue(600);

    const fullSyncInput = screen.getByLabelText(/定期全量对账/, { selector: 'input' });
    await user.clear(fullSyncInput);
    await user.type(fullSyncInput, '24');
    expect(fullSyncInput).toHaveValue(24);

    const lastTask = onChangeSpy.mock.calls[onChangeSpy.mock.calls.length - 1]?.[0] as SyncTask;
    expect(lastTask.realtime_webhook_enabled).toBe(false);
    expect(lastTask.poll_interval_seconds).toBe(600);
    expect(lastTask.full_sync_interval_hours).toBe(24);
  });

  it('renders both download and upload StreamPolicyField controls and allows switching to fixed streams', async () => {
    const user = userEvent.setup();
    const onChangeSpy = vi.fn();

    render(
      <Harness
        initialTask={makeTask({
          num_threads: 0,
          meta_download_cap: 5,
          meta_upload_streams: 0,
          meta_upload_cap: 3,
        })}
        onChangeSpy={onChangeSpy}
      />
    );

    expect(screen.getByRole('group', { name: '元数据下载流' })).toBeInTheDocument();
    expect(screen.getByRole('group', { name: '元数据上传流' })).toBeInTheDocument();

    const manualButtons = screen.getAllByRole('button', { name: '手动指定' });
    expect(manualButtons).toHaveLength(2);

    // Switch download stream policy to manual
    await user.click(manualButtons[0]);
    expect(onChangeSpy).toHaveBeenCalledWith(
      expect.objectContaining({ num_threads: expect.any(Number) })
    );
    const afterDownload = onChangeSpy.mock.calls[
      onChangeSpy.mock.calls.length - 1
    ]?.[0] as SyncTask;
    expect(afterDownload.num_threads).toBeGreaterThan(0);

    // Switch upload stream policy to manual
    await user.click(manualButtons[1]);
    const afterUpload = onChangeSpy.mock.calls[onChangeSpy.mock.calls.length - 1]?.[0] as SyncTask;
    expect(afterUpload.meta_upload_streams).toBeGreaterThan(0);

    // Adjust custom download and upload stream cap inputs
    const downloadCapInput = screen.getByRole('spinbutton', { name: '自定义下载流上限' });
    const uploadCapInput = screen.getByRole('spinbutton', { name: '自定义上传流上限' });
    await user.clear(downloadCapInput);
    await user.type(downloadCapInput, '6');
    await user.clear(uploadCapInput);
    await user.type(uploadCapInput, '4');

    const afterCaps = onChangeSpy.mock.calls[onChangeSpy.mock.calls.length - 1]?.[0] as SyncTask;
    expect(afterCaps.meta_download_cap).toBe(16);
    expect(afterCaps.meta_upload_cap).toBe(14);
  });

  it('clamps negative or fractional intervals and exposes inline validation alerts', () => {
    const onChangeSpy = vi.fn();
    render(
      <Harness
        initialTask={makeTask({
          poll_interval_seconds: 300,
          full_sync_interval_hours: 12,
        })}
        fieldErrors={{
          poll_interval_seconds: '增量轮询间隔须为大于等于 0 的整数',
          full_sync_interval_hours: '定期全量对账间隔须为大于等于 0 的整数',
        }}
        onChangeSpy={onChangeSpy}
      />
    );

    const pollInput = screen.getByLabelText(/增量轮询间隔/, { selector: 'input' });
    const fullSyncInput = screen.getByLabelText(/定期全量对账/, { selector: 'input' });
    expect(pollInput).toHaveAttribute('aria-invalid', 'true');
    expect(fullSyncInput).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getAllByRole('alert')).toHaveLength(2);

    fireEvent.change(pollInput, { target: { value: '-10' } });
    expect(onChangeSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({ poll_interval_seconds: 0 })
    );

    fireEvent.change(pollInput, { target: { value: '180.9' } });
    expect(onChangeSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({ poll_interval_seconds: 180 })
    );

    fireEvent.change(fullSyncInput, { target: { value: '6.8' } });
    expect(onChangeSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({ full_sync_interval_hours: 6 })
    );
  });
});
