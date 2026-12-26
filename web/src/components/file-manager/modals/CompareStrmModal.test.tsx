import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { fileManagerApi } from '../../../api/filemanager';
import { ConfirmProvider } from '../../ui/ConfirmDialog';
import { makeTask } from '../../../test/fixtures';
import type { FmCompareStrmResp, FmOpResult, FmSyncSelectedResp } from '../../../types/filemanager';
import { CompareStrmModal } from './CompareStrmModal';
import { getToasts } from '../../../stores/toastStore';

function makeCompareResp(overrides: Partial<FmCompareStrmResp> = {}): FmCompareStrmResp {
  return {
    cloud_path: '/Movies',
    local_strm_dir: '/data/strm/Movies',
    matched_count: 12,
    missing_local: [],
    orphan_local: [],
    ...overrides,
  };
}

function makeSyncResp(overrides: Partial<FmSyncSelectedResp> = {}): FmSyncSelectedResp {
  return {
    dry_run: false,
    output_dir: '/data/strm/Movies',
    succeeded: 2,
    failed: 0,
    strm_created: 2,
    strm_updated: 0,
    meta_downloaded: 0,
    meta_uploaded: 0,
    skipped: 0,
    messages: [],
    errors: [],
    ...overrides,
  };
}

function makeOpResult(overrides: Partial<FmOpResult> = {}): FmOpResult {
  return {
    succeeded: 1,
    failed: 0,
    messages: [],
    errors: [],
    ...overrides,
  };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('CompareStrmModal', () => {
  it('renders accessible dialog, skips auto-compare without task/dir, and runs manual compare', async () => {
    const user = userEvent.setup();
    const compareSpy = vi.spyOn(fileManagerApi, 'fmCompareStrm').mockResolvedValue(
      makeCompareResp({
        matched_count: 8,
        local_strm_dir: '/manual/strm',
      })
    );

    render(
      <ConfirmProvider>
        <CompareStrmModal
          driveId="drv-1"
          folderId="folder-1"
          cloudPath="/Movies"
          tasks={[makeTask({ id: 'other', drive_id: 'drv-2' })]}
          onClose={vi.fn()}
        />
      </ConfirmProvider>
    );

    const dialog = screen.getByRole('dialog');
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    expect(screen.getByText('网盘 ↔ 本地 STRM 对照 · /Movies')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '关闭弹窗' })).toBeInTheDocument();

    const compareBtn = screen.getByRole('button', { name: /开始对照/ });
    expect(compareBtn).toBeEnabled();
    expect(compareSpy).not.toHaveBeenCalled();

    await user.click(compareBtn);
    expect(compareSpy).not.toHaveBeenCalled();
    expect(screen.getByRole('alert')).toHaveTextContent('请选择关联同步任务或填写本地 STRM 目录');

    const dirInput = screen.getByPlaceholderText('/Media/strm/...');
    await user.type(dirInput, '/manual/strm');
    expect(compareBtn).toBeEnabled();

    await user.click(compareBtn);
    await waitFor(() => {
      expect(compareSpy).toHaveBeenCalledWith({
        drive_id: 'drv-1',
        folder_id: 'folder-1',
        task_id: '',
        local_strm_dir: '/manual/strm',
      });
    });

    expect(await screen.findByText('本地 STRM 完整，没有缺失项')).toBeInTheDocument();
    await user.click(screen.getByRole('tab', { name: /本地孤儿/ }));
    expect(await screen.findByText('没有发现孤儿 STRM 文件')).toBeInTheDocument();
  });

  it('auto-compares with drive task, switches tasks, generates missing STRM files, and cleans up orphans', async () => {
    const user = userEvent.setup();
    const task1 = makeTask({
      id: 't1',
      drive_id: 'drv-1',
      name: 'Movies Task',
      strm_output_dir: '/data/strm/Movies',
    });
    const task2 = makeTask({
      id: 't2',
      drive_id: 'drv-1',
      name: 'Anime Task',
      strm_output_dir: '/data/strm/Anime',
    });

    const compareSpy = vi
      .spyOn(fileManagerApi, 'fmCompareStrm')
      .mockResolvedValueOnce(
        makeCompareResp({
          matched_count: 5,
          missing_local: [
            { node_id: 'n1', rel_path: 'FilmA.mkv', size: 1024 * 1024 },
            { node_id: 'n2', rel_path: 'FilmB.mkv', size: 2048 },
          ],
          orphan_local: [{ local_path: '/data/strm/Movies/Stale.strm', rel_path: 'Stale.strm' }],
        })
      )
      .mockResolvedValueOnce(
        makeCompareResp({
          matched_count: 7,
          missing_local: [],
          orphan_local: [{ local_path: '/data/strm/Movies/Stale.strm', rel_path: 'Stale.strm' }],
        })
      )
      .mockResolvedValueOnce(
        makeCompareResp({
          matched_count: 7,
          missing_local: [],
          orphan_local: [],
        })
      );

    const syncSpy = vi
      .spyOn(fileManagerApi, 'fmSync')
      .mockResolvedValue(makeSyncResp({ succeeded: 2 }));
    const deleteSpy = vi
      .spyOn(fileManagerApi, 'fmDelete')
      .mockResolvedValue(makeOpResult({ succeeded: 1 }));

    render(
      <ConfirmProvider>
        <CompareStrmModal
          driveId="drv-1"
          folderId="folder-1"
          cloudPath="/Movies"
          tasks={[task1, task2]}
          onClose={vi.fn()}
        />
      </ConfirmProvider>
    );

    expect(await screen.findByText('FilmA.mkv')).toBeInTheDocument();
    expect(screen.getByText('FilmB.mkv')).toBeInTheDocument();
    expect(screen.getByText('1.0 MB')).toBeInTheDocument();

    // Generate missing STRMs
    await user.click(screen.getByRole('button', { name: /补生成缺失 STRM/ }));
    await waitFor(() => {
      expect(syncSpy).toHaveBeenCalledWith({
        drive_id: 'drv-1',
        item_ids: ['n1', 'n2'],
        task_id: 't1',
        output_dir: '/data/strm/Movies',
        force_overwrite_strm: false,
        download_missing_meta: false,
        notify_emby: true,
      });
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已补生成 2 个缺失 STRM' })
    );
    expect(await screen.findByText('本地 STRM 完整，没有缺失项')).toBeInTheDocument();

    // Switch to orphan tab, cancel first, then confirm deletion
    await user.click(screen.getByRole('tab', { name: /本地孤儿/ }));
    expect(await screen.findByText('Stale.strm')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: /清理全部孤儿/ }));
    await user.click(await screen.findByRole('button', { name: '取消' }));
    expect(deleteSpy).not.toHaveBeenCalled();

    await user.click(screen.getByRole('button', { name: /清理全部孤儿/ }));
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    await waitFor(() => {
      expect(deleteSpy).toHaveBeenCalledWith({
        medium: 'local',
        item_ids: ['/data/strm/Movies/Stale.strm'],
      });
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已清理 1 个孤儿 STRM' })
    );
    expect(compareSpy).toHaveBeenCalledTimes(3);

    // Changing task dropdown updates local directory input
    await user.selectOptions(screen.getByRole('combobox'), 't2');
    expect(screen.getByDisplayValue('/data/strm/Anime')).toBeInTheDocument();
  });

  it('handles loading state and error notifications for compare, generate, and delete failures', async () => {
    const user = userEvent.setup();

    let rejectCompare!: (err: Error) => void;
    const compareSpy = vi
      .spyOn(fileManagerApi, 'fmCompareStrm')
      .mockImplementationOnce(
        () =>
          new Promise<FmCompareStrmResp>((_resolve, reject) => {
            rejectCompare = reject;
          })
      )
      .mockResolvedValueOnce(
        makeCompareResp({
          missing_local: [{ node_id: 'n1', rel_path: 'Miss.mkv', size: 512 }],
          orphan_local: [{ local_path: '/data/strm/Movies/Old.strm', rel_path: 'Old.strm' }],
        })
      );

    vi.spyOn(fileManagerApi, 'fmSync').mockRejectedValueOnce(new Error('补生成异常'));
    vi.spyOn(fileManagerApi, 'fmDelete').mockRejectedValueOnce(new Error('删除被拒绝'));

    render(
      <ConfirmProvider>
        <CompareStrmModal
          driveId="drv-1"
          folderId="folder-1"
          cloudPath="/Movies"
          tasks={[makeTask({ id: 't1', drive_id: 'drv-1', strm_output_dir: '/data/strm/Movies' })]}
          onClose={vi.fn()}
        />
      </ConfirmProvider>
    );

    // Loading state disables compare button
    const compareBtn = screen.getByRole('button', { name: /开始对照/ });
    expect(compareBtn).toBeDisabled();

    rejectCompare(new Error('对照接口不可用'));
    await waitFor(() => {
      expect(screen.getByRole('alert')).toHaveTextContent('对照接口不可用');
      expect(compareBtn).toBeEnabled();
    });

    // Re-run compare to populate missing & orphan items
    await user.click(compareBtn);
    expect(await screen.findByText('Miss.mkv')).toBeInTheDocument();

    // Generate missing fails
    await user.click(screen.getByRole('button', { name: /补生成缺失 STRM/ }));
    await waitFor(() => {
      expect(screen.getByRole('alert')).toHaveTextContent('补生成异常');
    });

    // Orphan delete fails
    await user.click(screen.getByRole('tab', { name: /本地孤儿/ }));
    await user.click(screen.getByRole('button', { name: /清理全部孤儿/ }));
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    await waitFor(() => {
      expect(screen.getByRole('alert')).toHaveTextContent('删除被拒绝');
    });
    expect(compareSpy).toHaveBeenCalledTimes(2);
  });

  it('middle-truncates long CJK orphan and missing paths with full-path disclosure', async () => {
    const user = userEvent.setup();
    const longMissing =
      '/番剧/2025春季新番/[Sakurato] 葬送的芙莉莲 Sousou no Frieren [BDrip 1080p]/[Sakurato] 葬送的芙莉莲 - S01E28 [CHS_JPN].mkv';
    const longOrphan =
      '/番剧/2025春季新番/[Sakurato] 葬送的芙莉莲 Sousou no Frieren [BDrip 1080p]/[Sakurato] 葬送的芙莉莲 - S01E27 [CHS_JPN].strm';

    vi.spyOn(fileManagerApi, 'fmCompareStrm').mockResolvedValueOnce(
      makeCompareResp({
        missing_local: [{ node_id: 'n-cjk', rel_path: longMissing, size: 4096 }],
        orphan_local: [{ local_path: `/data/strm${longOrphan}`, rel_path: longOrphan }],
      })
    );

    render(
      <ConfirmProvider>
        <CompareStrmModal
          driveId="drv-1"
          folderId="folder-1"
          cloudPath="/番剧"
          tasks={[makeTask({ id: 't1', drive_id: 'drv-1', strm_output_dir: '/data/strm' })]}
          onClose={vi.fn()}
        />
      </ConfirmProvider>
    );

    const missingBtn = await screen.findByRole('button', { name: longMissing });
    expect(missingBtn.querySelector('[data-path-tail]')?.textContent).toContain('S01E28');
    await user.click(missingBtn);
    expect(await screen.findByRole('tooltip')).toHaveTextContent(longMissing);

    await user.click(screen.getByRole('tab', { name: /本地孤儿/ }));
    const orphanBtn = await screen.findByRole('button', { name: longOrphan });
    expect(orphanBtn.querySelector('[data-path-tail]')?.textContent).toContain('S01E27');
    await user.click(orphanBtn);
    expect(await screen.findByRole('tooltip')).toHaveTextContent(longOrphan);
  });

  it('guards against concurrent generate clicks, falls back to result local_strm_dir, handles unmount safely, and passes axe-core', async () => {
    const user = userEvent.setup();
    let resolveSync!: (resp: FmSyncSelectedResp) => void;

    vi.spyOn(fileManagerApi, 'fmCompareStrm').mockResolvedValue(
      makeCompareResp({
        local_strm_dir: '/fallback/strm/Movies',
        missing_local: [{ node_id: 'n1', rel_path: 'FilmA.mkv', size: 1024 }],
      })
    );
    const syncSpy = vi.spyOn(fileManagerApi, 'fmSync').mockImplementation(
      () =>
        new Promise<FmSyncSelectedResp>((resolve) => {
          resolveSync = resolve;
        })
    );

    const { unmount } = render(
      <ConfirmProvider>
        <CompareStrmModal
          driveId="drv-1"
          folderId="folder-1"
          cloudPath="/Movies"
          tasks={[makeTask({ id: 't1', drive_id: 'drv-1', strm_output_dir: '' })]}
          onClose={vi.fn()}
        />
      </ConfirmProvider>
    );

    expect(await screen.findByText('FilmA.mkv')).toBeInTheDocument();

    const axeResults = await axe.run(screen.getByRole('dialog'), {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);

    const generateBtn = screen.getByRole('button', { name: /补生成缺失 STRM/ });
    await user.click(generateBtn);
    expect(generateBtn).toBeDisabled();
    expect(syncSpy).toHaveBeenCalledTimes(1);
    expect(syncSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        output_dir: '/fallback/strm/Movies',
      })
    );

    // Unmount while sync is still in flight; resolving afterward should not throw
    unmount();
    resolveSync(makeSyncResp({ succeeded: 1 }));
    await Promise.resolve();
  });
});
