import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { fileManagerApi } from '../../../api/filemanager';
import { installFetchRouter, makeFmEntry, makeTask } from '../../../test/fixtures';
import type { FmSyncSelectedResp } from '../../../types/filemanager';
import { ConfirmProvider } from '../../ui/ConfirmDialog';
import { SyncCloudModal } from './SyncCloudModal';
import { getToasts } from '../../../stores/toastStore';

afterEach(() => {
  vi.restoreAllMocks();
});

describe('SyncCloudModal', () => {
  it('filters drive tasks, gates actions on target directory, and updates metadata/advanced controls', async () => {
    const user = userEvent.setup();

    render(
      <SyncCloudModal
        driveId="drv-1"
        selectedItems={[makeFmEntry({ id: 'n1', name: 'Movie.mkv' })]}
        tasks={[makeTask({ id: 'other-task', drive_id: 'drv-2', name: 'Other Drive Task' })]}
        defaultOutputDir=""
        onClose={vi.fn()}
      />
    );

    const dialog = screen.getByRole('dialog');
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    expect(screen.getByText('同步到本地（已选 1 项）')).toBeInTheDocument();

    // No matching drive tasks -> task preset disabled, other drive task not listed
    const taskPresetBtn = screen.getByRole('button', { name: /复用任务配置/ });
    expect(taskPresetBtn).toBeDisabled();
    expect(screen.queryByText(/Other Drive Task/)).not.toBeInTheDocument();

    // Clearing outputDir disables both dry-run and sync buttons
    const outputInput = screen.getByPlaceholderText('/Media/strm/自定义目录');
    await user.clear(outputInput);
    expect(screen.getByRole('button', { name: /先预演/ })).toBeDisabled();
    expect(screen.getByRole('button', { name: /开始同步/ })).toBeDisabled();

    await user.type(outputInput, '/data/strm/New');
    expect(screen.getByRole('button', { name: /先预演/ })).toBeEnabled();
    expect(screen.getByRole('button', { name: /开始同步/ })).toBeEnabled();

    // Metadata conditional controls: conflict_policy=local_upload shows upload whitelist; meta_source=local_mount hides concurrency
    const selects = screen.getAllByRole('combobox');
    const conflictSelect = selects[1];
    const metaSourceSelect = selects[2];

    expect(screen.queryByText('允许回传云端白名单')).not.toBeInTheDocument();
    await user.selectOptions(conflictSelect, 'local_upload');
    expect(screen.getByText('允许回传云端白名单')).toBeInTheDocument();

    expect(screen.getByText('元数据 API 并发数')).toBeInTheDocument();
    await user.selectOptions(metaSourceSelect, 'local_mount');
    expect(screen.queryByText('元数据 API 并发数')).not.toBeInTheDocument();

    expect(screen.getByRole('group', { name: '快速选择同步预设' })).toBeInTheDocument();

    // Preset '仅同步 STRM' disables metadata sync section
    const strmOnlyBtn = screen.getByRole('button', { name: /仅同步 STRM/ });
    await user.click(strmOnlyBtn);
    expect(strmOnlyBtn).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByLabelText('启用元数据同步')).not.toBeChecked();
    expect(screen.queryByText('本地与云端冲突策略')).not.toBeInTheDocument();

    // Preset '云端覆盖强刷' re-enables metadata and checks notify Rclone
    const cloudOverwriteBtn = screen.getByRole('button', { name: /云端覆盖强刷/ });
    await user.click(cloudOverwriteBtn);
    expect(cloudOverwriteBtn).toHaveAttribute('aria-pressed', 'true');
    expect(strmOnlyBtn).toHaveAttribute('aria-pressed', 'false');
    expect(screen.getByLabelText('启用元数据同步')).toBeChecked();
    expect(screen.getByLabelText('同步后刷 Rclone')).toBeChecked();

    // Expand advanced section and switch STRM mode to cloud
    await user.click(screen.getByRole('button', { name: /高级 STRM 与过滤参数/ }));
    expect(screen.getByText('STRM 模式')).toBeInTheDocument();
    expect(screen.queryByText('直链格式')).not.toBeInTheDocument();

    const allSelects = screen.getAllByRole('combobox');
    const strmModeSelect = allSelects[allSelects.length - 1];
    await user.selectOptions(strmModeSelect, 'cloud');
    expect(screen.getByText('直链格式')).toBeInTheDocument();
    expect(screen.getByPlaceholderText('http://127.0.0.1:19798/static/...')).toBeInTheDocument();
  });

  it('submits dry-run and live sync requests, renders results/errors, and handles API errors', async () => {
    const user = userEvent.setup();
    const onDone = vi.fn();
    const task = makeTask({
      id: 'task-1',
      drive_id: 'drv-1',
      name: 'Movies Sync',
      strm_output_dir: '/data/strm/Movies',
    });

    const calls = installFetchRouter({
      'POST /api/fm/sync': (req) => {
        if (req.body.dry_run) {
          return {
            dry_run: true,
            output_dir: '/data/strm/Movies',
            succeeded: 1,
            failed: 0,
            strm_created: 1,
            strm_updated: 0,
            meta_downloaded: 1,
            meta_uploaded: 0,
            skipped: 0,
            messages: ['[STRM] Movie.strm\n-> http://127.0.0.1:19798/Movie.mkv'],
            errors: [],
          };
        }
        return {
          dry_run: false,
          output_dir: '/data/strm/Movies',
          succeeded: 1,
          failed: 1,
          strm_created: 1,
          strm_updated: 0,
          meta_downloaded: 0,
          meta_uploaded: 0,
          skipped: 0,
          messages: [],
          errors: ['Failed to download poster.jpg'],
        };
      },
    });

    render(
      <SyncCloudModal
        driveId="drv-1"
        selectedItems={[makeFmEntry({ id: 'gd-1', name: 'Movie.mkv' })]}
        tasks={[task]}
        onClose={vi.fn()}
        onDone={onDone}
      />
    );

    // Dry-run
    await user.click(screen.getByRole('button', { name: /先预演/ }));
    expect(await screen.findByRole('status')).toHaveTextContent(/预演结果（未写入磁盘）/);
    expect(screen.getByText('[STRM] Movie.strm')).toBeInTheDocument();
    expect(screen.getByText('-> http://127.0.0.1:19798/Movie.mkv')).toBeInTheDocument();
    expect(onDone).not.toHaveBeenCalled();

    // Live sync with partial failure
    await user.click(screen.getByRole('button', { name: /开始同步/ }));
    expect(await screen.findByText(/同步执行完成/)).toBeInTheDocument();
    expect(screen.getByRole('status')).toHaveTextContent(/同步执行完成/);
    expect(screen.getByRole('alert')).toHaveTextContent('[失败] Failed to download poster.jpg');
    expect(calls).toHaveLength(2);
    expect(calls[1].body).toMatchObject({
      drive_id: 'drv-1',
      task_id: 'task-1',
      item_ids: ['gd-1'],
      dry_run: false,
    });
    expect(onDone).toHaveBeenCalledTimes(1);
    expect(getToasts()[getToasts().length - 1]).toEqual(
      expect.objectContaining({ type: 'error', text: '同步完成（存在失败）：成功 1，失败 1' })
    );
  });

  it('shows running state while sync is in flight and notifies on rejection', async () => {
    const user = userEvent.setup();

    let rejectSync!: (err: Error) => void;
    vi.spyOn(fileManagerApi, 'fmSync').mockImplementation(
      () =>
        new Promise<FmSyncSelectedResp>((_resolve, reject) => {
          rejectSync = reject;
        })
    );

    render(
      <SyncCloudModal
        driveId="drv-1"
        selectedItems={[makeFmEntry({ id: 'gd-1' })]}
        tasks={[makeTask({ id: 'task-1', drive_id: 'drv-1' })]}
        onClose={vi.fn()}
      />
    );

    await user.click(screen.getByRole('button', { name: /开始同步/ }));
    expect(screen.getByRole('button', { name: '后台运行并关闭' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /开始同步/ })).toBeDisabled();

    rejectSync(new Error('服务不可用'));

    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: '服务不可用' })
      );
      expect(screen.getByRole('button', { name: '关闭' })).toBeInTheDocument();
    });
  });

  it('associates sync form controls with labels and passes axe-core', async () => {
    const user = userEvent.setup();
    render(
      <SyncCloudModal
        driveId="drv-1"
        selectedItems={[makeFmEntry({ id: 'n1', name: 'Movie.mkv' })]}
        tasks={[makeTask({ id: 'task-1', drive_id: 'drv-1', name: 'Movies Sync' })]}
        defaultOutputDir="/data/strm/Movies"
        onClose={vi.fn()}
      />
    );

    const toggleBtn = screen.getByRole('button', { name: /高级 STRM 与过滤参数/ });
    await user.click(toggleBtn);
    expect(screen.getByLabelText('STRM 模式')).toBeInTheDocument();
    expect(screen.getByLabelText('本地与云端冲突策略')).toBeInTheDocument();

    const panelId = toggleBtn.getAttribute('aria-controls');
    const panelEl = panelId ? document.getElementById(panelId) : null;
    await waitFor(() => {
      expect(panelEl?.firstElementChild).toHaveClass('overflow-visible');
    });

    const results = await axe.run(screen.getByRole('dialog'), {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('closes cleanly after toggling advanced section only, confirms dirty close, and allows immediate background close while running', async () => {
    const user = userEvent.setup();
    const onCloseClean = vi.fn();

    const { unmount } = render(
      <ConfirmProvider>
        <SyncCloudModal
          driveId="drv-1"
          selectedItems={[makeFmEntry({ id: 'gd-1', name: 'Movie.mkv' })]}
          tasks={[makeTask({ id: 'task-1', drive_id: 'drv-1' })]}
          onClose={onCloseClean}
        />
      </ConfirmProvider>
    );

    await user.click(screen.getByRole('button', { name: /高级 STRM 与过滤参数/ }));
    await user.click(screen.getByRole('button', { name: '关闭' }));
    expect(screen.queryByRole('heading', { name: '放弃未保存的修改？' })).not.toBeInTheDocument();
    expect(onCloseClean).toHaveBeenCalledTimes(1);
    unmount();

    const onCloseDirty = vi.fn();
    let resolveSync!: (res: FmSyncSelectedResp) => void;
    vi.spyOn(fileManagerApi, 'fmSync').mockImplementation(
      () =>
        new Promise<FmSyncSelectedResp>((resolve) => {
          resolveSync = resolve;
        })
    );

    render(
      <ConfirmProvider>
        <SyncCloudModal
          driveId="drv-1"
          selectedItems={[makeFmEntry({ id: 'gd-1', name: 'Movie.mkv' })]}
          tasks={[makeTask({ id: 'task-1', drive_id: 'drv-1' })]}
          onClose={onCloseDirty}
        />
      </ConfirmProvider>
    );

    const outputInput =
      screen.getByPlaceholderText('留空自动写入任务输出目录，填路径则改输出到该处');
    await user.type(outputInput, '/data/strm/Edited');

    await user.keyboard('{Escape}');
    expect(await screen.findByRole('heading', { name: '放弃未保存的修改？' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '继续编辑' }));
    expect(onCloseDirty).not.toHaveBeenCalled();
    expect(outputInput).toHaveValue('/data/strm/Edited');

    await user.click(screen.getByRole('button', { name: '关闭' }));
    expect(await screen.findByRole('heading', { name: '放弃未保存的修改？' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '继续编辑' }));
    expect(onCloseDirty).not.toHaveBeenCalled();

    await user.click(screen.getByRole('button', { name: '关闭弹窗' }));
    expect(await screen.findByRole('heading', { name: '放弃未保存的修改？' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '放弃修改' }));
    expect(onCloseDirty).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: /开始同步/ }));
    const bgCloseBtn = screen.getByRole('button', { name: '后台运行并关闭' });
    await user.click(bgCloseBtn);
    expect(screen.queryByRole('heading', { name: '放弃未保存的修改？' })).not.toBeInTheDocument();
    expect(onCloseDirty).toHaveBeenCalledTimes(2);

    await act(async () => {
      resolveSync({
        dry_run: false,
        output_dir: '/data/strm/Edited',
        succeeded: 1,
        failed: 0,
        strm_created: 1,
        strm_updated: 0,
        meta_downloaded: 0,
        meta_uploaded: 0,
        skipped: 0,
        messages: [],
        errors: [],
      });
      await Promise.resolve();
    });
  });
});
