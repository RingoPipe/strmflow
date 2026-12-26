import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { fileManagerApi } from '../../api/filemanager';
import { type EmbyForceRefreshInspectResp, integrationsApi } from '../../api/integrations';
import type { FmListResp, FmStorageMedium } from '../../types/filemanager';
import { useEmbyRefreshPathPicker } from './useEmbyRefreshPathPicker';

const LOCAL_MEDIUM: FmStorageMedium = {
  id: 'local',
  medium: 'local',
  group: 'local',
  label: '本地 STRM',
  drive_id: '',
  root_path: '/data/strm',
  subtitle: '/data/strm',
  read_only: false,
  removable: false,
};

const GDRIVE_MEDIUM: FmStorageMedium = {
  id: 'gdrive:drv-1',
  medium: 'gdrive',
  group: 'gdrive',
  label: 'gdshare',
  drive_id: 'drv-1',
  root_path: '',
  subtitle: 'Google Drive',
  read_only: true,
  removable: false,
};

function makeListing(overrides: Partial<FmListResp> = {}): FmListResp {
  return {
    medium: 'local',
    drive_id: '',
    current_id: '',
    current_path: '/data/strm/Anime',
    source: 'local',
    read_only: false,
    breadcrumbs: [{ id: '', name: 'strm', path: '/data/strm' }],
    entries: [
      {
        id: 'd1',
        name: 'ShowB',
        path: '/data/strm/Anime/ShowB',
        parent_id: '',
        is_dir: true,
        size: 0,
        modified_time: 0,
        ext: '',
        media_kind: 'dir',
      },
      {
        id: 'd2',
        name: 'ShowA',
        path: '/data/strm/Anime/ShowA',
        parent_id: '',
        is_dir: true,
        size: 0,
        modified_time: 0,
        ext: '',
        media_kind: 'dir',
      },
      {
        id: 'f1',
        name: 'ep01.strm',
        path: '/data/strm/Anime/ep01.strm',
        parent_id: '',
        is_dir: false,
        size: 120,
        modified_time: 0,
        ext: '.strm',
        media_kind: 'strm',
      },
    ],
    ...overrides,
  };
}

describe('useEmbyRefreshPathPicker', () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('does not fetch media while closed and cancels listing when media list is empty', async () => {
    const mediaSpy = vi.spyOn(fileManagerApi, 'fmListMedia').mockResolvedValue([]);
    const listSpy = vi.spyOn(fileManagerApi, 'fmList');

    const { result, rerender } = renderHook(({ open }) => useEmbyRefreshPathPicker(open), {
      initialProps: { open: false },
    });

    expect(mediaSpy).not.toHaveBeenCalled();
    expect(result.current.currentPath).toBe('');

    rerender({ open: true });
    await act(async () => {
      await Promise.resolve();
    });

    expect(mediaSpy).toHaveBeenCalledTimes(1);
    expect(listSpy).not.toHaveBeenCalled();
    expect(result.current.media).toEqual([]);
    expect(result.current.currentPath).toBe('');
  });

  it('surfaces fmListMedia and fmList errors cleanly', async () => {
    vi.spyOn(fileManagerApi, 'fmListMedia').mockRejectedValueOnce(new Error('存储介质接口异常'));

    const { result, rerender } = renderHook(({ open }) => useEmbyRefreshPathPicker(open), {
      initialProps: { open: true },
    });

    await act(async () => {
      await Promise.resolve();
    });
    expect(result.current.err).toBe('存储介质接口异常');

    // Reopen with valid media but failing fmList
    vi.spyOn(fileManagerApi, 'fmListMedia').mockResolvedValueOnce([LOCAL_MEDIUM]);
    vi.spyOn(fileManagerApi, 'fmList').mockRejectedValueOnce(new Error('读取目录失败'));

    rerender({ open: false });
    rerender({ open: true });
    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
    });

    expect(result.current.err).toBe('读取目录失败');
    expect(result.current.listing).toBeNull();
  });

  it('loads directories, filters search, switches medium, navigates, and handles inspect error', async () => {
    vi.useFakeTimers();
    vi.spyOn(fileManagerApi, 'fmListMedia').mockResolvedValue([GDRIVE_MEDIUM, LOCAL_MEDIUM]);
    const listSpy = vi
      .spyOn(fileManagerApi, 'fmList')
      .mockResolvedValueOnce(makeListing())
      .mockResolvedValueOnce(
        makeListing({
          current_path: '/data/strm/Anime/ShowA',
          entries: [],
        })
      )
      .mockResolvedValueOnce(
        makeListing({
          medium: 'gdrive',
          drive_id: 'drv-1',
          current_path: '/gdshare/Anime',
          entries: [],
        })
      );
    const inspectSpy = vi
      .spyOn(integrationsApi, 'inspectEmbyForceRefresh')
      .mockRejectedValueOnce(new Error('探测接口报错'))
      .mockResolvedValueOnce({
        resolved_path: '/data/strm/Anime/ShowA',
        matched_task: null,
        cloud_meta_count: 0,
        missing_local_count: 0,
        diff_local_count: 0,
        synced_identical_count: 0,
        oversized_count: 0,
        sample_missing_names: [],
        sample_diff_names: [],
        can_pull_cloud_meta: false,
      } satisfies EmbyForceRefreshInspectResp);

    const { result } = renderHook(() => useEmbyRefreshPathPicker(true));

    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
    });

    // Preferred medium is local and directories are sorted
    expect(result.current.selectedMediumId).toBe('local');
    expect(result.current.dirs.map((d) => d.name)).toEqual(['ShowA', 'ShowB']);
    expect(result.current.totalDirCount).toBe(2);

    // Search filters directories
    act(() => {
      result.current.setSearchQuery('showb');
    });
    expect(result.current.dirs.map((d) => d.name)).toEqual(['ShowB']);

    // Debounced inspect error populates inspectErr
    await act(async () => {
      await vi.advanceTimersByTimeAsync(150);
    });
    expect(result.current.inspectErr).toBe('探测接口报错');
    expect(result.current.inspectLoading).toBe(false);

    // Navigating clears search and triggers new listing + inspect
    await act(async () => {
      result.current.handleNavigate('/data/strm/Anime/ShowA', '');
      await Promise.resolve();
    });
    expect(result.current.searchQuery).toBe('');
    expect(result.current.currentPath).toBe('/data/strm/Anime/ShowA');

    await act(async () => {
      await vi.advanceTimersByTimeAsync(150);
    });
    expect(inspectSpy).toHaveBeenCalledTimes(2);
    expect(result.current.inspectErr).toBe('');
    expect(result.current.inspectResult?.resolved_path).toBe('/data/strm/Anime/ShowA');

    // Switching medium resets search and loads gdrive
    await act(async () => {
      result.current.handleMediumChange('gdrive:drv-1');
      await Promise.resolve();
    });
    expect(result.current.selectedMediumId).toBe('gdrive:drv-1');
    expect(listSpy).toHaveBeenCalledTimes(3);
  });

  it('aborts in-flight fmList request when picker closes', async () => {
    let capturedSignal: AbortSignal | undefined;
    let resolveList!: (val: FmListResp) => void;
    vi.spyOn(fileManagerApi, 'fmListMedia').mockResolvedValue([LOCAL_MEDIUM]);
    vi.spyOn(fileManagerApi, 'fmList').mockImplementation((_req, opts) => {
      capturedSignal = opts?.signal;
      return new Promise<FmListResp>((resolve) => {
        resolveList = resolve;
      });
    });

    const { result, rerender } = renderHook(({ open }) => useEmbyRefreshPathPicker(open), {
      initialProps: { open: true },
    });

    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(capturedSignal?.aborted).toBe(false);

    rerender({ open: false });
    expect(capturedSignal?.aborted).toBe(true);
    expect(result.current.listLoading).toBe(false);

    resolveList(makeListing());
    await act(async () => {
      await Promise.resolve();
    });
    expect(result.current.listing).toBeNull();
  });
});
